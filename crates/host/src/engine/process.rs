//! The block: what the audio thread works with, and one call of it.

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

mod boxed;

#[cfg(loom)]
use loom::sync::atomic::AtomicBool;
use std::num::NonZeroUsize;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
#[cfg(not(loom))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use hapto_learn::LearnAudio;
use hapto_midi::controller::number;
use hapto_midi::{Decoder, Key, MidiList, MidiOut};
#[cfg(any(feature = "vst3", feature = "cabi"))]
use hapto_params::ParamId;
use hapto_params::{AudioParams, audio_thread};
use hapto_ump::{ChannelMessage, Midi1Message, SysEx7, Upgrade};

use super::midi_ci::{self, CiQueues, To};
use super::tied::Tied;
use super::{Engine, HostLink, Points, Setup};
use crate::boundary::queue::Timed;
use crate::boundary::{AudioSlot, Channels, FlushDenormals};
use crate::faults::Fault;
use crate::layout::Width;
use crate::midi_sender::MidiInbox;
use crate::{Audio, Block, Event, EventList, KeySet, Plugin, ProcessSetup, Processor, Status};
use boxed::build;
pub(super) use boxed::hand_back;

/// The longest SysEx, in data bytes, that the engine's decoder joins, and that
/// the VST3 exporter, the C interface and the Audio Units exporter hand it
/// whole.
///
/// They read it here, not from `hapto-midi`, so a room that a plugin declares
/// later changes one place. The standalone exporter hands over packets, and
/// the decoder's join applies the limit to them.
pub(crate) const SYSEX_BYTES: usize = hapto_midi::SYSEX_BYTES;

/// Returns a SysEx's data bytes, which [`SYSEX_BYTES`] counts: its bytes
/// without the F0 that may start them and the F7 that may end them.
#[cfg(hapto_native_format)]
pub(crate) fn sysex_data(bytes: &[u8]) -> &[u8] {
    let data = bytes.strip_prefix(&[0xF0]).unwrap_or(bytes);
    data.strip_suffix(&[0xF7]).unwrap_or(data)
}

/// What an activation builds a processor from, as far as Hapto knows it.
#[cfg(feature = "vst3")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BuiltFrom {
    pub(super) setup: Setup,
    pub(super) latency: u32,
    /// How many loads the session had stored.
    pub(super) loads: u64,
}

/// What the audio thread works with while the plugin is active.
#[derive(Debug)]
pub(super) struct Active<R> {
    /// The plugin's processor, boxed so that moving the activation's state
    /// moves a pointer and not the processor.
    pub(super) processor: Box<R>,
    channels: Channels,
    /// The block's MIDI in as the exporter hands it over, before it is put
    /// in time order.
    arrivals: Arrivals,
    /// The block's MIDI in, at frames from the block's start.
    events: EventList,
    /// The whole SysEx that the exporter dropped from the block, which
    /// `events` does not count.
    sysex_dropped: u32,
    /// The MIDI of blocks of no frames since the last block that played,
    /// upgraded and at frame 0, which the next block with frames plays
    /// before its own. It counts their lost messages.
    ///
    /// It lives here, in the audio slot, so a block of no frames on a thread
    /// that is not the audio thread hands it over safely, and an activation
    /// or a deactivation drops it with the processor.
    waiting: EventList,
    /// The whole SysEx that the exporter dropped from those blocks.
    waiting_sysex: u32,
    /// The upgrade of the host's MIDI 1.0, as it arrives.
    ///
    /// It holds what the host's MIDI 1.0 selected, such as a parameter
    /// number, a bank or a high byte, from block to block. That is the
    /// sender's state and not the processor's, so each activation's processor
    /// takes it from the one before ([`install`]).
    upgrade: Upgrade,
    /// The block's MIDI in, decoded once for all the pieces.
    ///
    /// It lives with the processor, because notes and a SysEx under way span
    /// blocks.
    midi: MidiList,
    /// The block's MIDI out. Every piece pushes to it, and what a piece
    /// pushed moves to the block's frames once the piece returns.
    out_events: EventList,
    /// How many groups of MIDI the plugin takes and sends. A packet on a
    /// group past them is dropped, in and out.
    groups: u8,
    /// Learn's audio side, while the plugin's parts have learn on: it runs
    /// over each block's MIDI before the processor does. It comes and goes
    /// with the processor, so it is never dropped on the audio thread.
    pub(super) learn: Option<LearnAudio>,
    /// Set when a block panicked in this processor, which then plays
    /// silence. The flag lives with the processor, so the one an activation
    /// builds starts clean.
    faulted: bool,
    /// What the processor was built from.
    #[cfg(feature = "vst3")]
    pub(super) built_from: Option<BuiltFrom>,
    /// The port of each packet in and the destination of each reply out,
    /// kept for a shell that replies to MIDI-CI in-band, and empty lists for
    /// any other.
    ci_ports: midi_ci::Ports,
    /// The queues of MIDI-CI, for a plugin with an identity that takes MIDI.
    ci: Option<Arc<CiQueues>>,
    /// What the take of MIDI-CI keeps from one block to the next.
    ci_taking: midi_ci::Taking,
    /// The changes to the plugin's profiles that a block takes from their
    /// queue before it hands them to the processor, with room for all.
    ci_changes: Vec<Timed>,
    /// The offers as the processor was told of them, from the plugin's list
    /// as the processor was built, and the block's Set Profile On and Off
    /// at their frames.
    ci_told: midi_ci::Told,
    /// The lists that a MIDI Message Report needs, for a plugin that replies
    /// in-band and declares kinds to report.
    ci_reports: Option<midi_ci::ReportRoom>,
    /// The packets that the processor may send in a block, the room that its
    /// plugin declares, 0 for a plugin that declares no MIDI out. The block's
    /// MIDI out also has room for the responder's replies, and what the
    /// processor sends past its own room is dropped and counted, a SysEx
    /// from [`MidiOut::send`] whole.
    own_room: usize,
}

impl<R> Active<R> {
    /// Asks `plugin` for a processor for `setup` and `layout`, and allocates
    /// everything a block will touch. `events` gives the capacity of each
    /// direction's MIDI list from whether the plugin declares MIDI there.
    ///
    /// `ci` holds the plugin's MIDI-CI queues. When its shell may reply
    /// in-band, the block's MIDI out has room of its own for the replies,
    /// beside the room that the processor is told of, even in a plugin that
    /// declares no MIDI out.
    pub(super) fn new<P: Plugin<Processor = R>>(
        plugin: &mut P,
        setup: Setup,
        layout: Width,
        events: impl Fn(bool) -> usize,
        ci: Option<Arc<CiQueues>>,
    ) -> Self {
        let max_events = events(P::INFO.midi_input);
        let max_out_events = events(P::INFO.midi_output);
        let replies = ci.as_deref().is_some_and(CiQueues::answers);
        let processor = build(
            plugin,
            &ProcessSetup {
                sample_rate: setup.sample_rate,
                max_frames: setup.max_frames.get(),
                layout,
                max_events,
                max_out_events,
            },
        );
        let mut audio = Active::around(
            processor,
            layout,
            setup.max_frames,
            max_events,
            out_room(max_out_events, ci.as_deref()),
            P::INFO.midi_groups,
        );
        if replies {
            audio.ci_ports = midi_ci::Ports::with_room(max_events);
        }
        if ci.is_some() {
            audio.ci_changes = Vec::with_capacity(midi_ci::CHANGES);
            // The processor read the same offers from the plugin as it was
            // built.
            let mut offers = Vec::new();
            plugin.profiles(&mut offers);
            midi_ci::keep_first(&mut offers);
            audio.ci_told = midi_ci::Told::new(offers);
        }
        if ci.as_deref().is_some_and(CiQueues::sends_reports) {
            audio.ci_reports = Some(midi_ci::ReportRoom::new());
        }
        audio.ci = ci;
        audio.own_room = max_out_events;
        audio
    }

    /// Whether an activation from `now` would only build its processor again.
    #[cfg(feature = "vst3")]
    pub(super) fn serves(&self, now: BuiltFrom) -> bool {
        !self.faulted && self.built_from == Some(now)
    }

    /// The last block's MIDI, decoded.
    #[cfg(all(test, feature = "vst3"))]
    pub(super) fn midi(&self) -> hapto_midi::Midi<'_> {
        self.midi.midi()
    }

    /// Returns its processor, and its upgrade for the next activation's
    /// processor to take.
    pub(super) fn into_parts(self) -> (Box<R>, Upgrade) {
        (self.processor, self.upgrade)
    }

    fn around(
        processor: Box<R>,
        layout: Width,
        max_frames: NonZeroUsize,
        max_events: usize,
        max_out_events: usize,
        groups: u8,
    ) -> Self {
        Active {
            processor,
            channels: Channels::new(layout.inputs, layout.outputs, max_frames),
            arrivals: Arrivals::with_room(max_events, groups),
            events: EventList::with_capacity(max_events),
            sysex_dropped: 0,
            waiting: EventList::with_capacity(max_events),
            waiting_sysex: 0,
            upgrade: Upgrade::new(),
            // A note-off may end several notes, so there is room for twice as
            // many messages as packets.
            midi: MidiList::with_room(
                max_events.saturating_mul(2),
                hapto_midi::BLOCK_SYSEX_BYTES,
                Decoder::with_room(hapto_midi::NOTES, SYSEX_BYTES),
            ),
            out_events: EventList::with_capacity(max_out_events),
            groups,
            learn: None,
            faulted: false,
            #[cfg(feature = "vst3")]
            built_from: None,
            ci_ports: midi_ci::Ports::default(),
            ci: None,
            ci_taking: midi_ci::Taking::default(),
            ci_changes: Vec::new(),
            ci_told: midi_ci::Told::default(),
            ci_reports: None,
            own_room: max_out_events,
        }
    }
}

/// Returns the room of a block's MIDI out: `max_out_events`, the processor's
/// room, which `ProcessSetup::max_out_events` gives it, and room of its own
/// for the most of MIDI-CI's replies that a block sends when `ci`'s shell may
/// reply in-band, even in a plugin that declares no MIDI out.
pub(super) fn out_room(max_out_events: usize, ci: Option<&CiQueues>) -> usize {
    max_out_events.saturating_add(ci.map_or(0, CiQueues::reply_room))
}

/// The block's MIDI in, which an exporter fills with its host's packets, each
/// at a frame of the block, in any order.
///
/// The block takes them in time order, and those at one frame by their
/// [`Rank`] and then in the order that they came, because VST3 hands each
/// controller over in a queue of its own and its notes in a list beside them.
/// Once they are in order, MIDI 1.0 is upgraded to MIDI 2.0, so nothing above
/// interprets MIDI 1.0.
///
/// The last eighth of the block's room is kept for what ends a sound, as
/// [`ends_a_sound`] says. A packet that does not end one is dropped and
/// counted once the rest of the room is full, so dense MIDI can cost a
/// note-on or a step of a sweep, but never the note-off or the pedal's
/// release that a sound waits for. That share is 256 packets of
/// [`MAX_EVENTS`](crate::MAX_EVENTS), room for a note-off of every note that
/// the decoder holds, or for All Notes Off and each pedal's release on all 16
/// channels. It does not cover more than that past a full room, such as a
/// note-off for every key of every channel at once, nor MIDI lost before the
/// engine or on the way out.
#[cfg_attr(
    not(any(hapto_exporter, test)),
    expect(dead_code, reason = "no exporter is built")
)]
pub(crate) struct MidiIn<'a> {
    arrivals: &'a mut Arrivals,
}

impl MidiIn<'_> {
    /// Adds the host's next packet, or drops and counts it past the block's
    /// room.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    #[cfg_attr(
        not(any(hapto_exporter, test)),
        expect(dead_code, reason = "no exporter is built")
    )]
    pub(crate) fn push(&mut self, event: Event) {
        self.arrivals.push(event, Rank::Listed, 0);
    }

    /// Adds a packet that came in on the host's MIDI port `port`, as
    /// [`push`](Self::push) does, for a host with several ports. MIDI-CI's
    /// replies to it go back to that port, and [`push`](Self::push) puts a
    /// packet on port 0.
    #[cfg_attr(
        not(feature = "standalone"),
        expect(dead_code, reason = "the standalone app alone has several ports")
    )]
    pub(crate) fn push_from(&mut self, event: Event, port: u8) {
        self.arrivals.push(event, Rank::Listed, port);
    }

    /// Adds a packet that goes at its frame by `rank`, then by the order that
    /// it came in.
    ///
    /// It is for a host that hands controllers over in queues of their own,
    /// as VST3 does, so that a data entry finds its address, and a low byte
    /// its high byte, whatever order the queues come in, as [`Rank`] says.
    /// Past the block's room, the packet is dropped and counted.
    #[cfg_attr(
        not(any(feature = "vst3", test)),
        expect(dead_code, reason = "VST3 alone hands controllers over apart")
    )]
    pub(crate) fn push_ranked(&mut self, event: Event, rank: Rank) {
        self.arrivals.push(event, rank, 0);
    }

    /// Returns whether the block has room for another packet, if it ends a
    /// sound.
    ///
    /// An exporter stops reading there if its host claims more packets than
    /// fit. It reads on past [`room`](Self::room), so a note-off after dense
    /// MIDI still arrives.
    #[cfg_attr(
        not(feature = "vst3"),
        expect(dead_code, reason = "VST3 alone reads a host's claims")
    )]
    pub(crate) fn has_room(&self) -> bool {
        self.arrivals.room() > self.arrivals.packets.len()
    }

    /// Returns how many more packets the block has room for that do not end
    /// a sound: its room less what waits from blocks of no frames, and less
    /// the part kept for what ends a sound.
    ///
    /// A SysEx and an exporter's count of the packets it may still read take
    /// this room alone, so nothing but what ends a sound takes the part kept.
    #[cfg_attr(
        not(any(feature = "cabi", feature = "vst3", test)),
        expect(dead_code, reason = "no exporter reads a host's claims")
    )]
    pub(crate) fn room(&self) -> usize {
        self.arrivals
            .open()
            .saturating_sub(self.arrivals.packets.len())
    }

    /// Counts `count` messages that the host sent and the exporter did not
    /// read for lack of room, or that its host lost before them.
    #[cfg_attr(
        not(any(hapto_hosted, test)),
        expect(dead_code, reason = "no exporter reads a host's claims")
    )]
    pub(crate) fn add_dropped(&mut self, count: u32) {
        self.arrivals.dropped = self.arrivals.dropped.saturating_add(count);
    }

    /// Counts `count` SysEx messages that the exporter dropped whole before
    /// the block, as [`admit_sysex`](Self::admit_sysex) counts one that it
    /// refuses.
    #[cfg_attr(
        not(hapto_au),
        expect(
            dead_code,
            reason = "only the Audio Units exporter drops a SysEx before the block"
        )
    )]
    pub(crate) fn add_dropped_sysex(&mut self, count: u32) {
        self.arrivals.sysex = self.arrivals.sysex.saturating_add(count);
    }

    /// Returns whether a SysEx of `bytes` data bytes in `packets` packets goes
    /// into the block whole. One that doesn't is counted once, as a dropped
    /// SysEx.
    ///
    /// It goes in when it is no longer than [`SYSEX_BYTES`], and its packets
    /// fit the block's room with a packet left for each of the `after`
    /// messages still to read, so a long SysEx never takes the room of a
    /// note-off behind it. An exporter asks before it builds a packet, so a
    /// SysEx it refuses costs what a short one does.
    #[cfg_attr(
        not(any(feature = "cabi", feature = "vst3", test)),
        expect(dead_code, reason = "no exporter hands a SysEx whole")
    )]
    pub(crate) fn admit_sysex(&mut self, bytes: usize, packets: usize, after: usize) -> bool {
        let fits = bytes <= SYSEX_BYTES && packets <= self.room().saturating_sub(after);
        if !fits {
            self.arrivals.sysex = self.arrivals.sysex.saturating_add(1);
        }
        fits
    }

    /// Pushes a whole SysEx's `data` at `offset` on `group`, or
    /// counts it once if [`admit_sysex`](Self::admit_sysex) refuses it with
    /// `after` messages still to read.
    #[cfg_attr(
        not(feature = "vst3"),
        expect(dead_code, reason = "VST3 alone hands a SysEx as its bytes")
    )]
    pub(crate) fn push_sysex(&mut self, offset: u32, group: u8, data: &[u8], after: usize) {
        if self.admit_sysex(data.len(), SysEx7::count(data.len()), after) {
            SysEx7::packets(group, data, |words| self.push(Event::new(offset, words)));
        }
    }
}

impl Extend<Event> for MidiIn<'_> {
    /// Adds each packet as [`push`](Self::push) does.
    fn extend<I: IntoIterator<Item = Event>>(&mut self, events: I) {
        for event in events {
            self.push(event);
        }
    }
}

/// A packet's place among those at its frame, which sorts before the order
/// that it came in.
///
/// A host that hands controllers over in queues, as VST3 does, orders the
/// points within each queue and none between its queues, nor between them and
/// its notes. So these rules order the packets at one frame:
///
/// - A note-off goes before every queue's points, so a pedal that goes down
///   there for the next note doesn't hold the note that ends, and a bend
///   doesn't move it. It stays behind a note-on that the host listed before
///   it on its key, because it may end that note.
/// - Reset All Controllers goes before every other point, so what a part sets
///   after it stays set.
/// - A queue's first point there goes before any queue's second, so the second
///   of two parameter numbers finds its own data entry.
/// - Among points of one place, an address goes before its data entry, and
///   a high byte before its low byte, as [`Role`] orders them.
/// - The null number goes after every other point, so the parameter number that
///   it closes gets its data entry first.
/// - Any other packet that no queue holds, such as a note-on, goes after
///   every queue's points, as in JUCE's wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    not(feature = "vst3"),
    expect(dead_code, reason = "VST3 alone hands controllers over apart")
)]
pub(crate) enum Rank {
    /// A note-off that goes before the queues' points, as [`Arrivals::take`]
    /// finds.
    Ended,
    /// A point of Reset All Controllers (121).
    Reset,
    /// A point of any other queue.
    Queued {
        /// How many points of its queue come before it at its frame, the null
        /// number's aside.
        place: u32,
        /// What its controller is to a data entry.
        role: Role,
    },
    /// A byte of the null number, 127 on controller 100 or 101.
    Null,
    /// Any other packet that no queue holds.
    Listed,
}

/// What a MIDI 1.0 controller is to a parameter number's data entry, in the
/// order that the data entry needs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    not(any(feature = "vst3", test)),
    expect(dead_code, reason = "VST3 alone hands controllers over apart")
)]
pub(crate) enum Role {
    /// A registered or assignable parameter's address (controllers 98 to
    /// 101), which its data entry needs.
    Address,
    /// A 14-bit controller's high byte (controllers 0 to 31), which its low
    /// byte (32 to 63) refines, the data entry high byte (6) among them.
    HighByte,
    /// Every other controller.
    Rest,
}

/// How much of the room is kept for what ends a sound, as a share of it: an
/// eighth, in a block as [`MidiIn`] says, and where the plugin's own MIDI waits
/// for one.
pub(crate) const ENDING_SHARE: usize = 8;

/// The block's MIDI in as the exporter hands it over.
///
/// Each packet has its rank and the order that it came in, so the packets
/// sort by frame, rank and then that order, and no two are equal. It keeps
/// its port too, for MIDI-CI's replies.
///
/// The VST3 test host reads a plugin's events back into MIDI through one, as
/// the exporter reads a host's.
#[derive(Debug)]
pub(crate) struct Arrivals {
    packets: Vec<(Event, Rank, usize, u8)>,
    /// How many groups of MIDI the plugin takes.
    groups: u8,
    /// The room that MIDI waiting from blocks of no frames takes.
    reserved: usize,
    /// The last part of the room, which only a packet that ends a sound
    /// takes.
    ending: usize,
    /// The messages past the room, or lost before it.
    dropped: u32,
    /// The whole SysEx that the exporter dropped.
    sysex: u32,
}

impl Arrivals {
    /// Makes room for `room` packets, for a plugin that takes `groups`
    /// groups of MIDI. Allocates.
    pub(crate) fn with_room(room: usize, groups: u8) -> Self {
        Arrivals {
            packets: Vec::with_capacity(room),
            groups,
            reserved: 0,
            ending: room / ENDING_SHARE,
            dropped: 0,
            sysex: 0,
        }
    }

    /// Returns the block's room, less what waits.
    fn room(&self) -> usize {
        self.packets.capacity().saturating_sub(self.reserved)
    }

    /// Returns the block's room for a packet that does not end a sound, which
    /// stops short of the kept part. What waits came first, so it fills the
    /// room from the front.
    fn open(&self) -> usize {
        self.packets
            .capacity()
            .saturating_sub(self.ending)
            .saturating_sub(self.reserved)
    }

    /// Adds `event` at `rank`, from `port`, if there is room for it, without
    /// allocating.
    fn push(&mut self, event: Event, rank: Rank, port: u8) {
        // A packet on a group past the plugin's never reaches it. A SysEx is
        // counted as a dropped SysEx once, at its start.
        if !on_a_group(&event, self.groups) {
            match event.sysex7() {
                Some(part) if part.form.begins() => self.sysex = self.sysex.saturating_add(1),
                Some(_) => {}
                None => self.dropped = self.dropped.saturating_add(1),
            }
            return;
        }
        let room = if ends_a_sound(&event) {
            self.room()
        } else {
            self.open()
        };
        if self.packets.len() < room {
            let order = self.packets.len();
            self.packets.push((event, rank, order, port));
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    /// Takes what `midi` pushes, in the room left by `reserved` packets, and
    /// puts it in time order.
    pub(crate) fn take(&mut self, reserved: usize, midi: impl FnOnce(&mut MidiIn<'_>)) {
        self.packets.clear();
        self.reserved = reserved;
        self.dropped = 0;
        self.sysex = 0;
        midi(&mut MidiIn { arrivals: self });
        // No two keys are equal, so an unstable sort, which sorts in place
        // without allocating, keeps the order that they came in.
        self.packets
            .sort_unstable_by_key(|&(event, rank, order, _)| (event.offset, rank, order));
        for frame in self
            .packets
            .chunk_by_mut(|(event, ..), (next, ..)| event.offset == next.offset)
        {
            end_notes_first(frame);
        }
    }

    /// Returns the packets that the last [`take`](Self::take) kept, in time
    /// order.
    #[cfg(all(feature = "vst3", any(test, feature = "test-host")))]
    pub(crate) fn packets(&self) -> impl Iterator<Item = &Event> {
        self.packets.iter().map(|(event, ..)| event)
    }

    /// Returns how many messages the last [`take`](Self::take) dropped,
    /// whole SysEx messages among them.
    #[cfg(all(feature = "vst3", any(test, feature = "test-host")))]
    pub(crate) fn dropped(&self) -> u32 {
        self.dropped.saturating_add(self.sysex)
    }
}

/// Puts the note-offs of `frame`, one frame's packets in order, before its
/// queues' points, as [`Rank`] says.
fn end_notes_first(frame: &mut [(Event, Rank, usize, u8)]) {
    // Only a frame with both kinds of packet has an order to choose, and its
    // points come first.
    if !matches!(frame, [(_, first, ..), .., (_, Rank::Listed, ..)] if *first != Rank::Listed) {
        return;
    }
    // The keys struck so far at the frame, on each channel of each group.
    let mut struck = [[KeySet::EMPTY; 16]; 16];
    for (event, rank, ..) in frame.iter_mut() {
        let Some(voice) = event.channel_voice() else {
            continue;
        };
        let keys = struck
            .get_mut(usize::from(voice.group))
            .and_then(|channels| channels.get_mut(usize::from(voice.channel)));
        let Some(keys) = keys else {
            continue;
        };
        match voice.message {
            ChannelMessage::NoteOn { note, .. } => {
                keys.insert(Key::from_wire(note));
            }
            ChannelMessage::NoteOff { note, .. } if !keys.contains(Key::from_wire(note)) => {
                *rank = Rank::Ended;
            }
            _ => {}
        }
    }
    frame.sort_unstable_by_key(|&(_, rank, order, _)| (rank, order));
}

/// Returns whether `event` is on one of the first `groups` groups, or on
/// none, as the groupless utility and stream messages are.
fn on_a_group(event: &Event, groups: u8) -> bool {
    !event.message_type().has_group() || event.group() < groups
}

/// Returns the most of `out`'s packets that go out when the first `replies`
/// are MIDI-CI's and the processor's own follow in room for `own_room`.
///
/// [`MidiOut::send`] sends a SysEx whole or not at all, and it measures the
/// SysEx against the whole list, so one that the processor's own room would
/// cut is left out from its first packet. A SysEx that went out packet by
/// packet, with other MIDI between its packets, can still lose its end, as
/// [`MidiOut::send_packet`] says.
fn whole_within(out: &[Event], replies: usize, own_room: usize) -> usize {
    let mut limit = replies.saturating_add(own_room);
    // Whether the packet before `at` leaves a SysEx open.
    let open = |at: usize| {
        let last = at.checked_sub(1).and_then(|last| out.get(last));
        last.and_then(Event::sysex7)
            .is_some_and(|packet| !packet.form.ends())
    };
    // The walk stops at the replies, which are never the processor's to
    // lose, and so it ends.
    while out.len() > limit && limit > replies && open(limit) {
        limit = limit.saturating_sub(1);
    }
    limit
}

/// Returns whether `event` ends a sound, in either protocol, because it is
/// one of these:
///
/// - a note-off, or a MIDI 1.0 note-on at velocity 0, the commonest release a
///   keyboard sends
/// - a pedal's release: sustain (64), sostenuto (66) or soft (67) below the
///   middle of its range
/// - a channel mode message (controllers 120 to 127), such as All Notes Off
///
/// A MIDI 2.0 note-on at velocity 0 starts a note, as MIDI 2.0 reads it.
pub(crate) fn ends_a_sound(event: &Event) -> bool {
    if let Some(voice) = event.midi1_voice() {
        return match voice.message {
            Midi1Message::NoteOff { .. } | Midi1Message::NoteOn { velocity: 0, .. } => true,
            Midi1Message::ControlChange { controller, value } => releases(controller, value < 64),
            _ => false,
        };
    }
    match event.channel_voice().map(|voice| voice.message) {
        Some(ChannelMessage::NoteOff { .. }) => true,
        Some(ChannelMessage::ControlChange { controller, value }) => {
            releases(controller, value < 0x8000_0000)
        }
        _ => false,
    }
}

/// Returns whether a control change of `controller` ends a sound, with
/// `low` its value's place below the middle of its range.
fn releases(controller: u8, low: bool) -> bool {
    match controller {
        number::SUSTAIN | number::SOSTENUTO | number::SOFT => low,
        120..=127 => true,
        _ => false,
    }
}

/// Fills `audio`'s MIDI in for a block with what waits from blocks of no
/// frames, then with what `midi` pushes, in time order.
///
/// What waits moves to the block before the exporter's code runs, so a panic
/// there never plays it again.
fn fill<R>(audio: &mut Active<R>, midi: impl FnOnce(&mut MidiIn<'_>)) {
    let Active {
        arrivals,
        events,
        sysex_dropped,
        waiting,
        waiting_sysex,
        upgrade,
        ci_ports,
        ..
    } = audio;
    let midi_ci::Ports {
        events: ports,
        waiting: waiting_ports,
        ..
    } = ci_ports;
    events.clear();
    ports.clear();
    for &event in waiting.as_slice() {
        events.push(event);
    }
    for &port in waiting_ports.iter() {
        midi_ci::tag(ports, port, 1);
    }
    events.add_dropped(waiting.dropped());
    *sysex_dropped = std::mem::take(waiting_sysex);
    waiting.clear();
    waiting_ports.clear();
    arrivals.take(events.as_slice().len(), midi);
    events.add_dropped(arrivals.dropped);
    *sysex_dropped = sysex_dropped.saturating_add(arrivals.sysex);
    for &(event, .., port) in &arrivals.packets {
        let before = events.as_slice().len();
        upgrade.event(&event, events);
        let added = events.as_slice().len().saturating_sub(before);
        midi_ci::tag(ports, port, added);
    }
}

/// Keeps what `midi` pushes in a block of no frames for the next block with
/// frames, after what earlier ones kept.
///
/// Each packet is put in order, then upgraded at once at frame 0, so the
/// next block's parameter-number controllers never overtake a kept data
/// entry. A panic in `midi` keeps nothing of it.
fn keep<R>(audio: &mut Active<R>, midi: impl FnOnce(&mut MidiIn<'_>)) {
    let Active {
        arrivals,
        waiting,
        waiting_sysex,
        upgrade,
        ci_ports,
        ..
    } = audio;
    arrivals.take(waiting.as_slice().len(), midi);
    waiting.add_dropped(arrivals.dropped);
    *waiting_sysex = waiting_sysex.saturating_add(arrivals.sysex);
    for &(event, .., port) in &arrivals.packets {
        let before = waiting.as_slice().len();
        upgrade.event(&Event { offset: 0, ..event }, waiting);
        let added = waiting.as_slice().len().saturating_sub(before);
        midi_ci::tag(&mut ci_ports.waiting, port, added);
    }
}

/// Adds what the plugin sent to its own processor to the block's `events`, at
/// frame 0 and ahead of the host's MIDI, and returns how many SysEx were lost
/// on the way. What the host's MIDI leaves no room for waits for the next
/// block.
fn add_sent(inbox: &MidiInbox, events: &mut EventList) -> u32 {
    let host_events = events.as_slice().len();
    let room = events.capacity().saturating_sub(host_events);
    let lost = inbox.take(room, |event| events.push(event));
    events.add_dropped(lost.messages);
    // The host's events were pushed first, so this moves them after the sent
    // ones.
    events.as_mut_slice().rotate_left(host_events);
    lost.sysex
}

/// What a block found in the audio slot.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Held<T> {
    /// The processor ran the block, which came to this.
    Ran(T),
    /// The processor panicked in the block; it is marked faulted now.
    Panicked,
    /// No processor, one that panicked before, or a slot an activation
    /// holds: nothing ran.
    Idle,
}

/// Runs `block` on the processor in `slot`, when no one else holds the slot,
/// there is a processor and it never panicked.
///
/// A panic in `block` is caught here, while the slot is still held, and
/// marks that processor faulted, so the mark stays with it. An activation,
/// which must wait for the slot to replace the processor, installs one that
/// starts clean, however the two threads interleave.
pub(super) fn run_held<R, T>(
    slot: &AudioSlot<Option<Active<R>>>,
    block: impl FnOnce(&mut Active<R>) -> T,
) -> Held<T> {
    let Some(mut held) = slot.try_hold() else {
        return Held::Idle;
    };
    let Some(audio) = held.as_mut() else {
        return Held::Idle;
    };
    if audio.faulted {
        return Held::Idle;
    }
    match panic::catch_unwind(AssertUnwindSafe(|| block(&mut *audio))) {
        Ok(result) => Held::Ran(result),
        Err(_) => {
            audio.faulted = true;
            Held::Panicked
        }
    }
}

/// A reset asked of the processor in the audio slot, which the next block
/// on it runs first.
pub(super) struct PendingReset(AtomicBool);

impl PendingReset {
    pub(super) fn new() -> Self {
        PendingReset(AtomicBool::new(false))
    }

    /// Asks the next block to reset its processor first. Any thread.
    pub(super) fn ask(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether a reset was asked, clearing the request: for a block that
    /// holds the slot.
    fn take(&self) -> bool {
        self.0.swap(false, Ordering::AcqRel)
    }
}

/// Puts `audio` in the empty `slot` for an activation. A reset asked of the
/// processor before it is dropped, since the new one has nothing to clear.
///
/// The request is cleared while the slot is held. A block reaches the new
/// processor only by holding the slot after that, so a reset asked once a
/// block has run on it is kept for the next one.
///
/// `audio` takes `kept`, the upgrade of the processor before it, so a data
/// entry or a program change after the activation still finds the number or
/// the bank that the host's MIDI 1.0 selected before it.
///
/// What the plugin sent to the processor before, through `inbox`, is dropped
/// while the slot is held, because only its holder may empty the inbox.
pub(super) fn install<R>(
    slot: &AudioSlot<Option<Active<R>>>,
    reset: &PendingReset,
    inbox: &MidiInbox,
    mut audio: Active<R>,
    kept: Option<Upgrade>,
) {
    if let Some(upgrade) = kept {
        audio.upgrade = upgrade;
    }
    let mut held = slot.hold();
    reset.0.store(false, Ordering::Release);
    inbox.clear();
    // The new processor reads its profiles from the plugin, so the changes
    // that waited for the old one are dropped.
    if let Some(ci) = &audio.ci {
        ci.clear_changes();
    }
    *held = Some(audio);
}

/// What a block came to, for the shell to answer its host with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// A block of no frames: the host's writes landed and nothing played.
    Empty,
    /// The block did not play: the shell writes silence to every output.
    Silent,
    /// The processor played it, answering this for its last piece.
    Played(Status),
}

impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Processes one block of `frames` frames, in this order:
    ///
    /// - `automation` hands over the host's automation queue by queue, which
    ///   lands before the block.
    /// - `midi` hands over the host's MIDI, which is upgraded as it arrives,
    ///   and learn's audio side runs over it if the plugin's parts have learn
    ///   on.
    /// - What the plugin sent to its own processor goes ahead of that MIDI.
    /// - The processor runs, in pieces if the block is longer than the
    ///   activation promised.
    /// - `sent` gets the MIDI that the processor sent, at the block's frames,
    ///   for the exporter to pass to its host.
    ///
    /// `sent` is not called for a block of no frames, or if no processor
    /// runs, and `midi` is not called if no processor runs. A block of no
    /// frames, such as a VST3 host's flush, plays nothing:
    ///
    /// - What `midi` hands over is put in order, upgraded and kept.
    /// - The next block with frames plays it at frame 0, before its own
    ///   MIDI, and reports its drops. It shares that block's room.
    /// - A reset asked meanwhile runs before it, and an activation or a
    ///   deactivation drops it, uncounted.
    /// - It may come on any thread that may call this, and no two calls
    ///   overlap.
    ///
    /// Open: a note-on kept from a block of no frames, followed by a host's
    /// stop, plays after the stop's reset. A host that relied on the reset to
    /// end it leaves it sounding.
    ///
    /// - A panic in the processor is caught while it is still held (see
    ///   [`run_held`]). The block is silent, and so is every block until the
    ///   next activation's processor.
    /// - A panic elsewhere, such as in the automation walk or `midi`, is
    ///   caught here, and silences only that block and leaves the processor
    ///   alone.
    /// - A panic in `sent` comes after the block played, so it is counted and
    ///   the block stands.
    ///
    /// The calling thread carries the params crate's audio-thread mark
    /// throughout, so a debug build panics, caught as above, at any lock or
    /// audio-side drop that the block reaches. Nothing here drops a
    /// processor, so one that panicked stays in its slot until the main
    /// thread replaces or takes it.
    ///
    /// # Safety
    ///
    /// Each non-null pointer in `inputs` is valid for reading, and in
    /// `outputs` for reading and writing, `frames` floats until this call
    /// returns, and nothing else reads or writes them meanwhile. Any two of
    /// them are one buffer or share no float: an output may be the same
    /// buffer as an input, as a host processing in place hands it.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    #[cfg_attr(
        not(any(hapto_hosted, test)),
        expect(
            dead_code,
            reason = "the standalone exporter plays its blocks through `process_routed`"
        )
    )]
    pub(crate) unsafe fn process(
        &self,
        frames: usize,
        inputs: &[*mut f32],
        outputs: &[*mut f32],
        automation: impl FnOnce(&mut Points<'_>),
        midi: impl FnOnce(&mut MidiIn<'_>),
        sent: impl FnOnce(&[Event]),
    ) -> Outcome {
        let _audio = audio_thread::enter();
        let sent = |events: &[Event], _: &[To]| sent(events);
        // SAFETY: this function's contract, passed on whole.
        let block = || unsafe { self.play(frames, inputs, outputs, automation, midi, sent) };
        self.faults.guard(Outcome::Silent, block)
    }

    /// Hands `show` each value that the host should show and not record, for a
    /// shell whose host takes them with a block: VST3's as the block's output
    /// parameter changes, and the C interface's in the block's list.
    ///
    /// The shell calls it after [`process`](Self::process), so a value that
    /// the block moved goes out with that block. `show` returns whether the
    /// host took the value, and one that it didn't take waits for the next
    /// block. Thread: audio. It allocates nothing itself and never waits.
    #[cfg(any(feature = "vst3", feature = "cabi"))]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn show_in_block(&self, show: impl FnMut(ParamId, f64) -> bool) {
        let _audio = audio_thread::enter();
        self.faults.guard((), || self.set.show_values(show));
    }

    /// Does what [`process`](Self::process) does, for a host with several
    /// MIDI ports, which puts each packet on its port with
    /// [`MidiIn::push_from`].
    ///
    /// `sent` also gets the destination of each of MIDI-CI's replies, which
    /// come first in what the block sent, one for each packet. It's empty
    /// when the block sent no reply.
    ///
    /// # Safety
    ///
    /// As [`process`](Self::process).
    #[cfg(feature = "standalone")]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) unsafe fn process_routed(
        &self,
        frames: usize,
        inputs: &[*mut f32],
        outputs: &[*mut f32],
        automation: impl FnOnce(&mut Points<'_>),
        midi: impl FnOnce(&mut MidiIn<'_>),
        sent: impl FnOnce(&[Event], &[To]),
    ) -> Outcome {
        let _audio = audio_thread::enter();
        // SAFETY: this function's contract, passed on whole.
        let block = || unsafe { self.play(frames, inputs, outputs, automation, midi, sent) };
        self.faults.guard(Outcome::Silent, block)
    }

    /// Runs the block, and catches the panics of the processor, `midi` and
    /// `sent`.
    ///
    /// # Safety
    ///
    /// As [`process`](Self::process).
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    unsafe fn play(
        &self,
        frames: usize,
        inputs: &[*mut f32],
        outputs: &[*mut f32],
        automation: impl FnOnce(&mut Points<'_>),
        midi: impl FnOnce(&mut MidiIn<'_>),
        sent: impl FnOnce(&[Event], &[To]),
    ) -> Outcome {
        {
            let mut room = self.automation.try_hold();
            let mut points = Points::new(room.as_deref_mut(), &self.host);
            points.show_tied(self.tied.mapped());
            automation(&mut points);
            points.apply();
        }
        // After the host's writes, as JUCE's wrapper reads them outside the
        // plugin's `processBlock` and its `ScopedNoDenormals`.
        let _flush = FlushDenormals::new();
        if frames == 0 {
            // `keep` runs the exporter's code, so a panic in it is counted
            // and faults no processor.
            run_held(&self.audio, |audio| {
                self.faults.caught(|| keep(audio, midi));
            });
            return Outcome::Empty;
        }
        let held = run_held(&self.audio, |audio| {
            if self.reset.take() {
                audio.processor.reset();
            }
            // `fill` runs the exporter's code, not the processor's, so a panic
            // in it silences the block without faulting the processor.
            if self.faults.caught(|| fill(audio, midi)) {
                return Outcome::Silent;
            }
            let (inbox, route) = (&self.midi_inbox, (&self.tied, &self.host));
            // SAFETY: this function's contract.
            let status = unsafe { pieces(audio, inbox, route, frames, inputs, outputs) };
            self.blocks.played();
            self.request_programs(audio.midi.midi());
            // `sent` is the exporter's code too. The block has already
            // played, so a panic in it is counted and the block stands.
            let out = audio.out_events.as_slice();
            let to = audio.ci_ports.replies.as_slice();
            self.faults.caught(|| sent(out, to));
            Outcome::Played(status)
        });
        match held {
            Held::Ran(outcome) => outcome,
            Held::Panicked => {
                self.faults.record(Fault::AudioPanic);
                Outcome::Silent
            }
            Held::Idle => Outcome::Silent,
        }
    }
}

/// Runs the processor over the block in pieces of at most the activation's
/// frames, and returns the last piece's status.
///
/// Learn's audio side runs first, once, over the whole block's events, as the
/// host's automation lands before the block. So every piece reads what a
/// learned controller wrote, and learn counts host blocks, which time its
/// wait for the second half of a 14-bit pair. In a block that plays in
/// pieces, a controller in a later piece applies from the block's start.
///
/// Nothing reads the block's MIDI before learn does, because learn rewrites a
/// controller that plays one of the plugin's remaps, and removes the messages
/// that it uses if its `Config::exclusive` is on.
///
/// What the plugin sent through `inbox` joins the block's events after learn,
/// so playing the page's keys never teaches one to a parameter, and learn
/// never removes what the plugin sent.
///
/// The block's MIDI is then decoded once, and each piece gets the messages
/// and packets that fall in it, at frames from its own start. A message past
/// the block's end plays at the last frame of the last piece, because
/// dropping it could lose a note-off and leave a note hanging.
///
/// The first piece also reports the block's drops, which were lost before
/// any piece ran, at unknown frames. It is the earliest that a processor can
/// act on them, and reporting them once keeps the pieces' total equal to the
/// block's count.
///
/// Every piece sends into the block's list. When the piece returns, what it
/// sent moves to the block's frames, and an event past the piece's end moves
/// to its last frame, as MIDI in does, so nothing lands in a later piece or
/// past the block. A later piece finds the earlier pieces' events already
/// there.
///
/// A Set Profile On or Off that the take found for a profile that the
/// processor knows of ends a piece at its frame, and reaches the processor
/// before the next piece starts. So the messages before it in the block
/// play before the change, and those at its frame or after play after it.
/// One at a frame past the block's end, which only a faulty host sends,
/// reaches the processor after the last piece, so the messages past the
/// end, which play in the last piece, come before it.
///
/// # Safety
///
/// As [`Engine::process`].
unsafe fn pieces<R: Processor>(
    audio: &mut Active<R>,
    inbox: &MidiInbox,
    (tied, params): (&Tied, &AudioParams),
    frames: usize,
    inputs: &[*mut f32],
    outputs: &[*mut f32],
) -> Status {
    let Active {
        processor,
        channels,
        events,
        sysex_dropped,
        midi,
        out_events,
        groups,
        learn,
        ci_ports,
        ci,
        ci_taking,
        ci_changes,
        ci_told,
        ci_reports,
        own_room,
        ..
    } = audio;
    let processor = &mut **processor;
    let in_band = ci.as_deref().is_some_and(CiQueues::in_band);
    // Before learn and the processor, so that neither reads a MIDI-CI
    // message that the responder replies to.
    if let Some(ci) = ci.as_deref() {
        let found = ci_told.found();
        ci.start(
            in_band,
            events,
            &ci_ports.events,
            ci_taking,
            found,
            ci_changes,
        );
    }
    // After the take, which reads each packet's port at its index, so the
    // route can take the tied controllers out of the block, and before learn
    // and the processor, which then read the moved parameters.
    tied.apply(events, params);
    if let Some(learn) = learn {
        learn.process(events);
    }
    let sysex_lost = add_sent(inbox, events);
    midi.read(events, frames);
    midi.add_sysex_dropped(sysex_dropped.saturating_add(sysex_lost));
    out_events.clear();
    ci_ports.replies.clear();
    let replies = match ci.as_deref() {
        Some(ci) => {
            let lists = midi_ci::CiLists {
                to: &mut ci_ports.replies,
                changes: ci_changes,
                reports: ci_reports.as_mut(),
                told: &mut *ci_told,
            };
            midi_ci::before_process(ci, in_band, processor, out_events, lists)
        }
        None => 0,
    };
    let mut status = Status::Continue;
    let mut offset = 0;
    while offset < frames {
        let at = u32::try_from(offset).unwrap_or(u32::MAX);
        ci_told.pass_until(at, processor);
        // At least a frame, since the activation's frames are never 0 and
        // the next Set Profile is past `offset`, so the loop ends.
        let mut length = frames
            .saturating_sub(offset)
            .min(channels.max_frames().get());
        if let Some(next) = ci_told.next_frame() {
            let until = usize::try_from(next.saturating_sub(at)).unwrap_or(usize::MAX);
            length = length.min(until.max(1));
        }
        let piece = midi.midi().between(offset, offset.saturating_add(length));
        let sent = out_events.as_slice().len();
        // SAFETY: each non-null channel holds `frames` floats (this
        // function's contract), so `offset + length` of them, nothing else
        // touches them during the call, and `length` is at most the
        // scratch's frames.
        status = unsafe {
            channels.run(inputs, outputs, offset, length, |block| {
                let audio = Audio::new(block, length);
                processor.process(Block::new(audio, piece, MidiOut::new(out_events)))
            })
        };
        let start = u32::try_from(offset).unwrap_or(u32::MAX);
        let last = Event::last_offset(length);
        for event in out_events.as_mut_slice().iter_mut().skip(sent) {
            event.offset = event.offset.min(last).saturating_add(start);
        }
        offset = offset.saturating_add(length);
    }
    // One at a frame past the block's last reaches the processor after it.
    ci_told.pass_until(u32::MAX, processor);
    keep_to_room(out_events, *groups, replies, *own_room);
    match ci.as_deref() {
        Some(ci) if in_band => ci.status(status),
        _ => status,
    }
}

/// Drops what the processor sent on a group past the plugin's `groups`, and
/// what it sent past its own room, `own_room`, beside the `replies` packets
/// at the front of `out_events`, and counts the latter as dropped. A SysEx
/// that passes the room is dropped whole. Thread: audio.
fn keep_to_room(out_events: &mut EventList, groups: u8, replies: usize, own_room: usize) {
    // A packet on a group past the plugin's has no place in any format, so
    // it is dropped, which only this tells the plugin's author.
    let mut strays = 0_u32;
    out_events.retain(|event| {
        let kept = on_a_group(event, groups);
        strays = strays.saturating_add(u32::from(!kept));
        kept
    });
    debug_assert!(
        strays == 0,
        "the processor sent MIDI on a group past the `midi_groups` in its PluginInfo"
    );
    // A processor whose plugin declares no MIDI out has no room for any, so
    // everything it sends is lost, which only this tells its author.
    debug_assert!(
        out_events.capacity() > 0 || out_events.dropped() == 0,
        "the processor sent MIDI with no room for it: set `midi_output` in its PluginInfo"
    );
    // The replies' room is theirs alone, so what the processor sent past its
    // own room is dropped and counted, as it would be without the replies,
    // and all of it for a plugin that declares no MIDI out.
    let limit = whole_within(out_events.as_slice(), replies, own_room);
    let over = out_events.as_slice().len().saturating_sub(limit);
    if over > 0 {
        debug_assert!(
            own_room > 0,
            "the processor sent MIDI with no room for it: set `midi_output` in its PluginInfo"
        );
        let mut kept = 0_usize;
        out_events.retain(|_| {
            kept = kept.saturating_add(1);
            kept <= limit
        });
        out_events.add_dropped(u32::try_from(over).unwrap_or(u32::MAX));
    }
}

#[cfg(test)]
pub(super) mod tests;

#[cfg(all(test, loom))]
mod loom_models {
    use loom::sync::Arc;

    use std::num::NonZeroUsize;

    use hapto_midi::{Key, NoteOn};

    use super::{Active, Held, PendingReset, install, run_held};
    use crate::boundary::AudioSlot;
    use crate::layout::Width;
    use crate::midi_sender::{MidiInbox, MidiSender};

    /// A processor that says which activation built it.
    #[derive(Debug)]
    struct Built(u32);

    fn audio(activation: u32) -> Option<Active<Built>> {
        Some(Active::around(
            Box::new(Built(activation)),
            Width::new(0, 0),
            NonZeroUsize::MIN,
            0,
            0,
            1,
        ))
    }

    /// A block whose processor panics races an activation that replaces
    /// the processor. Whatever the interleaving, the fault marks the
    /// processor the block ran on and no other: the activation's own
    /// starts clean unless the block ran on it.
    #[test]
    fn loom_a_panicking_block_racing_an_activation_marks_only_its_own_processor() {
        loom::model(|| {
            let slot = Arc::new(AudioSlot::new(audio(1)));
            let audio_side = Arc::clone(&slot);
            let block = loom::thread::spawn(move || {
                let mut ran_on = None;
                let held = run_held(&audio_side, |audio: &mut Active<Built>| {
                    ran_on = Some(audio.processor.0);
                    // Unwinds as a panic does, without the panic hook's
                    // message for every interleaving.
                    std::panic::resume_unwind(Box::new(()))
                });
                assert!(matches!(held, Held::Panicked | Held::Idle), "{held:?}");
                ran_on
            });
            let old = slot.hold().replace(audio(2).expect("built"));
            let ran_on = block.join().expect("the audio thread");

            let old = old.expect("the first processor");
            assert_eq!(old.faulted, ran_on == Some(1), "the first processor");
            let new = slot.try_hold().expect("free once both let go");
            let new = new.as_ref().expect("the activation's processor");
            assert_eq!(new.faulted, ran_on == Some(2), "the activation's processor");
        });
    }

    /// A block, then a reset asked once it is done, as a host's stop of
    /// processing asks one, race an activation that takes the processor out,
    /// installs another and drops the resets asked of the first. Whatever the
    /// interleaving, once the block ran on the new processor the reset
    /// asked after it is kept for the next block.
    #[test]
    fn loom_a_reset_asked_after_a_block_on_a_new_processor_is_kept() {
        loom::model(|| {
            let slot = Arc::new(AudioSlot::new(audio(1)));
            let reset = Arc::new(PendingReset::new());
            let (audio_side, asked) = (Arc::clone(&slot), Arc::clone(&reset));
            let block = loom::thread::spawn(move || {
                // As a block takes the request before it plays.
                let held = run_held(&audio_side, |audio: &mut Active<Built>| {
                    asked.take();
                    audio.processor.0
                });
                asked.ask();
                held
            });
            let built = audio(2).expect("built");
            let old = slot.hold().take();
            install(&slot, &reset, &MidiInbox::default(), built, None);
            let held = block.join().expect("the audio thread");

            assert_eq!(old.map(|old| old.processor.0), Some(1));
            if held == Held::Ran(2) {
                assert!(reset.take(), "the reset asked after the new one ran");
            }
        });
    }

    /// A block that takes what the plugin sent races an activation that drops
    /// it. Whatever the interleaving, a block on the first processor takes
    /// both of the notes sent before, because the activation empties the
    /// inbox only once it holds the slot, and one on the new processor takes
    /// neither. Either way the inbox still hands over what is sent after.
    #[test]
    fn loom_an_activation_empties_the_inbox_while_no_block_takes_from_it() {
        loom::model(|| {
            let slot = Arc::new(AudioSlot::new(audio(1)));
            let inbox = std::sync::Arc::new(MidiInbox::default());
            let sender = MidiSender::new(&inbox, 1);
            let send_two = || {
                for key in [Key::C4, Key::A4] {
                    sender.send(NoteOn::new(key, 1.0));
                }
            };
            let take = |inbox: &MidiInbox| {
                let mut taken = 0;
                inbox.take(usize::MAX, |_| taken += 1);
                taken
            };
            send_two();
            let (audio_side, blocks) = (Arc::clone(&slot), std::sync::Arc::clone(&inbox));
            let block = loom::thread::spawn(move || {
                run_held(&audio_side, |audio: &mut Active<Built>| {
                    (audio.processor.0, take(&blocks))
                })
            });
            let reset = PendingReset::new();
            slot.hold().take();
            install(&slot, &reset, &inbox, audio(2).expect("built"), None);
            let held = block.join().expect("the audio thread");

            assert!(
                matches!(held, Held::Ran((1, 2) | (2, 0)) | Held::Idle),
                "{held:?}"
            );
            send_two();
            assert_eq!(take(&inbox), 2, "what is sent after the activation");
        });
    }
}
