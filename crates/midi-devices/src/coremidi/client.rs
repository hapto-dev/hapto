//! The app's one CoreMIDI client, and its input and output ports.
//!
//! CoreMIDI delivers the notifications of every client in a process on the
//! run loop of the thread that made the process's first client, and on no
//! other thread. So the client is made on a thread of its own, which runs
//! its run loop for the life of the process, and the list's changes reach
//! the app whether or not its main thread runs a run loop. The client is
//! never disposed of, as Apple asks, because disposing of an app's last
//! client may stop the MIDI server.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2_core_foundation::{CFRunLoop, CFString};
use objc2_core_midi::{
    MIDIClientCreateWithBlock, MIDIClientRef, MIDIEventList, MIDIInputPortCreateWithProtocol,
    MIDINotification, MIDIOutputPortCreate, MIDIPortConnectSource, MIDIPortDispose, MIDIPortRef,
    MIDISendEventList, kMIDIInvalidClient, kMIDIInvalidPort, kMIDIObjectNotFound,
    kMIDIUnknownEndpoint,
};

use super::endpoint::{Endpoint, Protocol};
use super::events::Outgoing;
use super::watch;
use crate::app_name::app_name;
use crate::error::OpenError;

/// The app's client, or how asking CoreMIDI for it goes.
#[derive(Debug, Clone, Copy)]
enum Client {
    /// Nobody has asked, or the MIDI server that knew the last one ended.
    None,
    /// A thread waits for the answer, and callers wait with it until then.
    Asked {
        until: Instant,
    },
    Made(MIDIClientRef),
    Refused {
        why: OpenError,
        at: Instant,
    },
}

static CLIENT: Mutex<Client> = Mutex::new(Client::None);
/// Wakes the callers that wait for the answer.
static ANSWERED: Condvar = Condvar::new();

/// How long a caller waits for CoreMIDI's server, which a driver can hang.
const ANSWER_WAIT: Duration = Duration::from_secs(3);
/// How long a refusal stands before the app asks again.
const ASK_AGAIN: Duration = Duration::from_secs(5);

fn lock() -> MutexGuard<'static, Client> {
    CLIENT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns the app's client, made on first use.
///
/// A first ask waits up to [`ANSWER_WAIT`]. The app asks again [`ASK_AGAIN`]
/// after a refusal, and doesn't wait then, because each answer may take as
/// long as the first and the main thread asks at every look at the list.
///
/// A process that asks while CoreMIDI's server is stopping after its last
/// client left stays refused until the process starts again.
pub(super) fn get() -> Result<MIDIClientRef, OpenError> {
    let mut client = lock();
    loop {
        let until = match *client {
            Client::Made(made) => return Ok(made),
            Client::Asked { until } => until,
            Client::None => ask(&mut client, ANSWER_WAIT)?,
            Client::Refused { at, .. } if at.elapsed() >= ASK_AGAIN => {
                ask(&mut client, Duration::ZERO)?
            }
            Client::Refused { why, .. } => return Err(why),
        };
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(OpenError::Refused);
        }
        client = ANSWERED
            .wait_timeout(client, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Asks for the client and returns until when callers wait for it, `wait` from
/// now. A thread of its own makes the client and then runs its run loop.
fn ask(client: &mut Client, wait: Duration) -> Result<Instant, OpenError> {
    thread::Builder::new()
        .name("hapto midi".to_owned())
        .spawn(|| {
            let made = create();
            *lock() = match made {
                Ok(client) => Client::Made(client),
                Err(why) => Client::Refused {
                    why,
                    at: Instant::now(),
                },
            };
            ANSWERED.notify_all();
            if made.is_ok() {
                // CoreMIDI's run loop source keeps the run loop running for
                // as long as the client exists. If the run loop returns all
                // the same, as it would with no source left, the thread runs
                // it again a second later.
                loop {
                    CFRunLoop::run();
                    thread::sleep(Duration::from_secs(1));
                }
            }
        })
        .map_err(|_| OpenError::NoMemory)?;
    let until = Instant::now() + wait;
    *client = Client::Asked { until };
    Ok(until)
}

/// Makes a client, named after the app, whose notifications go to the
/// watch.
fn create() -> Result<MIDIClientRef, OpenError> {
    let notify = RcBlock::new(|notification: NonNull<MIDINotification>| {
        // SAFETY: CoreMIDI passes a notification that lives through the
        // call.
        watch::notified(unsafe { notification.as_ref() }.messageID);
    });
    let mut client: MIDIClientRef = 0;
    // SAFETY: the name and the block live through the call, CoreMIDI keeps
    // its own copy of the block, and `client` is a place for the result.
    let status = unsafe {
        MIDIClientCreateWithBlock(
            &CFString::from_str(app_name()),
            NonNull::from(&mut client),
            RcBlock::as_ptr(&notify),
        )
    };
    check(status).map(|()| client)
}

/// Returns `Ok` for a status of 0, and otherwise the error it means.
///
/// A client or a port that CoreMIDI doesn't know went with its server, and so
/// did every device that the app opened with it.
#[allow(non_upper_case_globals, reason = "CoreMIDI's own names")]
pub(super) fn check(status: i32) -> Result<(), OpenError> {
    match status {
        0 => Ok(()),
        kMIDIObjectNotFound | kMIDIUnknownEndpoint | kMIDIInvalidClient | kMIDIInvalidPort => {
            Err(OpenError::Gone)
        }
        _ => Err(OpenError::System(status.cast_unsigned())),
    }
}

/// Returns what the `status` of a call with the app's `client` means, as
/// [`check`] does, and forgets a client that CoreMIDI doesn't know, so the
/// next call makes another.
pub(super) fn check_with(client: MIDIClientRef, status: i32) -> Result<(), OpenError> {
    if status == kMIDIInvalidClient {
        let mut kept = lock();
        if matches!(*kept, Client::Made(made) if made == client) {
            *kept = Client::None;
        }
    }
    check(status)
}

/// A port of the app's client, which is disposed of when it drops.
#[derive(Debug)]
struct PortRef(MIDIPortRef);

impl Drop for PortRef {
    fn drop(&mut self) {
        // SAFETY: the port is this one's own, and it is disposed of once.
        unsafe { MIDIPortDispose(self.0) };
    }
}

/// An input port, connected to one source.
#[derive(Debug)]
pub(super) struct InputPort {
    /// The port, which is disposed of when this drops.
    _port: PortRef,
}

impl InputPort {
    /// Makes an input port named `name` that receives MIDI in `protocol`,
    /// and connects it to `source`.
    ///
    /// CoreMIDI translates a source that sends the other protocol, and it
    /// calls `receive` with each list of packets that arrives, on a thread
    /// of its own.
    pub(super) fn connect(
        name: &str,
        source: Endpoint,
        protocol: Protocol,
        receive: impl Fn(NonNull<MIDIEventList>) + Send + Sync + 'static,
    ) -> Result<InputPort, OpenError> {
        let client = get()?;
        let block = RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
            receive(list);
        });
        let mut port: MIDIPortRef = 0;
        // SAFETY: the name and the block live through the call, CoreMIDI
        // keeps its own copy of the block until the port is disposed of,
        // and `port` is a place for the result.
        let status = unsafe {
            MIDIInputPortCreateWithProtocol(
                client,
                &CFString::from_str(name),
                protocol.id(),
                NonNull::from(&mut port),
                RcBlock::as_ptr(&block),
            )
        };
        check_with(client, status)?;
        let port = PortRef(port);
        // CoreMIDI doesn't say whether disposing of a port frees its copy of
        // the block while a call of it still runs. So this one is never
        // freed, which costs a few bytes for each open.
        std::mem::forget(block);
        // SAFETY: the port is this one's own, and no context pointer is
        // given.
        check(unsafe { MIDIPortConnectSource(port.0, source.0, ptr::null_mut()) })?;
        Ok(InputPort { _port: port })
    }
}

/// An output port.
#[derive(Debug)]
pub(super) struct OutputPort(PortRef);

impl OutputPort {
    /// Makes an output port named `name`.
    pub(super) fn new(name: &str) -> Result<OutputPort, OpenError> {
        let client = get()?;
        let mut port: MIDIPortRef = 0;
        // SAFETY: the name lives through the call, and `port` is a place for
        // the result.
        let status = unsafe {
            MIDIOutputPortCreate(client, &CFString::from_str(name), NonNull::from(&mut port))
        };
        check_with(client, status).map(|()| OutputPort(PortRef(port)))
    }

    /// Sends `list` to `destination`, each packet at its stamp.
    pub(super) fn send(&self, destination: Endpoint, list: &Outgoing) -> Result<(), OpenError> {
        // SAFETY: the port is this one's own, and the list is whole and
        // lives through the call, which reads it and keeps no pointer to it.
        check(unsafe { MIDISendEventList(self.0.0, destination.0, list.as_list()) })
    }
}

/// Returns the app's client, for the backend's tests to make virtual sources
/// and destinations with. If a test made a client of its own first, on a
/// thread that runs no run loop, CoreMIDI would deliver the backend's
/// notifications to that thread, and the backend would never get them.
#[cfg(test)]
pub(super) fn for_tests() -> MIDIClientRef {
    get().expect("these tests need CoreMIDI's server")
}
