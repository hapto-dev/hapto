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

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows_core::{EventRevoker, GUID, Interface};

use super::bindings::{
    IMidiEndpointConnectionSource, IMidiMessageReceivedEventSource, MidiEndpointConnection,
    MidiMessageReceivedEventArgs, MidiSession,
};
use super::detect::Detected;
use super::endpoints::{Place, Route};
use super::{guarded, time, watch};
use crate::app_name::app_name;
use crate::error::OpenError;
use crate::ring::Producer;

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

/// One endpoint's open connection, which closes when it drops.
struct Connection {
    /// The session that the connection is in.
    session: MidiSession,
    /// The connection's id, which `DisconnectEndpointConnection` takes.
    id: GUID,
    /// The API's object for the connection, which outputs send through.
    handle: MidiEndpointConnection,
    /// The inputs open on the connection, which its handler reads into.
    readings: Arc<Mutex<Vec<Reading>>>,
    /// How many outputs send through the connection.
    outputs: usize,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // This waits for a handler that is running to return, and the
        // handler takes only the readings' lock, which no caller holds here.
        self.session.DisconnectEndpointConnection(self.id);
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
            match connect(session, detected, &place.endpoint, &readings) {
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
    let (producer, unused) = {
        let mut readings = lock(&connection.readings);
        let reading = readings.iter().position(|reading| reading.id == id)?;
        let producer = readings.swap_remove(reading).producer;
        (producer, readings.is_empty() && connection.outputs == 0)
    };
    if unused {
        connections.open.remove(&place.arrival);
    }
    Some(producer)
}

/// An output's share of its endpoint's connection, which it gives up when
/// it drops. The connection closes then if nothing else is on it.
pub(super) struct Share {
    arrival: u64,
    handle: MidiEndpointConnection,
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
            )?),
        };
        connection.outputs = connection.outputs.saturating_add(1);
        Ok(Share {
            arrival: place.arrival,
            handle: connection.handle.clone(),
        })
    }

    /// Returns the API's object for the connection, which the output sends
    /// through.
    pub(super) fn connection(&self) -> &MidiEndpointConnection {
        &self.handle
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut connections = connections();
        let Some(connection) = connections.open.get_mut(&self.arrival) else {
            return;
        };
        connection.outputs = connection.outputs.saturating_sub(1);
        if connection.outputs == 0 && lock(&connection.readings).is_empty() {
            connections.open.remove(&self.arrival);
        }
    }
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
/// has every connection refused. So a refusal in an older session, of an
/// endpoint that is still listed, is tried once more in a new session.
fn connect(
    session: &mut Option<MidiSession>,
    detected: Detected,
    endpoint: &str,
    readings: &Arc<Mutex<Vec<Reading>>>,
) -> Result<Connection, OpenError> {
    let older = session.is_some();
    let mut opened = open(session, detected, endpoint, readings);
    if opened.is_none() && older && watch::is_multi_client(endpoint).is_some() {
        *session = None;
        opened = open(session, detected, endpoint, readings);
    }
    opened.ok_or_else(|| refusal(endpoint))
}

/// Opens a connection to `endpoint` in `session`, which opens first if it
/// isn't open, with its handler reading into `readings`, or returns `None` if
/// the service refuses either.
fn open(
    session: &mut Option<MidiSession>,
    detected: Detected,
    endpoint: &str,
    readings: &Arc<Mutex<Vec<Reading>>>,
) -> Option<Connection> {
    let session = match session {
        Some(session) => session.clone(),
        None => session.insert(detected.session(app_name())?).clone(),
    };
    let handle = session.CreateEndpointConnection(endpoint)?;
    let id = handle
        .cast::<IMidiEndpointConnectionSource>()
        .ok()?
        .ConnectionId();
    let source = handle.cast::<IMidiMessageReceivedEventSource>().ok()?;
    let connection = Connection {
        session,
        id,
        handle,
        readings: Arc::clone(readings),
        outputs: 0,
    };
    // From here, a failure drops the connection, which disconnects it.
    let handler = Arc::clone(readings);
    // Nothing removes the handler. Once the connection is disconnected, the
    // API stops the thread that calls it.
    source
        .MessageReceived(move |_, args| {
            guarded(|| {
                if let Some(args) = args.as_ref() {
                    deliver(detected, &handler, args);
                }
            });
        })
        .map(EventRevoker::into_token)
        .ok()?;
    connection.handle.Open().then_some(connection)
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
/// that it reaches, at the service's timestamp.
///
/// Thread: the API's. Allocates nothing.
fn deliver(
    detected: Detected,
    readings: &Mutex<Vec<Reading>>,
    args: &MidiMessageReceivedEventArgs,
) {
    let mut words = [0; 4];
    args.FillWordArray(0, &mut words);
    let at = time::instant(detected, args.Timestamp());
    for reading in lock(readings).iter_mut() {
        if let Some(words) = reading.route.pass(words) {
            reading.producer.push(at, words);
        }
    }
}
