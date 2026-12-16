//! The plugin's MIDI out, to the host's output callbacks.
//!
//! A plugin that sends MIDI, or replies to MIDI-CI, offers a host two
//! callbacks:
//!
//! - `kAudioUnitProperty_MIDIOutputEventListCallback`, a block that takes a
//!   MIDI event list in the host's protocol ([`MidiProtocol`]).
//! - `kAudioUnitProperty_MIDIOutputCallback`, a function that takes a MIDI
//!   packet list of MIDI 1.0 bytes.
//!
//! When both are set, only the event list's block is called, as JUCE's
//! wrapper calls it. `AUAudioUnit.h` says that the framework gives a
//! component both blocks and translates what either one sends to the host's
//! protocol, and on macOS 26.3 AudioToolbox sets both of the component's
//! callbacks whichever one a host sets.
//!
//! The messages go out as the UMP and MIDI 2.0 Protocol specification allows
//! in each protocol:
//!
//! - An event list in MIDI 1.0 holds MIDI 2.0's channel voice messages
//!   downgraded by the specification's Default Translation, and every other
//!   defined type of message as the plugin sent it.
//! - An event list in MIDI 2.0 holds MIDI 1.0's channel voice messages
//!   upgraded as the engine upgrades a host's, with what each group's
//!   messages selected kept from block to block, and every other defined type
//!   as the plugin sent it.
//! - A packet list holds MIDI 1.0 bytes, downgraded the same way. Each SysEx
//!   goes whole in one packet at the frame of its last part, joined for each
//!   group, because a byte stream has no groups to keep two SysEx messages
//!   apart.
//!
//! A message that its list can't carry, a SysEx that its join drops and the
//! packets of a list whose callback returns an error are counted as lost.
//!
//! A callback is called in the render, after the block plays, with the
//! render's time stamp, and a packet's time stamp is its frame in the render.
//! The lists are made at `Initialize`, 64 KiB each, and a render that fills
//! one passes it to the callback and goes on in an empty one. So a render
//! allocates nothing and drops nothing for lack of room. Each message goes
//! in a packet of its own. The packets are in time order, as CoreMIDI
//! requires, and the messages at one frame stay in the order that the
//! plugin sent them.
//!
//! A host may set a callback at any time. Its set waits for a render that
//! is under way to finish, so no render calls a callback that the host
//! replaced or cleared once the set has returned.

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

mod lists;

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{Ordering, fence};

use block2::{Block, RcBlock};
use hapto_ump::{Bytes, Downgrade, Event, EventList as Staged, MessageType, SysExJoin, Upgrade};
use objc2_core_audio_types::AudioTimeStamp;
use objc2_core_foundation::{CFArray, CFString};

use super::data::{AnyBitPattern, InData, OutData, handed};
use super::instance::Instance;
use super::protocol::MidiProtocol;
use super::render::this_thread;
use crate::Plugin;
use crate::engine::{SYSEX_BYTES, takes_part_in_midi_ci};
use lists::{EventList, PacketList};

/// Returns whether `P`'s component sends MIDI: its plugin's own, or
/// MIDI-CI's replies.
pub(super) const fn sends_midi<P: Plugin>() -> bool {
    P::INFO.midi_output || takes_part_in_midi_ci::<P>()
}

/// The name of the component's one MIDI output, which a host may show.
const OUTPUT_NAME: &str = "MIDI Out";

/// The number of that output, which each callback passes.
const OUTPUT: u8 = 0;

/// The most MIDI 1.0 packets that one packet of the plugin's MIDI out
/// downgrades to: a registered or assignable controller's four controllers.
const MOST_DOWNGRADED: usize = 4;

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
/// number and the list, and returns a status.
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
        self.wait_for_render();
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
        self.wait_for_render();
        Ok(())
    }

    /// Waits for a render that is under way to finish, because it may have
    /// read the callbacks before they changed, and a host may free a
    /// callback's data once its set returns. A render's own callback, on the
    /// render's thread, doesn't wait for it.
    ///
    /// A render counts itself as started before it reads the callbacks. With
    /// a fence on each side, a render that read the old callbacks is among
    /// those that this count includes, and one that it doesn't include reads
    /// the new ones.
    fn wait_for_render(&self) {
        let shared = &self.shared;
        fence(Ordering::SeqCst);
        let started = shared.renders_started.load(Ordering::Relaxed);
        if shared.render_thread.load(Ordering::Acquire) == this_thread() {
            return;
        }
        while shared.renders_finished.load(Ordering::Acquire) < started {
            std::thread::yield_now();
        }
    }
}

/// Writes the names of the component's MIDI outputs, of which it has one, as
/// a list that the host releases.
pub(super) fn write_outputs(out: &mut OutData) {
    let name = CFString::from_static_str(OUTPUT_NAME);
    out.write(handed(CFArray::from_objects(&[&*name])));
}

/// Returns the size of the MIDI out buffer that the component hints to the
/// framework (`kAudioUnitProperty_MIDIOutputBufferSizeHint`), for blocks
/// of up to `room` packets. Apple's header counts it in MIDI 1.0 messages of
/// three bytes or MIDI 2.0 messages of two words, and a packet of the
/// plugin's MIDI out takes at most four of either.
pub(super) fn buffer_size_hint(room: usize) -> u32 {
    u32::try_from(room.saturating_mul(MOST_DOWNGRADED)).unwrap_or(u32::MAX)
}

/// Returns whether a message of type `kind` goes into an event list of
/// either protocol as it is. The UMP and MIDI 2.0 Protocol specification
/// allows these types in both, and leaves the others reserved.
fn in_either_protocol(kind: MessageType) -> bool {
    matches!(
        kind,
        MessageType::UTILITY
            | MessageType::SYSTEM
            | MessageType::SYSEX7
            | MessageType::SYSEX8
            | MessageType::FLEX_DATA
            | MessageType::STREAM
    )
}

/// What a render needs to send the plugin's MIDI out, made at `Initialize`
/// so that a render allocates nothing.
pub(super) struct Lists {
    /// The order to send a block's packets in, as each one's frame and
    /// index, with room for every packet that a block holds.
    order: Vec<(u32, u32)>,
    /// A block's packets in time order, with MIDI 1.0's upgraded, on their
    /// way into a MIDI 2.0 event list.
    staged: Staged,
    /// The upgrade of MIDI 1.0's channel voice messages for a MIDI 2.0 event
    /// list, which keeps what each group's messages selected.
    upgrade: Upgrade,
    events: EventList,
    packets: PacketList,
    /// The SysEx that the packet list waits for whole on each group, which
    /// may span renders.
    joins: Box<[SysExJoin]>,
}

impl Lists {
    /// Lists for blocks of up to `room` packets on `groups` groups.
    pub(super) fn new(room: usize, groups: u8) -> Lists {
        Lists {
            order: Vec::with_capacity(room),
            staged: Staged::with_capacity(room),
            upgrade: Upgrade::new(),
            events: EventList::new(),
            packets: PacketList::new(),
            joins: (0..groups)
                .map(|_| SysExJoin::with_room(SYSEX_BYTES))
                .collect(),
        }
    }

    /// Forgets what the upgrade and the joins keep from block to block, as
    /// at a reset.
    pub(super) fn reset(&mut self) {
        self.upgrade.reset();
        self.joins.iter_mut().for_each(SysExJoin::reset);
    }

    /// Sends `sent`, a block's MIDI out, to the callback that the host set,
    /// with the render's time stamp `time`: an event list in `protocol`, or a
    /// packet list where the host set no event list's block. Returns how
    /// many messages were lost.
    pub(super) fn send(
        &mut self,
        sent: &[Event],
        callbacks: &Callbacks,
        protocol: MidiProtocol,
        time: NonNull<AudioTimeStamp>,
    ) -> u64 {
        if sent.is_empty() || !callbacks.is_set() {
            return 0;
        }
        self.sort(sent);
        if let Some(block) = &callbacks.event_list {
            // SAFETY: the render's own time stamp, valid for the render.
            let sample = unsafe { time.as_ref() }.mSampleTime;
            // The conversion saturates, and a sample time is a whole number.
            let call = |list: *const c_void| block.0.call((sample as i64, OUTPUT, list));
            match protocol {
                MidiProtocol::Midi1 => self.send_midi_1(sent, call),
                MidiProtocol::Midi2 => self.send_midi_2(sent, call),
            }
        } else if let Some((proc_, data)) = callbacks.packets {
            self.send_packets(sent, |list| {
                // SAFETY: the host's own callback and data, called on its
                // render thread during the render, with the render's time
                // stamp and a whole list.
                unsafe { proc_(data, time.as_ptr(), u32::from(OUTPUT), list) }
            })
        } else {
            0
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

    /// Sends `sent` in MIDI 1.0 event lists, calling `call` with each one.
    /// Returns how many messages were lost.
    fn send_midi_1(&mut self, sent: &[Event], call: impl Fn(*const c_void) -> i32) -> u64 {
        let Lists { order, events, .. } = self;
        let mut lost = 0_u64;
        let mut flush = |events: &mut EventList| {
            if !events.is_empty() && call(events.as_ptr()) != 0 {
                lost = lost.saturating_add(u64::from(events.count()));
            }
            events.start(MidiProtocol::Midi1);
        };
        events.start(MidiProtocol::Midi1);
        let mut put = |packet: Event| put_event(events, packet, &mut flush);
        let mut cannot = 0_u64;
        for event in in_order(order, sent) {
            let kind = event.message_type();
            if kind == MessageType::MIDI2 {
                cannot = cannot.saturating_add(u64::from(Downgrade::translate(event, &mut put)));
            } else if kind == MessageType::MIDI1 || in_either_protocol(kind) {
                put(*event);
            } else {
                cannot = cannot.saturating_add(1);
            }
        }
        flush(events);
        lost.saturating_add(cannot)
    }

    /// Sends `sent` in MIDI 2.0 event lists, calling `call` with each one.
    /// Returns how many messages were lost.
    fn send_midi_2(&mut self, sent: &[Event], call: impl Fn(*const c_void) -> i32) -> u64 {
        let Lists {
            order,
            staged,
            upgrade,
            events,
            ..
        } = self;
        // Staged first, because the upgrade of a data entry low byte may
        // rewrite the packet before it.
        staged.clear();
        let mut cannot = 0_u64;
        for event in in_order(order, sent) {
            let kind = event.message_type();
            if kind == MessageType::MIDI1 {
                upgrade.event(event, staged);
            } else if kind == MessageType::MIDI2 || in_either_protocol(kind) {
                staged.push(*event);
            } else {
                cannot = cannot.saturating_add(1);
            }
        }
        let mut lost = 0_u64;
        let mut flush = |events: &mut EventList| {
            if !events.is_empty() && call(events.as_ptr()) != 0 {
                lost = lost.saturating_add(u64::from(events.count()));
            }
            events.start(MidiProtocol::Midi2);
        };
        events.start(MidiProtocol::Midi2);
        for &packet in staged.as_slice() {
            put_event(events, packet, &mut flush);
        }
        flush(events);
        lost.saturating_add(cannot)
            .saturating_add(u64::from(staged.dropped()))
    }

    /// Sends `sent` as MIDI 1.0 bytes, calling `call` with each packet list.
    /// Returns how many messages were lost.
    fn send_packets(&mut self, sent: &[Event], call: impl Fn(*const c_void) -> i32) -> u64 {
        let Lists {
            order,
            packets,
            joins,
            ..
        } = self;
        let mut lost = 0_u64;
        let mut flush = |packets: &mut PacketList| {
            if !packets.is_empty() && call(packets.as_ptr()) != 0 {
                lost = lost.saturating_add(u64::from(packets.count()));
            }
            packets.start();
        };
        packets.start();
        let mut put = |frame: u32, bytes: &[u8]| {
            if !packets.push(frame, bytes) {
                flush(packets);
                // A message always fits an empty list.
                let _pushed = packets.push(frame, bytes);
            }
        };
        let mut cannot = 0_u64;
        for event in in_order(order, sent) {
            // Every packet on a group goes to the group's join, so a message
            // on a SysEx's group ends that SysEx, as in a block's MIDI in.
            let join = if event.message_type().has_group() {
                joins.get_mut(usize::from(event.group()))
            } else {
                None
            };
            let joined = join.map(|join| {
                let joined = join.push(event);
                (joined.whole.map(|whole| whole.framed()), joined.dropped)
            });
            if event.sysex7().is_some() {
                let (whole, dropped) = joined.unwrap_or((None, 1));
                cannot = cannot.saturating_add(u64::from(dropped));
                if let Some(whole) = whole {
                    put(event.offset, whole);
                }
                continue;
            }
            let dropped = joined.map_or(0, |(_, dropped)| dropped);
            let mut no_bytes = 0_u32;
            let downgraded = Downgrade::translate(event, |packet| match Bytes::of(packet.words) {
                Some(bytes) => put(packet.offset, &bytes),
                None => no_bytes = no_bytes.saturating_add(1),
            });
            let lost_here = dropped.saturating_add(downgraded).saturating_add(no_bytes);
            cannot = cannot.saturating_add(u64::from(lost_here));
        }
        flush(packets);
        lost.saturating_add(cannot)
    }
}

/// Returns the packets of `sent` in the order that `order` holds.
fn in_order<'a>(order: &'a [(u32, u32)], sent: &'a [Event]) -> impl Iterator<Item = &'a Event> {
    order
        .iter()
        .filter_map(|&(_, index)| sent.get(index as usize))
}

/// Puts `packet` in `events`, and when the list is full, passes it to
/// `flush`, which empties it, and puts the packet in the empty list.
fn put_event(events: &mut EventList, packet: Event, flush: &mut impl FnMut(&mut EventList)) {
    let words = packet.message_type().words();
    let words = packet.words.get(..words).unwrap_or(&packet.words);
    if !events.push(packet.offset, words) {
        flush(events);
        // A message always fits an empty list.
        let _pushed = events.push(packet.offset, words);
    }
}

#[cfg(test)]
mod tests;
