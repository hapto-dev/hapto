//! What a VST3 host makes of MIDI for a plugin, and of the events that the
//! plugin sends back, for
//! [`AudioSide::process_midi`](super::AudioSide::process_midi).
//!
//! VST3 has no MIDI messages of its own, so the test host translates each
//! block's packets as a host does, with the exporter's own conversions:
//!
//! - A note that a MIDI 2.0 source sent, and its pressure, become note events
//!   with the note's 16-bit velocity and its pitch attribute's tuning, as the
//!   exporter writes the plugin's own notes.
//! - A registered controller that a MIDI 2.0 source sent, and that the plugin
//!   declares in its info's `registered_controllers`, becomes a point on the
//!   parameter that it is tied to, which the exporter lists through
//!   `IMidiMapping2`. The point's value is the controller's 32 bits over
//!   their full scale. That is what a host that reads the list is expected to
//!   send, though no host has been checked. The test host builds this half of
//!   the list from the plugin's info rather than reading it from the plugin.
//!   A registered controller sent as MIDI 1.0 still goes through the
//!   controller proxies as an RPN, as one possible host sends it, while
//!   another host may turn it into the MIDI 2.0 controller and send it to
//!   the parameter. A MIDI 2.0 assignable controller still goes through the
//!   proxies as an NRPN, not to learn's pool.
//! - Everything else becomes MIDI 1.0 first, by the specification's Default
//!   Translation, so MIDI 1.0 reaches the plugin as a host that works in
//!   MIDI 1.0 sends it. Its notes, their pressure and a program change
//!   become events. A controller, channel pressure and the pitch bend become
//!   points on the proxy parameter that the plugin names for them through
//!   `IMidiMapping`, so an RPN or an NRPN reaches the plugin as the four
//!   controllers that carry it.
//! - A SysEx message becomes a data event.
//!
//! The plugin's events become packets again as the exporter reads a host's,
//! each on the group of its event bus, so its notes come back as MIDI 2.0
//! with their tuning, and its controllers, program changes and system
//! messages as MIDI 1.0.
//!
//! What the plugin doesn't get is dropped and counted. VST3 has no event for
//! a note's pitch bend. It puts a note's own controllers, and an attribute
//! other than its pitch, on the note's host id, so those of a note that
//! names none are dropped, and the note itself still plays. A controller that
//! the plugin maps to no proxy is dropped, and so is whatever finds no room
//! in the block. The test host sends on the plugin's first event bus alone,
//! so it drops a packet on another group, which VST3 carries on that group's
//! bus for a plugin that takes the group. A clock, a utility or a stream
//! message has no VST3 event either, but a host passes none of them on, so
//! they are dropped without being counted.

#[cfg(test)]
mod tests;

use ::vst3::ComRef;
use ::vst3::Steinberg::Vst::{Event as VstEvent, IEventList};
use hapto_params::host_id;
use hapto_ump::scale::unit_of_32;
use hapto_ump::{
    ChannelMessage, ChannelVoice, Downgrade, Event, EventList, MessageType, Midi1Message, Origin,
    SysExJoin,
};

use super::{EVENTS, POINTS, QUEUES};
use crate::engine::{Arrivals, SYSEX_BYTES};
use crate::info::{NoteController, RegisteredController};
use crate::vst3::component::Buses;
use crate::vst3::component::midi::{BEND, CONTROLLERS, Notes, PRESSURE, read_events};
use crate::vst3::component::midi_out::{Native, in_order, midi_1_event, native, sysex};

/// The channels that each have a proxy for each controller.
const CHANNELS: usize = 16;
/// The controllers that each channel has a proxy for, as VST3 numbers them.
const PER_CHANNEL: usize = CONTROLLERS as usize;

/// A point on a parameter in a block.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    id: u32,
    offset: i32,
    /// Its place among everything that the block read, so points at one
    /// frame keep the order that they came in.
    order: usize,
    value: f64,
}

/// What a VST3 host makes of each block's MIDI for the plugin, and of the
/// plugin's events. It is made on the main thread, and allocates nothing
/// after that.
pub(super) struct HostMidi {
    /// The per-note controllers that the plugin declares, which the
    /// conversions take.
    declared: &'static [NoteController],
    /// The plugin's event buses out, one for each of its groups.
    buses: Buses,
    /// Each channel's proxy for each controller, at `channel *
    /// PER_CHANNEL + controller`, as `IMidiMapping` named them.
    proxies: Vec<Option<u32>>,
    /// The bank, the index and the parameter's id of each registered
    /// controller that the plugin ties to a parameter, sorted. Every channel
    /// lists the same ones.
    registered: Vec<(u8, u8, u32)>,
    /// The notes that a source sent under a host id, which the conversion of
    /// a note keeps.
    notes: Notes,
    /// A SysEx message being joined, which can run across blocks.
    join: SysExJoin,
    /// The bytes of the block's SysEx messages, framed. Its data events point
    /// at them, so it never grows past its room.
    sysex: Vec<u8>,
    /// The block's events, each with its place among everything the block
    /// read.
    events: Vec<(VstEvent, usize)>,
    /// The block's points.
    points: Vec<Point>,
    /// The points' offsets and values, queue by queue.
    values: Vec<(i32, f64)>,
    /// Each queue's parameter, and where its points start and end in
    /// `values`.
    queues: Vec<(u32, usize, usize)>,
    /// How many events and points the block has read so far.
    order: usize,
    /// The plugin's events, read back into packets.
    sent: Arrivals,
    /// The notes that the plugin sent under a host id, for its expressions.
    sent_notes: Notes,
    /// How many packets reached the plugin in no form since the last look,
    /// and how many attributes were left off a note that played.
    dropped: u32,
}

impl HostMidi {
    /// Makes the translation for a plugin that takes `groups` groups of
    /// MIDI and declares the per-note controllers `declared`, and whose
    /// proxy for a channel's controller on its first event bus `proxy`
    /// returns, as a host asks `IMidiMapping`. Channels run from 0 to 15,
    /// and controllers from 0 to 129, as VST3 numbers them. `tied` holds
    /// the registered controllers that the plugin ties to its parameters, and
    /// `sent` is the most packets that the plugin sends in a block.
    ///
    /// Thread: main.
    pub(super) fn new(
        groups: u8,
        declared: &'static [NoteController],
        proxy: impl Fn(i16, i16) -> Option<u32>,
        tied: &[RegisteredController],
        sent: usize,
    ) -> HostMidi {
        let mut registered: Vec<(u8, u8, u32)> = tied
            .iter()
            .map(|tied| (tied.bank(), tied.index(), host_id(tied.key())))
            .collect();
        registered.sort_unstable();
        let mut proxies = Vec::with_capacity(CHANNELS * PER_CHANNEL);
        for channel in 0..CHANNELS {
            for controller in 0..PER_CHANNEL {
                let to_vst3 = |value: usize| i16::try_from(value).unwrap_or(i16::MAX);
                proxies.push(proxy(to_vst3(channel), to_vst3(controller)));
            }
        }
        HostMidi {
            declared,
            buses: Buses::of(groups),
            proxies,
            registered,
            notes: Notes::new(),
            join: SysExJoin::with_room(SYSEX_BYTES),
            sysex: Vec::with_capacity(hapto_midi::BLOCK_SYSEX_BYTES),
            events: Vec::with_capacity(EVENTS),
            points: Vec::with_capacity(POINTS),
            values: Vec::with_capacity(POINTS),
            queues: Vec::with_capacity(QUEUES),
            order: 0,
            sent: Arrivals::with_room_for_any(sent, groups),
            sent_notes: Notes::new(),
            dropped: 0,
        }
    }

    /// Reads one block: `changes`, each a parameter's id and its value at
    /// the block's start, then the packets of `midi`. Its events then come
    /// from [`events`](Self::events) and its queues from
    /// [`queues`](Self::queues).
    ///
    /// Thread: audio. Allocates nothing.
    pub(super) fn read(&mut self, midi: &[Event], changes: &[(u32, f64)]) {
        self.sysex.clear();
        self.events.clear();
        self.points.clear();
        self.order = 0;
        for &(id, value) in changes {
            self.point(id, 0, value);
        }
        for packet in midi {
            self.packet(packet);
        }
        // No two keys are equal, so an unstable sort, which allocates
        // nothing, keeps the order that they came in.
        self.events
            .sort_unstable_by_key(|&(event, order)| (event.sampleOffset, order));
        self.points
            .sort_unstable_by_key(|point| (point.id, point.offset, point.order));
        self.queue_points();
    }

    /// Returns the block's events, in frame order, and those at one frame in
    /// the order that they came in.
    pub(super) fn events(&self) -> impl Iterator<Item = VstEvent> {
        self.events.iter().map(|&(event, _)| event)
    }

    /// Returns a queue for each parameter that the block moves: its id and
    /// its points, as `(offset, 0..1)`, in frame order.
    pub(super) fn queues(&self) -> impl ExactSizeIterator<Item = (u32, &[(i32, f64)])> {
        self.queues
            .iter()
            .map(|&(id, start, end)| (id, self.values.get(start..end).unwrap_or_default()))
    }

    /// Reads `list`, the plugin's events from the block, into `out` as
    /// packets, as the exporter reads a host's events, and counts in `out`
    /// what found no room.
    ///
    /// Thread: audio. Allocates nothing.
    ///
    /// # Safety
    ///
    /// `list` and each of its data events' bytes are alive until this call
    /// returns.
    pub(super) unsafe fn read_sent(&mut self, list: ComRef<'_, IEventList>, out: &mut EventList) {
        let (buses, declared, notes) = (self.buses, self.declared, &mut self.sent_notes);
        // SAFETY: the caller's contract.
        self.sent.take(0, |midi| unsafe {
            read_events(list, buses, declared, Some(notes), midi);
        });
        for &packet in self.sent.packets() {
            out.push(packet);
        }
        out.add_dropped(self.sent.dropped());
    }

    /// Returns how many packets reached the plugin in no form since the last
    /// call, and starts the count again.
    pub(super) fn take_dropped(&mut self) -> u32 {
        std::mem::take(&mut self.dropped)
    }

    /// Reads one packet.
    fn packet(&mut self, packet: &Event) {
        let kind = packet.message_type();
        if kind.has_group() && packet.group() != 0 {
            // The test host sends on the first event bus alone. A SysEx is
            // counted once, at its start.
            let starts = packet.sysex7().is_none_or(|part| part.form.begins());
            self.count_dropped(u32::from(starts));
            return;
        }
        // Every packet goes through the join, so another message on the
        // SysEx message's group ends it.
        let joined = self.join.push(packet);
        self.dropped = self.dropped.saturating_add(joined.dropped);
        if kind == MessageType::SYSEX7 {
            if let Some(whole) = joined.whole {
                let room = self.events.len() < EVENTS;
                match room.then(|| data_event(&mut self.sysex, whole.framed(), packet.offset)) {
                    Some(Some(event)) => self.event(event),
                    _ => self.count_dropped(1),
                }
            }
            return;
        }
        if [
            MessageType::UTILITY,
            MessageType::SYSTEM,
            MessageType::STREAM,
        ]
        .contains(&kind)
        {
            return;
        }
        let sent_as_midi_1 = matches!(packet.origin, Origin::Midi1 | Origin::Midi1HighByte);
        if !sent_as_midi_1 {
            if self.registered_controller(packet) {
                return;
            }
            match native(packet, &mut self.notes, self.declared) {
                Some(Native::Event(event)) => {
                    self.event(event);
                    return;
                }
                Some(Native::Attributed {
                    event,
                    expression,
                    edge,
                }) => {
                    // An attribute whose note has no host id counts once,
                    // as the exporter counts it.
                    for event in in_order(event, expression, edge) {
                        match event {
                            Some(event) => self.event(event),
                            None => self.count_dropped(1),
                        }
                    }
                    return;
                }
                Some(Native::Lost) => {
                    self.count_dropped(1);
                    return;
                }
                None => {}
            }
        }
        let cannot = Downgrade::translate(packet, |midi_1| self.midi_1(&midi_1));
        self.count_dropped(cannot);
    }

    /// Moves the parameter that the plugin ties `packet`'s registered
    /// controller to, and returns whether `packet` is a MIDI 2.0 registered
    /// controller that the plugin ties to one.
    fn registered_controller(&mut self, packet: &Event) -> bool {
        if self.registered.is_empty() {
            return false;
        }
        let Some(ChannelVoice {
            message: ChannelMessage::RegisteredController { bank, index, value },
            ..
        }) = packet.channel_voice()
        else {
            return false;
        };
        let found = self
            .registered
            .binary_search_by_key(&(bank, index), |&(bank, index, _)| (bank, index));
        let Some(&(_, _, id)) = found.ok().and_then(|at| self.registered.get(at)) else {
            return false;
        };
        self.point(id, packet.offset, unit_of_32(value));
        true
    }

    /// Reads a MIDI 1.0 packet, which the Default Translation made.
    fn midi_1(&mut self, packet: &Event) {
        let Some(voice) = packet.midi1_voice() else {
            return;
        };
        let (channel, offset) = (voice.channel, packet.offset);
        let seven = |value: u8| f64::from(value) / 127.0;
        match voice.message {
            Midi1Message::ControlChange { controller, value } => {
                self.controller(channel, controller, offset, seven(value));
            }
            Midi1Message::ChannelPressure { value } => {
                self.controller(channel, PRESSURE, offset, seven(value));
            }
            Midi1Message::PitchBend { value } => {
                let value = f64::from(value) / 16383.0;
                self.controller(channel, BEND, offset, value);
            }
            // Notes, their pressure and a program change.
            _ => match midi_1_event(offset, voice) {
                Some(event) => self.event(event),
                None => self.count_dropped(1),
            },
        }
    }

    /// Moves the proxy of `channel`'s `controller` to `value` at `offset`,
    /// or counts the packet as dropped for a plugin with no such proxy.
    fn controller(&mut self, channel: u8, controller: u8, offset: u32, value: f64) {
        let index = usize::from(channel) * PER_CHANNEL + usize::from(controller);
        match self.proxies.get(index).copied().flatten() {
            Some(proxy) => self.point(proxy, offset, value),
            None => self.count_dropped(1),
        }
    }

    fn event(&mut self, event: VstEvent) {
        if self.events.len() < EVENTS {
            self.events.push((event, self.order));
            self.order += 1;
        } else {
            self.count_dropped(1);
        }
    }

    fn point(&mut self, id: u32, offset: u32, value: f64) {
        if self.points.len() < POINTS {
            self.points.push(Point {
                id,
                offset: i32::try_from(offset).unwrap_or(i32::MAX),
                order: self.order,
                value: value.clamp(0.0, 1.0),
            });
            self.order += 1;
        } else {
            self.count_dropped(1);
        }
    }

    /// Groups the sorted points into a queue for each parameter, and drops
    /// and counts the points of the parameters past [`QUEUES`].
    fn queue_points(&mut self) {
        self.values.clear();
        self.queues.clear();
        for point in &self.points {
            let same = self.queues.last().is_some_and(|&(id, ..)| id == point.id);
            if !same {
                if self.queues.len() == QUEUES {
                    self.dropped = self.dropped.saturating_add(1);
                    continue;
                }
                let at = self.values.len();
                self.queues.push((point.id, at, at));
            }
            self.values.push((point.offset, point.value));
            if let Some(queue) = self.queues.last_mut() {
                queue.2 = self.values.len();
            }
        }
    }

    fn count_dropped(&mut self, count: u32) {
        self.dropped = self.dropped.saturating_add(count);
    }
}

/// Copies a whole SysEx message, `framed` by F0 and F7, into `room`, and
/// returns a data event at `offset` that points at the copy, or `None` if
/// the message doesn't fit.
fn data_event(room: &mut Vec<u8>, framed: &[u8], offset: u32) -> Option<VstEvent> {
    let mut made = None;
    sysex(room, framed, offset, &mut |event| {
        made = Some(event);
        true
    });
    made
}

impl std::fmt::Debug for HostMidi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostMidi")
            .field("dropped", &self.dropped)
            .finish_non_exhaustive()
    }
}
