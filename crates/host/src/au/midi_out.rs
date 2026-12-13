//! The MIDI protocols, and the plugin's MIDI out to the host's output
//! callbacks.
//!
//! The component reports MIDI 2.0 to a host that sets MIDI 2.0 as its own
//! protocol, and MIDI 1.0 to every other host. AudioToolbox converts the MIDI
//! that a host sends to the protocol that the component reports, so a MIDI
//! 2.0 host's MIDI arrives as it was sent, and the engine upgrades a MIDI 1.0
//! host's itself.
//!
//! A plugin that sends MIDI, or replies to MIDI-CI, offers a host two
//! callbacks:
//!
//! - `kAudioUnitProperty_MIDIOutputEventListCallback`, a block that takes a
//!   MIDI event list in the host's protocol. MIDI 2.0 goes out as the plugin
//!   sent it, and MIDI 1.0 downgraded by the specification's Default
//!   Translation.
//! - `kAudioUnitProperty_MIDIOutputCallback`, a function that takes a MIDI
//!   packet list of MIDI 1.0 bytes, downgraded the same way.
//!
//! When both are set, only the event list's block is called, as JUCE's
//! wrapper calls it. On macOS 26.3 that is always the case, because
//! AudioToolbox sets both of the component's callbacks to its own whichever
//! one a host sets, and passes on what the component sends in the form that
//! the host's callback takes.
//!
//! A callback is called in the render, after the block plays, with the
//! render's time stamp, and a packet's time stamp is its frame in the render.
//! The lists are made at `Initialize`, 64 KiB each, and a render that fills
//! one passes it to the callback and goes on in an empty one. So a render
//! allocates nothing and drops nothing for lack of room.
//!
//! Each message goes in a packet of its own. The packets are in time order,
//! as CoreMIDI requires, and the messages at one frame stay in the order that
//! the plugin sent them. A packet list holds each SysEx whole, in one packet
//! at the frame of its last part, because a MIDI 1.0 byte stream has no
//! groups to keep two SysEx messages apart.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::Ordering;

use block2::{Block, RcBlock};
use hapto_ump::{Bytes, Downgrade, Event, SysExJoin};
use objc2_audio_toolbox::{kAudioUnitErr_Initialized, kAudioUnitErr_InvalidPropertyValue};
use objc2_core_audio_types::AudioTimeStamp;
use objc2_core_foundation::{CFArray, CFString};

use super::data::{AnyBitPattern, InData, OutData, handed};
use super::instance::Instance;
use crate::Plugin;
use crate::engine::{SYSEX_BYTES, takes_part_in_midi_ci};

/// A MIDI protocol, as CoreMIDI's `MIDIProtocolID` numbers it: the one that
/// a host sets for its own MIDI, and the one that the component reports.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/synth.rs")]
/// use hapto_host::au::{MidiProtocol, TestHost};
///
/// let host = TestHost::<Synth>::new();
/// // A host that sets no protocol of its own gets MIDI 1.0, which Hapto
/// // upgrades.
/// assert_eq!(host.midi_protocol()?, MidiProtocol::Midi1);
/// host.set_host_protocol(MidiProtocol::Midi2)?;
/// assert_eq!(host.midi_protocol()?, MidiProtocol::Midi2);
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, feature = "test-host")),
    expect(unreachable_pub, reason = "only the test host's API names it")
)]
pub enum MidiProtocol {
    /// MIDI 1.0, `kMIDIProtocol_1_0`.
    Midi1,
    /// MIDI 2.0, `kMIDIProtocol_2_0`.
    Midi2,
}

impl MidiProtocol {
    /// Returns CoreMIDI's number for the protocol.
    pub(crate) const fn id(self) -> i32 {
        match self {
            MidiProtocol::Midi1 => 1,
            MidiProtocol::Midi2 => 2,
        }
    }

    /// Returns the protocol that CoreMIDI numbers `id`, if there is one.
    pub(crate) const fn of(id: i32) -> Option<MidiProtocol> {
        match id {
            1 => Some(MidiProtocol::Midi1),
            2 => Some(MidiProtocol::Midi2),
            _ => None,
        }
    }
}

/// Returns whether `P`'s component sends MIDI: its plugin's own, or
/// MIDI-CI's replies.
pub(super) const fn sends_midi<P: Plugin>() -> bool {
    P::INFO.midi_output || takes_part_in_midi_ci::<P>()
}

/// The name of the component's one MIDI output, which a host may show.
const OUTPUT_NAME: &str = "MIDI Out";

/// The number of that output, which each callback passes.
const OUTPUT: u8 = 0;

/// The function of `kAudioUnitProperty_MIDIOutputCallback`,
/// `AUMIDIOutputCallback`, with its pointers as a host may pass them.
pub(super) type PacketProc =
    unsafe extern "C-unwind" fn(*mut c_void, *const AudioTimeStamp, u32, *const c_void) -> i32;

/// `AUMIDIOutputCallbackStruct`, with the callback's pointers as a host may
/// pass them.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct PacketCallback {
    pub(super) proc_: Option<PacketProc>,
    pub(super) data: *mut c_void,
}

// SAFETY: a nullable function pointer and a raw pointer, which have no
// invalid bit pattern.
unsafe impl AnyBitPattern for PacketCallback {}

/// The block of `kAudioUnitProperty_MIDIOutputEventListCallback`,
/// `AUMIDIEventListBlock`, which takes the render's sample time, the output's
/// number and the list, and returns a status that the component ignores.
pub(super) type EventListFn = dyn Fn(i64, u8, *const c_void) -> i32;

/// A host's event list block, which the component copied and holds until the
/// instance closes.
#[derive(Clone)]
struct EventListBlock(RcBlock<EventListFn>);

// SAFETY: Apple's header declares the block for the render thread, so it may
// be called on any thread, and the component releases its copy only when the
// instance closes, after its last render.
unsafe impl Send for EventListBlock {}
// SAFETY: as for `Send`, the block is only called through.
unsafe impl Sync for EventListBlock {}

/// The host's MIDI output callbacks, as it last set them.
#[derive(Clone, Default)]
pub(super) struct Callbacks {
    event_list: Option<EventListBlock>,
    packets: Option<(PacketProc, *mut c_void)>,
}

// SAFETY: the host's callbacks and the data of one, which the host lets the
// component call on its render thread.
unsafe impl Send for Callbacks {}
// SAFETY: as for `Send`, the callbacks are only called through.
unsafe impl Sync for Callbacks {}

impl Callbacks {
    /// Returns whether the host set either callback, so the plugin's MIDI out
    /// and MIDI-CI's replies reach it.
    pub(super) fn is_set(&self) -> bool {
        self.event_list.is_some() || self.packets.is_some()
    }
}

impl<P: Plugin> Instance<P> {
    /// The protocol that the host set for its own MIDI, if it set one.
    fn host_protocol(&self) -> Option<MidiProtocol> {
        MidiProtocol::of(self.shared.host_protocol.load(Ordering::Acquire))
    }

    /// The protocol that the component reports: MIDI 2.0 to a host that set
    /// MIDI 2.0 for its own MIDI, and MIDI 1.0, which the engine upgrades, to
    /// every other host.
    pub(super) fn midi_protocol(&self) -> MidiProtocol {
        match self.host_protocol() {
            Some(MidiProtocol::Midi2) => MidiProtocol::Midi2,
            _ => MidiProtocol::Midi1,
        }
    }

    /// The protocol of the event lists that the component sends: the host's,
    /// or MIDI 1.0 for a host that set none.
    pub(super) fn out_protocol(&self) -> MidiProtocol {
        self.host_protocol().unwrap_or(MidiProtocol::Midi1)
    }

    /// Sets the protocol that the host set for its own MIDI, which `data`
    /// holds. The protocol it has may always be set again, and another one
    /// only while uninitialized, as Apple's header says. Returns whether it
    /// changed.
    pub(super) fn set_host_protocol(&self, data: InData) -> Result<bool, i32> {
        let protocol =
            MidiProtocol::of(data.read::<i32>()?).ok_or(kAudioUnitErr_InvalidPropertyValue)?;
        if self.host_protocol() == Some(protocol) {
            return Ok(false);
        }
        if self.is_initialized() {
            return Err(kAudioUnitErr_Initialized);
        }
        self.shared
            .host_protocol
            .store(protocol.id(), Ordering::Release);
        Ok(true)
    }

    /// Sets the host's event list block, which `data` points at, or clears
    /// it for null. The component holds a copy of the block, as Apple's
    /// header says that it takes ownership of it.
    pub(super) fn set_event_list_callback(&self, data: InData) -> Result<(), i32> {
        let block = data.read::<*const Block<EventListFn>>()?;
        // SAFETY: the header's contract: the host passes an
        // `AUMIDIEventListBlock`, which has this prototype, or nil.
        let block = unsafe { RcBlock::copy(block.cast_mut()) }.map(EventListBlock);
        self.shared.midi_callbacks.update(|callbacks| {
            Some(Callbacks {
                event_list: block,
                ..callbacks.clone()
            })
        });
        Ok(())
    }

    /// Sets the host's packet list callback, or clears it for a null
    /// function.
    pub(super) fn set_packet_callback(&self, data: InData) -> Result<(), i32> {
        let callback = data.read::<PacketCallback>()?;
        self.shared.midi_callbacks.update(|callbacks| {
            Some(Callbacks {
                packets: callback.proc_.map(|proc_| (proc_, callback.data)),
                ..callbacks.clone()
            })
        });
        Ok(())
    }
}

/// Writes the names of the component's MIDI outputs, of which it has one, as
/// a list that the host releases.
pub(super) fn write_outputs(out: &mut OutData) {
    let name = CFString::from_static_str(OUTPUT_NAME);
    out.write(handed(CFArray::from_objects(&[&*name])));
}

/// The most bytes in a list, the most that CoreMIDI takes in one.
const LIST_BYTES: usize = 64 * 1024;

/// What a render needs to send the plugin's MIDI out, made at `Initialize`
/// so that a render allocates nothing.
pub(super) struct Lists {
    /// The order to send a block's packets in, as each one's frame and
    /// index, with room for every packet that a block holds.
    order: Vec<(u32, u32)>,
    events: EventList,
    packets: PacketList,
    /// The SysEx that the packet list waits for whole, which may span
    /// renders.
    join: SysExJoin,
}

impl Lists {
    /// Lists for blocks of up to `room` packets.
    pub(super) fn new(room: usize) -> Lists {
        Lists {
            order: Vec::with_capacity(room),
            events: EventList::new(),
            packets: PacketList::new(),
            join: SysExJoin::with_room(SYSEX_BYTES),
        }
    }

    /// Sends `sent`, a block's MIDI out, to the callback that the host set,
    /// with the render's time stamp `time`: an event list in `protocol`, or a
    /// packet list where the host set no event list's block.
    pub(super) fn send(
        &mut self,
        sent: &[Event],
        callbacks: &Callbacks,
        protocol: MidiProtocol,
        time: NonNull<AudioTimeStamp>,
    ) {
        if sent.is_empty() || !callbacks.is_set() {
            return;
        }
        self.sort(sent);
        if let Some(block) = &callbacks.event_list {
            // SAFETY: the render's own time stamp, valid for the render.
            let sample = unsafe { time.as_ref() }.mSampleTime;
            // The conversion saturates, and a sample time is a whole number.
            self.send_events(sent, &block.0, protocol, sample as i64);
        } else if let Some((proc_, data)) = callbacks.packets {
            self.send_packets(sent, |list| {
                // SAFETY: the host's own callback and data, called on its
                // render thread during the render, with the render's time
                // stamp and a whole list.
                let _status = unsafe { proc_(data, time.as_ptr(), u32::from(OUTPUT), list) };
            });
        }
    }

    /// Puts the indexes of `sent` in time order, those at one frame in the
    /// order that they were sent.
    fn sort(&mut self, sent: &[Event]) {
        self.order.clear();
        let room = self.order.capacity();
        let indexes = sent.iter().take(room).enumerate();
        self.order.extend(
            indexes.map(|(index, event)| (event.offset, u32::try_from(index).unwrap_or(u32::MAX))),
        );
        // No two keys are equal, so this sort, which needs no memory, keeps
        // the order that the packets were sent in at each frame.
        self.order.sort_unstable();
    }

    /// Sends `sent` to the event list's `block` in `protocol`, at the
    /// render's sample time `sample`.
    fn send_events(
        &mut self,
        sent: &[Event],
        block: &Block<EventListFn>,
        protocol: MidiProtocol,
        sample: i64,
    ) {
        let Lists { order, events, .. } = self;
        let call = |list: &EventList| {
            let _status = block.call((sample, OUTPUT, list.as_ptr()));
        };
        events.start(protocol);
        let mut put = |packet: Event| {
            let words = packet.message_type().words();
            let words = packet.words.get(..words).unwrap_or(&packet.words);
            if !events.push(packet.offset, words) {
                call(events);
                events.start(protocol);
                // A message always fits an empty list.
                let _pushed = events.push(packet.offset, words);
            }
        };
        for event in order
            .iter()
            .filter_map(|&(_, index)| sent.get(index as usize))
        {
            match protocol {
                MidiProtocol::Midi2 => put(*event),
                MidiProtocol::Midi1 => {
                    let _lost = Downgrade::translate(event, &mut put);
                }
            }
        }
        if !events.is_empty() {
            call(events);
        }
    }

    /// Sends `sent` as MIDI 1.0 bytes, calling `call` with each packet list.
    fn send_packets(&mut self, sent: &[Event], call: impl Fn(*const c_void)) {
        let Lists {
            order,
            packets,
            join,
            ..
        } = self;
        packets.start();
        let mut put = |frame: u32, bytes: &[u8]| {
            if !packets.push(frame, bytes) {
                call(packets.as_ptr());
                packets.start();
                // A message always fits an empty list.
                let _pushed = packets.push(frame, bytes);
            }
        };
        for event in order
            .iter()
            .filter_map(|&(_, index)| sent.get(index as usize))
        {
            // Every packet goes to the join, so a message on a SysEx's group
            // ends that SysEx, as it does in a block's MIDI in.
            let joined = join.push(event);
            if event.sysex7().is_some() {
                if let Some(whole) = joined.whole {
                    put(event.offset, whole.framed());
                }
                continue;
            }
            let _lost = Downgrade::translate(event, |packet| {
                if let Some(bytes) = Bytes::of(packet.words) {
                    put(packet.offset, &bytes);
                }
            });
        }
        if !packets.is_empty() {
            call(packets.as_ptr());
        }
    }
}

/// A MIDI event list in memory of its own: its protocol and its packet
/// count, then each packet's time stamp, word count and words, packed to
/// four bytes.
struct EventList {
    words: Box<[u32]>,
    /// The words that the list uses, from its protocol on.
    used: usize,
}

/// The words of an event list before its first packet: its protocol and its
/// packet count.
const EVENT_LIST_HEAD: usize = 2;

/// The words of an event packet before its UMP: its time stamp and its word
/// count.
const EVENT_PACKET_HEAD: usize = 3;

impl EventList {
    fn new() -> EventList {
        EventList {
            words: vec![0; LIST_BYTES / 4].into_boxed_slice(),
            used: EVENT_LIST_HEAD,
        }
    }

    /// Empties the list, for messages in `protocol`.
    fn start(&mut self, protocol: MidiProtocol) {
        let head = [protocol.id().cast_unsigned(), 0];
        for (word, value) in self.words.iter_mut().zip(head) {
            *word = value;
        }
        self.used = EVENT_LIST_HEAD;
    }

    /// Returns how many packets the list holds.
    fn count(&self) -> u32 {
        self.words.get(1).copied().unwrap_or(0)
    }

    fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// Adds `message` in a packet of its own at frame `frame`, or returns
    /// false when the list has no room for it.
    fn push(&mut self, frame: u32, message: &[u32]) -> bool {
        let length = message.len();
        let end = self
            .used
            .saturating_add(EVENT_PACKET_HEAD)
            .saturating_add(length);
        let Some(packet) = self.words.get_mut(self.used..end) else {
            return false;
        };
        let [low, high] = stamp_words(u64::from(frame));
        let head = [low, high, u32::try_from(length).unwrap_or(0)];
        for (word, value) in packet.iter_mut().zip(head.iter().chain(message)) {
            *word = *value;
        }
        self.used = end;
        let count = self.count().saturating_add(1);
        if let Some(word) = self.words.get_mut(1) {
            *word = count;
        }
        true
    }

    fn as_ptr(&self) -> *const c_void {
        self.words.as_ptr().cast()
    }
}

/// Returns `stamp` as the two words that it takes in memory.
fn stamp_words(stamp: u64) -> [u32; 2] {
    let [a, b, c, d, e, f, g, h] = stamp.to_ne_bytes();
    [
        u32::from_ne_bytes([a, b, c, d]),
        u32::from_ne_bytes([e, f, g, h]),
    ]
}

/// A MIDI packet list in memory of its own: its packet count, then each
/// packet's time stamp, length and MIDI 1.0 bytes.
///
/// On Arm a packet starts at a multiple of four bytes, as `MIDIPacketNext`
/// finds it there, and elsewhere right after the packet before it.
struct PacketList {
    /// The list's memory, as words so that it is aligned to four bytes.
    words: Box<[u32]>,
    /// The bytes that the list uses, from its packet count on.
    used: usize,
    count: u32,
}

/// The bytes of a packet list before its first packet: its packet count.
const PACKET_LIST_HEAD: usize = 4;

/// The bytes of a packet before its MIDI: its time stamp and its length.
const PACKET_HEAD: usize = 10;

/// Whether a packet starts at a multiple of four bytes.
const ALIGNED: bool = cfg!(any(target_arch = "aarch64", target_arch = "arm"));

impl PacketList {
    fn new() -> PacketList {
        PacketList {
            words: vec![0; LIST_BYTES / 4].into_boxed_slice(),
            used: PACKET_LIST_HEAD,
            count: 0,
        }
    }

    /// Empties the list.
    fn start(&mut self) {
        self.used = PACKET_LIST_HEAD;
        self.count = 0;
        self.write_count();
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the list's memory as bytes.
    fn bytes_mut(&mut self) -> &mut [u8] {
        let length = size_of_val(&*self.words);
        // SAFETY: the bytes are the words' own, which the borrow of `self`
        // keeps from anything else while the slice lives, and any byte is a
        // valid `u8`.
        unsafe { std::slice::from_raw_parts_mut(self.words.as_mut_ptr().cast::<u8>(), length) }
    }

    fn write_count(&mut self) {
        let count = self.count.to_ne_bytes();
        for (byte, value) in self.bytes_mut().iter_mut().zip(count) {
            *byte = value;
        }
    }

    /// Adds `bytes`, one message or one whole SysEx, in a packet of its own
    /// at frame `frame`, or returns false when the list has no room for it.
    fn push(&mut self, frame: u32, bytes: &[u8]) -> bool {
        let Ok(length) = u16::try_from(bytes.len()) else {
            return false;
        };
        let start = if ALIGNED {
            self.used.next_multiple_of(4)
        } else {
            self.used
        };
        let end = start
            .saturating_add(PACKET_HEAD)
            .saturating_add(bytes.len());
        let stamp = u64::from(frame).to_ne_bytes();
        let length = length.to_ne_bytes();
        let Some(packet) = self.bytes_mut().get_mut(start..end) else {
            return false;
        };
        let values = stamp.iter().chain(&length).chain(bytes);
        for (byte, value) in packet.iter_mut().zip(values) {
            *byte = *value;
        }
        self.used = end;
        self.count = self.count.saturating_add(1);
        self.write_count();
        true
    }

    fn as_ptr(&self) -> *const c_void {
        self.words.as_ptr().cast()
    }
}

#[cfg(test)]
mod tests;
