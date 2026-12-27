//! The app's session in the service, and one connection for each endpoint
//! that an input or an output has open, which they share.
//!
//! The session opens with the first connection and lasts for the process,
//! as Microsoft asks of a library, unless the service restarts and forgets
//! it. Each connection opens on the thread of the input or output that opens
//! it, with no backend thread, because the API's objects can be used from any
//! thread. A connection's handler runs on one of the API's threads in the
//! app's process, and copies each message into the ring of each input that
//! the message reaches.
//!
//! A connection is kept by its endpoint's arrival, which is new each time the
//! endpoint comes. So the connection of an endpoint that went is never used
//! for the endpoint that came back, and it closes when the last input or
//! output on it closes.
//!
//! One of the app's own endpoints holds its device side's connection open
//! too, as an output holds its share, and the handler of that connection
//! replies to the UMP Stream messages that reach it.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use windows_core::{EventRevoker, GUID, Interface};

use super::bindings::{
    IMidiEndpointConnectionSource, IMidiMessageReceivedEventSource, MidiEndpointConnection,
    MidiEndpointConnectionSettings, MidiMessageProcessingPluginAddResult,
    MidiMessageReceivedEventArgs, MidiSendMessageResults, MidiSession, MidiVirtualDevice,
};
use super::detect::Detected;
use super::endpoints::{Place, Route};
use super::own::Answers;
use super::{guarded, time, watch};
use crate::app_name::app_name;
use crate::endpoint::stream::is_stream;
use crate::error::OpenError;
use crate::ring::Producer;
use crate::windows_backend::in_its_priority_class;

/// The session and the open connections.
static CONNECTIONS: Mutex<Connections> = Mutex::new(Connections {
    session: None,
    open: BTreeMap::new(),
});

struct Connections {
    session: Option<MidiSession>,
    /// The open connections, by their endpoint's arrival.
    open: BTreeMap<u64, Connection>,
}

impl Connections {
    /// Takes out the connection to the endpoint that came as `arrival`, if
    /// nothing is left on it.
    ///
    /// It closes as it drops, which takes a second or more while its device
    /// takes nothing. So the caller drops it once the lock is free, or a port
    /// that goes while another keeps its connection open would wait for it.
    #[must_use]
    fn take_unused(&mut self, arrival: u64) -> Option<Connection> {
        let connection = self.open.get(&arrival)?;
        let unused = connection.outputs == 0 && lock(&connection.readings).is_empty();
        unused.then(|| self.open.remove(&arrival)).flatten()
    }
}

/// One endpoint's open connection, which closes when it drops.
struct Connection {
    /// The session that the connection is in.
    session: MidiSession,
    /// The connection's id, which `DisconnectEndpointConnection` takes.
    id: GUID,
    outlet: Outlet,
    /// The inputs open on the connection, which its handler reads into.
    readings: Arc<Mutex<Vec<Reading>>>,
    /// How many outputs send through the connection.
    outputs: usize,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // This waits for a handler that is running to return. The handler
        // takes the readings' lock and, on an own endpoint's device side,
        // the lock of its replies' connection, and no caller holds either
        // here.
        self.session.DisconnectEndpointConnection(self.id);
    }
}

/// The sending end of a connection, which its outputs and the replies on the
/// app's own endpoint share.
#[derive(Clone)]
pub(super) struct Outlet {
    /// The API's object for the connection.
    handle: MidiEndpointConnection,
    line: Arc<Line>,
}

impl Outlet {
    fn new(handle: MidiEndpointConnection) -> Outlet {
        Outlet {
            handle,
            line: Arc::default(),
        }
    }

    /// Returns the most words that one send may hold.
    pub(super) fn limit(&self) -> u32 {
        self.handle.GetSupportedMaxMidiWordsPerTransmission()
    }

    /// Sends `words`, whole messages, at `stamp`, once the sends that came
    /// before it on the connection are over.
    pub(super) fn send(&self, stamp: u64, words: &[u32]) -> MidiSendMessageResults {
        self.line.in_turn(|| {
            self.handle
                .SendMultipleMessagesWordArray(stamp, 0, words.len() as u32, words)
        })
    }
}

/// Lets one thread at a time send, in the order that they came.
///
/// The API can miss that the service read a message while another send runs on
/// the same connection, and the send then waits for seconds. A lock alone
/// would let the pieces of a long SysEx pass another port's note.
#[derive(Default)]
struct Line {
    /// The number that the next thread takes.
    next: AtomicU64,
    /// The number of the thread whose turn it is.
    turn: Mutex<u64>,
    moved: Condvar,
}

impl Line {
    fn in_turn<T>(&self, send: impl FnOnce() -> T) -> T {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.moved.wait_while(turn, |turn| *turn != number));
        let sent = send();
        *self.turn.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.moved.notify_all();
        sent
    }
}

/// An input that is open on its endpoint's connection.
struct Reading {
    /// The input's number, which `detach` finds its reading by.
    id: u64,
    route: Route,
    producer: Producer,
}

/// Puts an input on the connection to `place`'s endpoint, to read into
/// `producer`'s ring, and returns the input's number. The connection opens
/// first if nothing has it open.
///
/// On an error, the producer comes back.
pub(super) fn attach(
    detected: Detected,
    place: &Place,
    producer: Producer,
) -> Result<u64, (OpenError, Option<Producer>)> {
    static INPUTS: AtomicU64 = AtomicU64::new(0);
    let id = INPUTS.fetch_add(1, Ordering::Relaxed);
    let reading = Reading {
        id,
        route: place.route,
        producer,
    };
    let mut connections = connections();
    let Connections { session, open } = &mut *connections;
    match open.entry(place.arrival) {
        Entry::Occupied(entry) => lock(&entry.get().readings).push(reading),
        Entry::Vacant(entry) => {
            // The reading is in place before the connection opens, because
            // messages can come as soon as it does.
            let readings = Arc::new(Mutex::new(vec![reading]));
            match connect(session, detected, &place.endpoint, &readings, &Own::No) {
                Ok(connection) => {
                    entry.insert(connection);
                }
                Err(why) => {
                    let producer = lock(&readings).pop().map(|reading| reading.producer);
                    return Err((why, producer));
                }
            }
        }
    }
    Ok(id)
}

/// Takes the input `id` off the connection to `place`'s endpoint and returns
/// its producer, and closes the connection if nothing is left on it.
pub(super) fn detach(place: &Place, id: u64) -> Option<Producer> {
    let mut connections = connections();
    let connection = connections.open.get(&place.arrival)?;
    let producer = {
        let mut readings = lock(&connection.readings);
        let reading = readings.iter().position(|reading| reading.id == id)?;
        readings.swap_remove(reading).producer
    };
    let unused = connections.take_unused(place.arrival);
    drop(connections);
    drop(unused);
    Some(producer)
}

/// An output's share of its endpoint's connection, which it gives up when
/// it drops. The connection closes then if nothing else is on it.
pub(super) struct Share {
    arrival: u64,
    outlet: Outlet,
}

impl Share {
    /// Adds an output to the connection to `place`'s endpoint, which opens
    /// first if nothing has it open.
    pub(super) fn new(detected: Detected, place: &Place) -> Result<Share, OpenError> {
        let mut connections = connections();
        let Connections { session, open } = &mut *connections;
        let connection = match open.entry(place.arrival) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(connect(
                session,
                detected,
                &place.endpoint,
                &Arc::default(),
                &Own::No,
            )?),
        };
        connection.outputs = connection.outputs.saturating_add(1);
        Ok(Share {
            arrival: place.arrival,
            outlet: connection.outlet.clone(),
        })
    }

    pub(super) fn outlet(&self) -> &Outlet {
        &self.outlet
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut connections = connections();
        let Some(connection) = connections.open.get_mut(&self.arrival) else {
            return;
        };
        connection.outputs = connection.outputs.saturating_sub(1);
        let unused = connections.take_unused(self.arrival);
        drop(connections);
        drop(unused);
    }
}

/// Opens the device side of one of the app's own endpoints, at `place`, with
/// `device` on the connection and `answers` replying to what reaches its
/// handler, and returns a share that holds the connection open until it
/// drops.
pub(super) fn host(
    detected: Detected,
    place: &Place,
    device: &MidiVirtualDevice,
    answers: Arc<Answers>,
) -> Result<Share, OpenError> {
    let mut connections = connections();
    let Connections { session, open } = &mut *connections;
    let Entry::Vacant(entry) = open.entry(place.arrival) else {
        return Err(OpenError::Refused);
    };
    let own = Own::Endpoint { device, answers };
    let readings = Arc::default();
    let connection = entry.insert(connect(
        session,
        detected,
        &place.endpoint,
        &readings,
        &own,
    )?);
    connection.outputs = 1;
    Ok(Share {
        arrival: place.arrival,
        outlet: connection.outlet.clone(),
    })
}

/// Whether a connection is the device side of one of the app's own
/// endpoints, with what that side needs.
enum Own<'a> {
    No,
    Endpoint {
        /// The virtual device, which Microsoft's API calls with each message
        /// before the handler.
        device: &'a MidiVirtualDevice,
        answers: Arc<Answers>,
    },
}

fn connections() -> MutexGuard<'static, Connections> {
    CONNECTIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock(readings: &Mutex<Vec<Reading>>) -> MutexGuard<'_, Vec<Reading>> {
    readings.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens a connection to `endpoint` whose handler reads into `readings`, in
/// the app's session, which opens first if it isn't open.
///
/// A session that the service has forgotten, as it does when it restarts,
/// has every connection refused. So a refusal in an older session is tried
/// once more in a new session, for an endpoint that is still listed and for
/// an own endpoint's device side, which no list holds.
fn connect(
    session: &mut Option<MidiSession>,
    detected: Detected,
    endpoint: &str,
    readings: &Arc<Mutex<Vec<Reading>>>,
    own: &Own<'_>,
) -> Result<Connection, OpenError> {
    let older = session.is_some();
    let mut opened = open(session, detected, endpoint, readings, own);
    let there = matches!(own, Own::Endpoint { .. }) || watch::is_multi_client(endpoint).is_some();
    if opened.is_none() && older && there {
        *session = None;
        opened = open(session, detected, endpoint, readings, own);
    }
    opened.ok_or_else(|| match own {
        // No list holds an own endpoint's device side, so the service
        // refused it.
        Own::Endpoint { .. } => OpenError::Refused,
        Own::No => refusal(endpoint),
    })
}

/// Opens a connection to `endpoint` in `session`, which opens first if it
/// isn't open, with its handler reading into `readings`, or returns `None` if
/// the service refuses either. An own endpoint's device side has its device
/// on the connection, and its handler replies to UMP Stream messages.
fn open(
    session: &mut Option<MidiSession>,
    detected: Detected,
    endpoint: &str,
    readings: &Arc<Mutex<Vec<Reading>>>,
    own: &Own<'_>,
) -> Option<Connection> {
    let session = match session {
        Some(session) => session.clone(),
        None => session.insert(detected.session(app_name())?).clone(),
    };
    // A send returns once the service has read the message. An output closes
    // its connection right after it ended its notes, and the service drops
    // what a connection that closes still has in its queue. The connection
    // doesn't open itself again after its device left, because the app opens
    // the device again.
    let (receipt, reconnects) = (true, false);
    let settings = MidiEndpointConnectionSettings::CreateInstance2(receipt, reconnects).ok()?;
    let handle = session.CreateEndpointConnection2(endpoint, &settings)?;
    let id = handle
        .cast::<IMidiEndpointConnectionSource>()
        .ok()?
        .ConnectionId();
    let source = handle.cast::<IMidiMessageReceivedEventSource>().ok()?;
    let connection = Connection {
        session,
        id,
        outlet: Outlet::new(handle.clone()),
        readings: Arc::clone(readings),
        outputs: 0,
    };
    // From here, a failure drops the connection, which disconnects it.
    let answers = match own {
        Own::No => None,
        Own::Endpoint { device, answers } => {
            let added = handle.AddMessageProcessingPlugin(*device);
            if added != MidiMessageProcessingPluginAddResult::Succeeded {
                return None;
            }
            answers.open(&connection.outlet);
            Some(Arc::clone(answers))
        }
    };
    let handler = Arc::clone(readings);
    let replies = answers.clone();
    // Nothing removes the handler. Once the connection is disconnected, the
    // API stops the thread that calls it.
    let registered = source
        .MessageReceived(move |_, args| {
            guarded(|| {
                if let Some(args) = args.as_ref() {
                    deliver(detected, &handler, replies.as_deref(), args);
                }
            });
        })
        .map(EventRevoker::into_token)
        .is_ok();
    if registered && in_its_priority_class(|| handle.Open()) {
        return Some(connection);
    }
    // The replies hold the connection, so they let go of it here, or the
    // two would hold each other.
    if let Some(answers) = answers {
        answers.close();
    }
    None
}

/// Returns why the service refused a connection to `endpoint`: the endpoint
/// has gone, or it takes one app and another has it, or else the service
/// gave no reason.
fn refusal(endpoint: &str) -> OpenError {
    match watch::is_multi_client(endpoint) {
        None => OpenError::Gone,
        Some(false) => OpenError::InUse,
        Some(true) => OpenError::Refused,
    }
}

/// Copies the message in `args` into the ring of each input in `readings`
/// that it reaches, at the service's timestamp. On an own endpoint's device
/// side, `answers` replies to a UMP Stream message first.
///
/// Thread: the API's. Allocates nothing.
fn deliver(
    detected: Detected,
    readings: &Mutex<Vec<Reading>>,
    answers: Option<&Answers>,
    args: &MidiMessageReceivedEventArgs,
) {
    let mut words = [0; 4];
    args.FillWordArray(0, &mut words);
    if let Some(answers) = answers
        && is_stream(words[0])
    {
        answers.answer(words);
    }
    let at = time::instant(detected, args.Timestamp());
    for reading in lock(readings).iter_mut() {
        if let Some(words) = reading.route.pass(words) {
            reading.producer.push(at, words);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;

    use super::*;

    #[test]
    fn sends_on_one_connection_go_one_at_a_time_in_the_order_that_they_came() {
        let line = Line::default();
        let sent = Mutex::new(Vec::new());
        let first_is_in = Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                line.in_turn(|| {
                    first_is_in.wait();
                    // Every other send comes while this one runs.
                    while line.next.load(Ordering::Relaxed) < 9 {
                        std::thread::yield_now();
                    }
                    sent.lock().expect("the list").push(0);
                });
            });
            first_is_in.wait();
            for number in 1..9 {
                let (line, sent) = (&line, &sent);
                scope.spawn(move || {
                    line.in_turn(|| sent.lock().expect("the list").push(number));
                });
                while line.next.load(Ordering::Relaxed) == number {
                    std::thread::yield_now();
                }
            }
        });
        assert_eq!(*sent.lock().expect("the list"), Vec::from_iter(0..9));
    }
}
