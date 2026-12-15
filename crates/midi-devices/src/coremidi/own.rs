//! The app's own endpoints, which CoreMIDI offers to other apps as UMP
//! endpoints on macOS 15 and later.
//!
//! A `MIDIUMPMutableEndpoint` holds a virtual source, which other apps read,
//! and a virtual destination, which they send to. What they send reaches
//! the block that made the destination, on CoreMIDI's thread. The block
//! replies to each UMP Stream message on the source, through [`Replies`],
//! and hands every other message to the input that is open on the endpoint,
//! if one is. What the app sends goes out on the source too.
//!
//! The backend's own list leaves out each endpoint's source and destination,
//! so the app never reads back what it sends there.
//!
//! Apple asks for every call to the endpoint to be made on the main thread.
//! macOS 15 refuses to register an endpoint's function blocks on another
//! thread, where macOS 26 takes them, so an endpoint is made on the main
//! thread alone.

#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_core_midi::{
    MIDI2DeviceInfo, MIDI2DeviceManufacturer, MIDI2DeviceRevisionLevel, MIDIEventList,
    MIDIProtocolID, MIDIReceivedEventList, MIDITimeStamp, MIDIUMPFunctionBlockDirection,
    MIDIUMPFunctionBlockMIDI1Info, MIDIUMPFunctionBlockUIHint, MIDIUMPMutableEndpoint,
    MIDIUMPMutableFunctionBlock,
};
use objc2_foundation::{NSArray, NSError, NSString};

use hapto_ump::Packets;

use super::endpoint::{Endpoint as Source, Protocol};
use super::events::{self, Outgoing};
use super::{client, time};
use crate::endpoint::stream::{Replies, is_stream};
use crate::endpoint::{BlockDirection, EndpointError, EndpointInfo, own_key};
use crate::error::OpenError;
use crate::id::DeviceId;
use crate::ring::Producer;

/// Why an endpoint isn't made off the main thread.
pub(super) const OFF_MAIN_THREAD: &str = "on macOS the endpoint must be made on the main thread, \
    as Apple asks for CoreMIDI's UMP endpoints, and this call came from another thread";

/// The app's own endpoints that are made, for the life of the process.
static OWN: Mutex<Vec<Arc<Shared>>> = Mutex::new(Vec::new());

fn own() -> MutexGuard<'static, Vec<Arc<Shared>>> {
    OWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one of the app's own endpoints shares with the destination's block,
/// its input and its output.
pub(super) struct Shared {
    /// The endpoint's product instance id.
    key: String,
    /// The source that other apps read, 0 until the endpoint is made.
    source: AtomicU32,
    /// The destination that other apps send to, 0 until the endpoint is
    /// made.
    destination: AtomicU32,
    /// Whether the endpoint was dropped.
    dropped: AtomicBool,
    /// The input open on the endpoint, which the block reads into.
    reading: Mutex<Option<Producer>>,
    replies: Replies,
    /// The list that the replies go out in, allocated once.
    answer: Mutex<Outgoing>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("key", &self.key)
            .field("dropped", &self.is_dropped())
            .finish_non_exhaustive()
    }
}

impl Shared {
    /// Reads one packet of a list that another app sent, `words` stamped
    /// `stamp`: replies to each UMP Stream message, and hands the rest to
    /// the open input.
    ///
    /// Thread: CoreMIDI's.
    fn receive(&self, stamp: MIDITimeStamp, words: &[u32]) {
        let at = time::instant(stamp);
        // A message that the packet's end cuts short is dropped.
        for event in Packets::new(words, 0).flatten() {
            if is_stream(event.words[0]) {
                self.answer(event.words);
            } else if let Some(producer) = lock(&self.reading).as_mut() {
                producer.push(at, event.words);
            }
        }
    }

    /// Sends the replies to the UMP Stream message `words` on the source.
    fn answer(&self, words: [u32; 4]) {
        let mut list = lock(&self.answer);
        list.clear();
        self.replies.answer(words, |packet| {
            if list.has_room(4) {
                list.push(0, &packet);
            }
        });
        if !list.is_empty() {
            // A failure leaves the asking app without its reply, which it
            // can ask for again.
            let _ = self.send(&list);
        }
    }

    /// Sends `list` to the apps that read the endpoint.
    pub(super) fn send(&self, list: &Outgoing) -> Result<(), OpenError> {
        let source = self.source.load(Ordering::Acquire);
        if source == 0 || self.dropped.load(Ordering::Acquire) {
            return Err(OpenError::Gone);
        }
        // SAFETY: the source is the endpoint's own, which lives while the
        // endpoint isn't dropped, and the list is whole and lives through the
        // call, which reads it and keeps no pointer to it.
        let status = unsafe { MIDIReceivedEventList(source, list.as_list()) };
        if status == 0 {
            Ok(())
        } else {
            Err(OpenError::System(status.cast_unsigned()))
        }
    }

    /// Returns whether the endpoint has been dropped.
    pub(super) fn is_dropped(&self) -> bool {
        self.dropped.load(Ordering::Acquire)
    }

    /// Puts `producer` in place for the block to read into, unless an input
    /// is open on the endpoint already, which gets it back.
    pub(super) fn attach(&self, producer: Producer) -> Result<(), Producer> {
        let mut reading = lock(&self.reading);
        if reading.is_some() {
            return Err(producer);
        }
        *reading = Some(producer);
        Ok(())
    }

    /// Takes back the open input's producer, after which the block reads
    /// into nothing.
    pub(super) fn detach(&self) -> Option<Producer> {
        lock(&self.reading).take()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns the app's own endpoint whose device `id` names, if it is made.
pub(super) fn find(id: &DeviceId) -> Option<Arc<Shared>> {
    let key = own_key(id)?;
    own()
        .iter()
        .find(|shared| shared.key == key && !shared.is_dropped())
        .cloned()
}

/// Returns whether `endpoint` is the source or destination of one of the
/// app's own endpoints, which the list leaves out.
pub(super) fn holds(endpoint: Source) -> bool {
    own().iter().any(|shared| {
        shared.source.load(Ordering::Acquire) == endpoint.0
            || shared.destination.load(Ordering::Acquire) == endpoint.0
    })
}

/// One of the app's own endpoints, which CoreMIDI removes when this drops.
pub(crate) struct Endpoint {
    shared: Arc<Shared>,
    endpoint: Retained<MIDIUMPMutableEndpoint>,
    /// The block that reads what other apps send, which CoreMIDI calls.
    _receive: RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)>,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("key", &self.shared.key)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// Makes the UMP endpoint that `info` declares, with its function
    /// blocks, and turns it on.
    ///
    /// It declares the MIDI 2.0 Protocol, and its blocks are static.
    pub(crate) fn new(info: &EndpointInfo) -> Result<Endpoint, EndpointError> {
        if AnyClass::get(c"MIDIUMPMutableEndpoint").is_none() {
            return Err(EndpointError::OldMacOs);
        }
        if MainThreadMarker::new().is_none() {
            return Err(EndpointError::Refused(OFF_MAIN_THREAD.to_owned()));
        }
        // The app's client comes first, as for a list, so CoreMIDI's
        // notifications reach its thread.
        client::get()
            .map_err(|why| refused(&format!("made no client for the app: {why}"), None))?;
        let key = info.product_instance_id.clone();
        if own()
            .iter()
            .any(|shared| shared.key == key && !shared.is_dropped())
        {
            return Err(EndpointError::Taken);
        }
        let shared = Arc::new(Shared {
            key,
            source: AtomicU32::new(0),
            destination: AtomicU32::new(0),
            dropped: AtomicBool::new(false),
            reading: Mutex::new(None),
            replies: Replies::new(info),
            answer: Mutex::new(Outgoing::new(Protocol::Midi2)),
        });
        let receiving = Arc::clone(&shared);
        let receive: RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)> =
            RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
                // SAFETY: CoreMIDI hands the block a whole list that lives
                // through the call.
                unsafe {
                    events::for_each_packet(list, |stamp, words| receiving.receive(stamp, words));
                }
            });
        let endpoint = made(info, &receive)?;
        // SAFETY: the endpoint is made, and its source and destination live
        // with it.
        let (source, destination) = unsafe { (endpoint.MIDISource(), endpoint.MIDIDestination()) };
        shared.source.store(source, Ordering::Release);
        shared.destination.store(destination, Ordering::Release);
        {
            let mut table = own();
            table.retain(|kept| !kept.is_dropped());
            table.push(Arc::clone(&shared));
        }
        Ok(Endpoint {
            shared,
            endpoint,
            _receive: receive,
        })
    }

    /// Returns whether CoreMIDI has removed the endpoint, which it never does
    /// while the app's client lives.
    pub(crate) fn is_gone(&self) -> bool {
        false
    }

    /// Returns the devices that other apps open for the endpoint, which the
    /// app's own list leaves out.
    pub(crate) fn others_devices(&self) -> Vec<crate::Device> {
        super::others_devices(|endpoint| {
            endpoint.0 == self.shared.source.load(Ordering::Acquire)
                || endpoint.0 == self.shared.destination.load(Ordering::Acquire)
        })
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.shared.dropped.store(true, Ordering::Release);
        // SAFETY: the endpoint is the app's own, made on this thread.
        let _ = unsafe { self.endpoint.setEnabled_error(false) };
    }
}

/// Makes the endpoint that `info` declares, its destination calling
/// `receive`, and turns it on.
fn made(
    info: &EndpointInfo,
    receive: &RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)>,
) -> Result<Retained<MIDIUMPMutableEndpoint>, EndpointError> {
    let identity = &info.identity;
    // SAFETY: each field is within its width, which `EndpointInfo::check`
    // checked.
    let device = unsafe {
        MIDI2DeviceInfo::initWithManufacturerID_family_modelNumber_revisionLevel(
            MIDI2DeviceInfo::alloc(),
            MIDI2DeviceManufacturer {
                sysExIDByte: identity.manufacturer,
            },
            identity.family,
            identity.model,
            MIDI2DeviceRevisionLevel {
                revisionLevel: identity.revision,
            },
        )
    };
    // SAFETY: the strings and the device's information live through the
    // call, and CoreMIDI keeps its own copy of the block.
    let endpoint = unsafe {
        MIDIUMPMutableEndpoint::initWithName_deviceInfo_productInstanceID_MIDIProtocol_destinationCallback(
            MIDIUMPMutableEndpoint::alloc(),
            &NSString::from_str(&info.name),
            &device,
            &NSString::from_str(&info.product_instance_id),
            MIDIProtocolID::Protocol_2_0,
            RcBlock::as_ptr(receive),
        )
    }
    .ok_or_else(|| refused("made no UMP endpoint: its initializer returned nil", None))?;
    let mut blocks = Vec::with_capacity(info.blocks.len());
    for (number, block) in info.blocks.iter().enumerate() {
        let made = function_block(block).ok_or_else(|| {
            let what = format!(
                "made no function block {number}, {:?}: its initializer returned nil",
                block.name
            );
            refused(&what, None)
        })?;
        blocks.push(made);
    }
    if !blocks.is_empty() {
        let blocks = NSArray::from_retained_slice(&blocks);
        // SAFETY: the endpoint isn't on yet, as registering asks.
        unsafe { endpoint.registerFunctionBlocks_markAsStatic_error(&blocks, true) }
            .map_err(|error| refused("didn't register the function blocks", Some(&error)))?;
    }
    // SAFETY: the endpoint and its blocks are whole.
    unsafe { endpoint.setEnabled_error(true) }
        .map_err(|error| refused("didn't turn the endpoint on", Some(&error)))?;
    Ok(endpoint)
}

/// Returns the refusal of CoreMIDI's step `what`, with `error`'s
/// description, code and domain when CoreMIDI gave one.
///
/// A call that fails without setting its error gets one of objc2's own, in
/// the domain [`NO_ERROR`], which says nothing to a reader, so the refusal
/// says that CoreMIDI gave no reason.
fn refused(what: &str, error: Option<&NSError>) -> EndpointError {
    let reason = error
        .filter(|error| error.domain().to_string() != NO_ERROR)
        .map_or_else(
            || " and gave no reason".to_owned(),
            |error| {
                format!(
                    " ({}, error {} in {})",
                    error.localizedDescription(),
                    error.code(),
                    error.domain()
                )
            },
        );
    EndpointError::Refused(format!("CoreMIDI {what}{reason}"))
}

/// The domain of the error that objc2 makes when a call fails and sets no
/// error of its own.
const NO_ERROR: &str = "__objc2.missingError";

/// Returns CoreMIDI's function block for `block`, on, with no SysEx8 stream,
/// or `None` if CoreMIDI refuses it.
fn function_block(
    block: &crate::endpoint::FunctionBlock,
) -> Option<Retained<MIDIUMPMutableFunctionBlock>> {
    let (direction, hint) = match block.direction {
        BlockDirection::Input => (
            MIDIUMPFunctionBlockDirection::Input,
            MIDIUMPFunctionBlockUIHint::Receiver,
        ),
        BlockDirection::Output => (
            MIDIUMPFunctionBlockDirection::Output,
            MIDIUMPFunctionBlockUIHint::Sender,
        ),
        BlockDirection::Bidirectional => (
            MIDIUMPFunctionBlockDirection::Bidirectional,
            MIDIUMPFunctionBlockUIHint::SenderReceiver,
        ),
    };
    // SAFETY: the name lives through the call, and the groups are within
    // 16, which `EndpointInfo::check` checked.
    unsafe {
        MIDIUMPMutableFunctionBlock::initWithName_direction_firstGroup_totalGroupsSpanned_maxSysEx8Streams_MIDI1Info_UIHint_isEnabled(
            MIDIUMPMutableFunctionBlock::alloc(),
            &NSString::from_str(&block.name),
            direction,
            block.first_group,
            block.groups,
            0,
            MIDIUMPFunctionBlockMIDI1Info::NotMIDI1,
            hint,
            true,
        )
    }
}
