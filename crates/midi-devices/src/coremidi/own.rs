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
//! Apple asks for every call to the endpoint to be made on the main thread,
//! so an endpoint is made on the main thread alone.
//!
//! macOS 15 registers an endpoint's function blocks and then says that the
//! call failed, without an error. So a registration that fails without an
//! error counts as done when the endpoint holds exactly the blocks that it
//! registered ([`Held::is`]). A refusal for now is tried again, as below,
//! and any other failure refuses the endpoint, after its source and
//! destination are disposed, so a refused endpoint leaves neither in other
//! apps' lists.
//!
//! The main thread of an app that doesn't run AppKit's event loop has no
//! autorelease pool, so an object that CoreMIDI autoreleases there is never
//! released. A block's `UMPEndpoint` may return the endpoint autoreleased,
//! and an endpoint that something still holds stays in other apps' lists. So
//! the endpoint is made, checked, turned off and released inside pools of
//! its own.
//!
//! macOS 15 kept the endpoint's source and destination, and its place in the
//! manager's list, after the endpoint was turned off and released, until
//! the app quit. So when the endpoint drops, the app also disposes its
//! source and destination after it turns it off. Before that, each output
//! on the endpoint ends its notes, which nothing could end afterwards.
//!
//! CoreMIDI sometimes refuses to register an endpoint's blocks or to turn it
//! on with `kMIDINotPermitted`, as on macOS 15 just after another endpoint
//! dropped, and takes the same call a moment later. So each of those calls
//! is tried again after such a refusal, after waits that double from 10 ms
//! up to 200 ms ([`retry_waits`]), which add up to 2 s at most for the two
//! calls of one endpoint. The waits run in [`Endpoint::new`], on the main
//! thread, never on the audio thread.
//!
//! What the endpoint sends on its source carries the host's time, because a
//! virtual source reads a timestamp of 0 as 0, not as now.

#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyClass;
use objc2::{AllocAnyThread, MainThreadMarker, msg_send};
use objc2_core_midi::{
    MIDI2DeviceInfo, MIDI2DeviceManufacturer, MIDI2DeviceRevisionLevel, MIDIEndpointDispose,
    MIDIEventList, MIDIProtocolID, MIDIReceivedEventList, MIDITimeStamp, MIDIUMPEndpoint,
    MIDIUMPEndpointManager, MIDIUMPFunctionBlockDirection, MIDIUMPFunctionBlockMIDI1Info,
    MIDIUMPFunctionBlockUIHint, MIDIUMPMutableEndpoint, MIDIUMPMutableFunctionBlock,
    kMIDINotPermitted,
};
use objc2_foundation::{NSArray, NSError, NSString};

use hapto_ump::Packets;

use super::endpoint::{Endpoint as Source, Protocol};
use super::events::{self, Outgoing};
use super::signal::Signal;
use super::{client, time};
use crate::api::ApiError;
use crate::endpoint::stream::{Replies, is_stream};
use crate::endpoint::{BlockDirection, EndpointError, EndpointInfo, FunctionBlock, own_key};
use crate::error::OpenError;
use crate::id::{Device, DeviceId, Direction};
use crate::ring::Producer;
use crate::worker::Stop;

/// How long an endpoint that drops waits for its outputs to end their notes,
/// which takes them well under a millisecond.
const OUTPUTS_WAIT: Duration = Duration::from_millis(200);

/// How long passes before an endpoint's source is looked up again.
const LOOK_AGAIN: Duration = Duration::from_millis(500);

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
    /// The outputs that opened on the endpoint.
    outputs: Mutex<Vec<OpenOutput>>,
    replies: Replies,
    /// The list that the replies go out in, allocated once.
    answer: Mutex<Outgoing>,
}

/// What an endpoint that drops ends one of its outputs with.
struct OpenOutput {
    /// Tells the output's thread to end its notes and return.
    stop: Stop,
    wake: Arc<Signal>,
    /// Disconnects as the thread returns.
    ended: mpsc::Receiver<()>,
}

impl OpenOutput {
    /// Returns whether the output's thread still runs.
    fn is_running(&self) -> bool {
        self.ended.try_recv() != Err(mpsc::TryRecvError::Disconnected)
    }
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
        let now = time::host_now();
        self.replies.answer(words, |packet| {
            if list.has_room(4) {
                list.push(now, &packet);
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
        // SAFETY: the list is whole and lives through the call, which reads
        // it and keeps no pointer to it. The source may be disposed while
        // this runs, as the endpoint drops, and CoreMIDI looks a ref up and
        // returns an error for one that is gone.
        client::check(unsafe { MIDIReceivedEventList(source, list.as_list()) })
    }

    /// Adds an output, whose thread ends its notes and returns once `stop` is
    /// set and `wake` has woken it, and returns what the thread is to hold
    /// until then.
    pub(super) fn add_output(&self, stop: Stop, wake: Arc<Signal>) -> mpsc::Sender<()> {
        let (running, ended) = mpsc::channel();
        let mut outputs = lock(&self.outputs);
        outputs.retain(OpenOutput::is_running);
        outputs.push(OpenOutput { stop, wake, ended });
        running
    }

    /// Has every output end its notes and close, and waits for them at most
    /// [`OUTPUTS_WAIT`].
    fn end_outputs(&self) {
        let outputs = std::mem::take(&mut *lock(&self.outputs));
        for output in &outputs {
            output.stop.set();
            output.wake.set();
        }
        let until = Instant::now() + OUTPUTS_WAIT;
        for output in &outputs {
            // Nothing is ever sent, so this returns as the thread ends.
            let _ = output
                .ended
                .recv_timeout(until.saturating_duration_since(Instant::now()));
        }
    }

    /// Returns the endpoint's source or destination, as another app's input
    /// or output.
    fn side(&self, direction: Direction) -> Source {
        let side = match direction {
            Direction::Input => &self.source,
            Direction::Output => &self.destination,
        };
        Source(side.load(Ordering::Acquire))
    }

    /// Returns whether CoreMIDI lists the endpoint's source.
    fn is_listed(&self) -> bool {
        Source::all(Direction::Input).contains(&self.side(Direction::Input))
    }

    /// Returns whether the endpoint has been dropped, or CoreMIDI removed it.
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

/// Returns the id of the device that another app opens for `side`, an own
/// endpoint's source or destination. No device in the app's list has such an
/// id, so only a test that asked for the device opens it.
fn others_id(side: Source, direction: Direction) -> DeviceId {
    DeviceId::new(direction, &format!("own side:{}", side.0), 0)
}

/// Returns the source or destination that `id`, as [`others_id`] makes one,
/// names.
pub(super) fn others_side(direction: Direction, id: &DeviceId) -> Option<Source> {
    own()
        .iter()
        .filter(|shared| !shared.is_dropped())
        .map(|shared| shared.side(direction))
        .find(|side| others_id(*side, direction) == *id)
}

/// Returns whether `endpoint` is the source or destination of one of the
/// app's own endpoints, which the list leaves out.
pub(super) fn holds(endpoint: Source) -> bool {
    own().iter().any(|shared| {
        shared.source.load(Ordering::Acquire) == endpoint.0
            || shared.destination.load(Ordering::Acquire) == endpoint.0
    })
}

/// One UMP endpoint as CoreMIDI's manager lists it: its source, its
/// destination and its product instance id.
pub(super) struct ListedEndpoint {
    pub(super) source: u32,
    pub(super) destination: u32,
    pub(super) product_instance_id: String,
}

/// Returns the UMP endpoints that CoreMIDI's manager lists, every app's,
/// or none before macOS 15, which has no manager.
///
/// objc2's bindings say that the list and an endpoint's product instance
/// id are never nil, and panic if one is, so both are read through
/// `msg_send!` as optional, inside a pool of their own.
pub(super) fn listed_endpoints() -> Vec<ListedEndpoint> {
    if AnyClass::get(c"MIDIUMPEndpointManager").is_none() {
        return Vec::new();
    }
    autoreleasepool(|_| {
        // SAFETY: the manager is CoreMIDI's singleton, which macOS 15 has.
        let manager = unsafe { MIDIUMPEndpointManager::sharedInstance() };
        // SAFETY: the getter takes nothing and returns a copy of the list, or
        // nil.
        let endpoints: Option<Retained<NSArray<MIDIUMPEndpoint>>> =
            unsafe { msg_send![&*manager, UMPEndpoints] };
        let Some(endpoints) = endpoints else {
            return Vec::new();
        };
        endpoints
            .to_vec()
            .iter()
            .filter_map(|endpoint| {
                // SAFETY: each getter takes nothing and reads a property of an
                // endpoint that the list holds while this reads it.
                let id: Option<Retained<NSString>> =
                    unsafe { msg_send![&**endpoint, productInstanceID] };
                // SAFETY: as above, and the two return refs.
                let (source, destination) =
                    unsafe { (endpoint.MIDISource(), endpoint.MIDIDestination()) };
                Some(ListedEndpoint {
                    source,
                    destination,
                    product_instance_id: id?.to_string(),
                })
            })
            .collect()
    })
}

/// One of the app's own endpoints, which CoreMIDI removes when this drops.
pub(crate) struct Endpoint {
    shared: Arc<Shared>,
    /// CoreMIDI's endpoint, which `drop` releases inside a pool.
    endpoint: ManuallyDrop<Retained<MIDIUMPMutableEndpoint>>,
    /// The block that reads what other apps send, which CoreMIDI calls.
    _receive: RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)>,
    /// When the source was last looked up, and whether CoreMIDI has listed it
    /// yet.
    looked: Cell<(Instant, bool)>,
    is_down: Cell<bool>,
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
        client::get().map_err(|why| {
            EndpointError::Api(match why {
                OpenError::Refused => ApiError::TimedOut,
                _ => ApiError::ServiceOff,
            })
        })?;
        let key = info.product_instance_id.clone();
        // Another app's endpoint with the id is in the manager's list, which
        // a DAW reads and joins endpoints in by their ids.
        // An endpoint of another copy of the app tags its sides at once,
        // where the manager may list it only later.
        // The manager may keep one that was dropped, whose source is gone.
        let sources = Source::all(Direction::Input);
        let taken = own()
            .iter()
            .any(|shared| shared.key == key && !shared.is_dropped())
            || Source::is_tagged(&key)
            || listed_endpoints().iter().any(|endpoint| {
                endpoint.product_instance_id == key && sources.contains(&Source(endpoint.source))
            });
        if taken {
            return Err(EndpointError::Taken);
        }
        let shared = Arc::new(Shared {
            key,
            source: AtomicU32::new(0),
            destination: AtomicU32::new(0),
            dropped: AtomicBool::new(false),
            reading: Mutex::new(None),
            outputs: Mutex::default(),
            replies: Replies::new(info),
            answer: Mutex::new(Outgoing::new(Protocol::Midi2)),
        });
        // In the table before the sides are made, so the list leaves them out
        // as soon as CoreMIDI lists them.
        {
            let mut table = own();
            table.retain(|kept| !kept.is_dropped());
            table.push(Arc::clone(&shared));
        }
        let receiving = Arc::clone(&shared);
        let receive: RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)> =
            RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
                // SAFETY: CoreMIDI hands the block a whole list that lives
                // through the call.
                unsafe {
                    events::for_each_packet(list, |stamp, words| receiving.receive(stamp, words));
                }
            });
        let endpoint = match autoreleasepool(|_| made(info, &receive, &shared)) {
            Ok(endpoint) => endpoint,
            Err(why) => {
                shared.dropped.store(true, Ordering::Release);
                own().retain(|kept| !Arc::ptr_eq(kept, &shared));
                return Err(why);
            }
        };
        let is_there = shared.is_listed();
        Ok(Endpoint {
            shared,
            endpoint: ManuallyDrop::new(endpoint),
            _receive: receive,
            looked: Cell::new((Instant::now(), is_there)),
            is_down: Cell::default(),
        })
    }

    /// Returns whether CoreMIDI has removed the endpoint, as it does when its
    /// server ends. The source is looked up once each [`LOOK_AGAIN`] at most,
    /// because the app asks at every tick, and no notification comes from a
    /// server that has ended.
    pub(crate) fn is_gone(&self) -> bool {
        let (looked, was_there) = self.looked.get();
        if looked.elapsed() >= LOOK_AGAIN {
            let is_there = self.shared.is_listed();
            self.looked.set((Instant::now(), was_there || is_there));
            if was_there && !is_there {
                self.shared.dropped.store(true, Ordering::Release);
            }
        }
        self.shared.is_dropped()
    }

    /// Returns the devices that other apps open for the endpoint, which the
    /// app's own list leaves out.
    pub(crate) fn others_devices(&self) -> Vec<Device> {
        [Direction::Input, Direction::Output]
            .into_iter()
            .map(|direction| (direction, self.shared.side(direction)))
            .filter(|(direction, side)| Source::all(*direction).contains(side))
            .map(|(direction, side)| {
                let name = side.name().unwrap_or_default();
                Device::new(others_id(side, direction), name, direction)
            })
            .collect()
    }

    /// Returns whether the endpoint holds exactly `blocks`, as a
    /// registration that failed without an error must leave them, or what
    /// it holds instead.
    pub(crate) fn holds_blocks(&self, blocks: &[FunctionBlock]) -> Result<(), String> {
        let held = Held::of(&self.endpoint);
        if held.is(blocks) {
            Ok(())
        } else {
            Err(format!("{held:?}"))
        }
    }
}

impl Endpoint {
    /// Has the endpoint's outputs end their notes, turns the endpoint off,
    /// which takes it from CoreMIDI's list of UMP endpoints, then disposes
    /// its source and destination, once, and returns what each step returned.
    fn take_down(&self) -> String {
        if self.is_down.replace(true) {
            return "the endpoint was taken down before".to_owned();
        }
        self.shared.end_outputs();
        self.shared.dropped.store(true, Ordering::Release);
        autoreleasepool(|_| {
            let off = match set_enabled(&self.endpoint, false) {
                Ok(()) => "turning it off returned no error".to_owned(),
                Err(error) => format!(
                    "CoreMIDI didn't turn the endpoint off{}",
                    why(error.as_deref())
                ),
            };
            let source = self.shared.source.load(Ordering::Acquire);
            let destination = self.shared.destination.load(Ordering::Acquire);
            // SAFETY: each ref is the endpoint's own, and CoreMIDI returns an
            // error for one that it has disposed of already, or that isn't
            // the app's to dispose of.
            let (source, destination) = unsafe {
                (
                    MIDIEndpointDispose(source),
                    MIDIEndpointDispose(destination),
                )
            };
            format!(
                "{off}, disposing its source returned {source}, and disposing its destination \
                 returned {destination}"
            )
        })
    }

    /// Takes the endpoint down and releases it, as dropping it does, and
    /// returns what each step of taking it down returned.
    pub(crate) fn drop_saying(self) -> String {
        let said = self.take_down();
        drop(self);
        said
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.take_down();
        autoreleasepool(|_| {
            // SAFETY: nothing reads the field after this, which drops it.
            unsafe { ManuallyDrop::drop(&mut self.endpoint) };
        });
    }
}

/// An endpoint's source and destination, which a refused endpoint
/// disposes when this drops, so neither stays in other apps' lists.
struct Sides {
    source: u32,
    destination: u32,
    /// Whether the endpoint was made, which keeps them.
    made: bool,
}

impl Drop for Sides {
    fn drop(&mut self) {
        if !self.made {
            // SAFETY: each ref is the refused endpoint's own, and CoreMIDI
            // returns an error for one that it has disposed of already.
            unsafe {
                MIDIEndpointDispose(self.source);
                MIDIEndpointDispose(self.destination);
            }
        }
    }
}

/// Makes the endpoint that `info` declares, its destination calling
/// `receive`, and turns it on. `shared` gets the source and destination as
/// soon as they are made, so the replies go out while the blocks are
/// registered and the endpoint is turned on.
fn made(
    info: &EndpointInfo,
    receive: &RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)>,
    shared: &Shared,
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
    // SAFETY: the endpoint is made, and its source and destination live with
    // it.
    let (source, destination) = unsafe { (endpoint.MIDISource(), endpoint.MIDIDestination()) };
    shared.source.store(source, Ordering::Release);
    shared.destination.store(destination, Ordering::Release);
    // Another process reads the tags at once. If CoreMIDI refuses them,
    // another process finds the endpoint through the manager alone.
    for side in [source, destination] {
        let _ = Source(side).tag_product_instance_id(&info.product_instance_id);
    }
    let mut sides = Sides {
        source,
        destination,
        made: false,
    };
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
    // Even an empty list is registered, so that CoreMIDI says the blocks
    // are static, as the endpoint's Endpoint Info Notification does.
    let blocks = NSArray::from_retained_slice(&blocks);
    let mut waited = Duration::ZERO;
    let (registered, again) = retried(
        || register(&endpoint, &blocks),
        is_for_now,
        std::thread::sleep,
        &mut waited,
    );
    match registered {
        Ok(()) => {}
        // macOS 15 registers the blocks and then fails without an error.
        Err(None) if Held::of(&endpoint).is(&info.blocks) => {}
        Err(None) => {
            return Err(EndpointError::Refused(format!(
                "CoreMIDI didn't register the function blocks{} and gave no reason, and the \
                 endpoint doesn't hold them as registered",
                tries(again)
            )));
        }
        Err(Some(error)) => {
            let what = format!("didn't register the function blocks{}", tries(again));
            return Err(refused(&what, Some(&error)));
        }
    }
    let (on, again) = retried(
        || set_enabled(&endpoint, true),
        is_for_now,
        std::thread::sleep,
        &mut waited,
    );
    on.map_err(|error| {
        let what = format!("didn't turn the endpoint on{}", tries(again));
        refused(&what, error.as_deref())
    })?;
    sides.made = true;
    Ok(endpoint)
}

/// Registers `blocks` on `endpoint`, static, and returns CoreMIDI's error
/// if it says that the call failed, or `None` in it if it gave none.
///
/// It reads the error through a pointer of its own, so a failure without
/// one is told apart without objc2's stand-in error.
fn register(
    endpoint: &MIDIUMPMutableEndpoint,
    blocks: &NSArray<MIDIUMPMutableFunctionBlock>,
) -> Result<(), Option<Retained<NSError>>> {
    let mut error: *mut NSError = ptr::null_mut();
    // SAFETY: the endpoint isn't on yet, as registering asks, its blocks are
    // whole, and `error` is a place for CoreMIDI's error, which lives
    // through the call.
    let done: bool = unsafe {
        msg_send![endpoint, registerFunctionBlocks: blocks, markAsStatic: true, error: &mut error]
    };
    outcome(done, error)
}

/// Turns `endpoint` on or off, as `on` says, and returns CoreMIDI's error
/// if it says that the call failed, or `None` in it if it gave none.
fn set_enabled(
    endpoint: &MIDIUMPMutableEndpoint,
    on: bool,
) -> Result<(), Option<Retained<NSError>>> {
    let mut error: *mut NSError = ptr::null_mut();
    // SAFETY: the endpoint is whole, made on this thread, and `error` is a
    // place for CoreMIDI's error, which lives through the call.
    let done: bool = unsafe { msg_send![endpoint, setEnabled: on, error: &mut error] };
    outcome(done, error)
}

/// Returns what a call that returned `done`, with `error` set or not, did.
fn outcome(done: bool, error: *mut NSError) -> Result<(), Option<Retained<NSError>>> {
    if done {
        Ok(())
    } else {
        // SAFETY: a failed call sets `error` to an error that lives at least
        // to the pool's end, or leaves it null.
        Err(unsafe { Retained::retain(error) })
    }
}

/// Returns whether `error` is CoreMIDI's refusal for now.
fn is_for_now(error: &Option<Retained<NSError>>) -> bool {
    error
        .as_ref()
        .is_some_and(|error| is_not_permitted(&error.domain().to_string(), error.code()))
}

/// The wait before the first new try of a call that CoreMIDI refused for
/// now.
const FIRST_WAIT: Duration = Duration::from_millis(10);

/// The longest wait between two tries.
const LONGEST_WAIT: Duration = Duration::from_millis(200);

/// The most that the waits between tries of one endpoint's calls add up to.
const MOST_WAITING: Duration = Duration::from_secs(2);

/// Returns the waits before each new try of a call that CoreMIDI refused
/// for now: 10 ms, then twice the wait before, up to 200 ms, while they add
/// up to 2 s at most.
pub(super) fn retry_waits() -> impl Iterator<Item = Duration> {
    let mut waited = Duration::ZERO;
    std::iter::successors(Some(FIRST_WAIT), |wait| Some((*wait * 2).min(LONGEST_WAIT))).take_while(
        move |wait| {
            waited += *wait;
            waited <= MOST_WAITING
        },
    )
}

/// Calls `call`, and calls it again after each of [`retry_waits`], which
/// `sleep` waits, while it fails with an error that `is_for_now` accepts and
/// `waited`, what the endpoint's calls waited so far, stays within 2 s.
/// Returns its last result, and how many times it was called again.
pub(super) fn retried<T, E>(
    mut call: impl FnMut() -> Result<T, E>,
    is_for_now: impl Fn(&E) -> bool,
    mut sleep: impl FnMut(Duration),
    waited: &mut Duration,
) -> (Result<T, E>, usize) {
    let mut result = call();
    let mut again = 0;
    for wait in retry_waits() {
        match &result {
            Err(error) if is_for_now(error) => {}
            _ => break,
        }
        if *waited + wait > MOST_WAITING {
            break;
        }
        *waited += wait;
        sleep(wait);
        result = call();
        again += 1;
    }
    (result, again)
}

/// Returns whether an error in `domain` with `code` is CoreMIDI's
/// `kMIDINotPermitted`, which it returns for a while, such as just after
/// another endpoint dropped, and then takes the same call.
pub(super) fn is_not_permitted(domain: &str, code: isize) -> bool {
    domain == "NSOSStatusErrorDomain" && code == kMIDINotPermitted as isize
}

/// Returns the words that say how many times a call was tried, after
/// `again` new tries: none for one try.
fn tries(again: usize) -> String {
    if again == 0 {
        String::new()
    } else {
        format!(" in {} tries", again + 1)
    }
}

/// Returns the refusal of CoreMIDI's step `what`, with `error`'s
/// description, code and domain when CoreMIDI gave one, or that it gave no
/// reason.
fn refused(what: &str, error: Option<&NSError>) -> EndpointError {
    EndpointError::Refused(format!("CoreMIDI {what}{}", why(error)))
}

/// Returns what follows a failed step's sentence: `error`'s description,
/// code and domain in brackets when CoreMIDI gave one, or that it gave no
/// reason.
fn why(error: Option<&NSError>) -> String {
    error.map_or_else(
        || " and gave no reason".to_owned(),
        |error| {
            format!(
                " ({}, error {} in {})",
                error.localizedDescription(),
                error.code(),
                error.domain()
            )
        },
    )
}

/// What an endpoint holds of its function blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Held {
    /// The endpoint's blocks, in their order, or `None` if CoreMIDI gives no
    /// list.
    pub(super) blocks: Option<Vec<HeldBlock>>,
    /// Whether the endpoint's blocks are static.
    pub(super) fixed: bool,
}

/// One function block that an endpoint holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeldBlock {
    /// The block's name, or `None` if CoreMIDI gives none.
    pub(super) name: Option<String>,
    /// CoreMIDI's id for the block.
    pub(super) id: u8,
    /// Whether the block names the endpoint as the one it is registered to.
    pub(super) own: bool,
    pub(super) first_group: u8,
    pub(super) groups: u8,
}

impl Held {
    /// Reads what `endpoint` holds of its function blocks.
    ///
    /// objc2's bindings say that the list and a block's name are never nil,
    /// and panic if one is, but after a refused registration CoreMIDI gives
    /// a nil list. So both are read through `msg_send!` as optional. The
    /// reads run inside a pool, because a block's `UMPEndpoint` may return
    /// the endpoint autoreleased.
    fn of(endpoint: &MIDIUMPMutableEndpoint) -> Held {
        // SAFETY: each getter takes nothing and reads a property of the
        // endpoint, or of a block that its list holds, which are whole and
        // on the thread that made them.
        autoreleasepool(|_| unsafe {
            let blocks: Option<Retained<NSArray<MIDIUMPMutableFunctionBlock>>> =
                msg_send![endpoint, mutableFunctionBlocks];
            let blocks = blocks.map(|blocks| {
                blocks
                    .to_vec()
                    .iter()
                    .map(|block| {
                        let name: Option<Retained<NSString>> = msg_send![&**block, name];
                        HeldBlock {
                            name: name.map(|name| name.to_string()),
                            id: block.functionBlockID(),
                            own: block
                                .UMPEndpoint()
                                .is_some_and(|its| ptr::eq(&*its, endpoint)),
                            first_group: block.firstGroup(),
                            groups: block.totalGroupsSpanned(),
                        }
                    })
                    .collect()
            });
            Held {
                blocks,
                fixed: endpoint.hasStaticFunctionBlocks(),
            }
        })
    }

    /// Returns whether this is exactly `registered`: the same number of
    /// blocks, in the same order, each registered to the endpoint, with its
    /// name and groups, no two with one id, and static.
    pub(super) fn is(&self, registered: &[FunctionBlock]) -> bool {
        let Some(blocks) = &self.blocks else {
            return false;
        };
        let each = blocks.iter().zip(registered).all(|(held, block)| {
            held.own
                && held.name.as_deref() == Some(block.name.as_str())
                && held.first_group == block.first_group
                && held.groups == block.groups
        });
        let ids_differ = blocks
            .iter()
            .enumerate()
            .all(|(at, held)| blocks[..at].iter().all(|before| before.id != held.id));
        self.fixed && blocks.len() == registered.len() && each && ids_differ
    }
}

/// Returns CoreMIDI's function block for `block`, on, with no SysEx8 stream,
/// or `None` if CoreMIDI refuses it.
fn function_block(
    block: &crate::endpoint::FunctionBlock,
) -> Option<Retained<MIDIUMPMutableFunctionBlock>> {
    let direction = match block.direction {
        BlockDirection::Input => MIDIUMPFunctionBlockDirection::Input,
        BlockDirection::Output => MIDIUMPFunctionBlockDirection::Output,
        BlockDirection::Bidirectional => MIDIUMPFunctionBlockDirection::Bidirectional,
    };
    let hint = match block.ui_hint {
        BlockDirection::Input => MIDIUMPFunctionBlockUIHint::Receiver,
        BlockDirection::Output => MIDIUMPFunctionBlockUIHint::Sender,
        BlockDirection::Bidirectional => MIDIUMPFunctionBlockUIHint::SenderReceiver,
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
