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
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2_core_foundation::{CFRunLoop, CFString};
use objc2_core_midi::{
    MIDIClientCreateWithBlock, MIDIClientRef, MIDIEventList, MIDIInputPortCreateWithProtocol,
    MIDINotification, MIDIOutputPortCreate, MIDIPortConnectSource, MIDIPortDispose, MIDIPortRef,
    MIDISendEventList, kMIDIObjectNotFound, kMIDIUnknownEndpoint,
};

use super::endpoint::{Endpoint, Protocol};
use super::events::Outgoing;
use super::watch;
use crate::error::OpenError;

/// The app's client, once it has been made.
static CLIENT: Mutex<Option<MIDIClientRef>> = Mutex::new(None);

/// Returns the app's client, made on first use.
///
/// If it can't be made, as when CoreMIDI's server can't be reached, the
/// next call tries again.
pub(super) fn get() -> Result<MIDIClientRef, OpenError> {
    let mut client = CLIENT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(client) = *client {
        return Ok(client);
    }
    let made = start()?;
    *client = Some(made);
    Ok(made)
}

/// Makes the client on a thread of its own, which then runs its run loop.
fn start() -> Result<MIDIClientRef, OpenError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("hapto midi".to_owned())
        .spawn(move || {
            let client = create();
            let created = client.is_ok();
            let _ = sender.send(client);
            if created {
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
    receiver.recv().unwrap_or(Err(OpenError::NoMemory))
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
            &CFString::from_str(&app_name()),
            NonNull::from(&mut client),
            RcBlock::as_ptr(&notify),
        )
    };
    check(status).map(|()| client)
}

/// Returns the app's name, which is its executable's file name without the
/// extension, or "Hapto" if that can't be read.
fn app_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "Hapto".to_owned())
}

/// Returns `Ok` for a status of 0, and otherwise the error it means.
fn check(status: i32) -> Result<(), OpenError> {
    match status {
        0 => Ok(()),
        _ if status == kMIDIObjectNotFound || status == kMIDIUnknownEndpoint => {
            Err(OpenError::Gone)
        }
        _ => Err(OpenError::System(status.cast_unsigned())),
    }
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
        check(status)?;
        let port = PortRef(port);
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
        check(status).map(|()| OutputPort(PortRef(port)))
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
