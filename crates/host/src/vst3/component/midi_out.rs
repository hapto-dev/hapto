//! Writes what the plugin sent in a block to the host's output event list as
//! VST3's own events.
//!
//! - A note goes out as note events under the host's `noteId`, or under -1 if
//!   the plugin made it up, and its pressure as a poly pressure event.
//! - A note-on's attribute goes out right after it, and a note-off's right
//!   before it, while its note still sounds, as an integer note expression
//!   for a note with a host id. A note-on's pitch goes out as its tuning.
//! - A note's per-note controllers that the component lists as note
//!   expressions, VST3's six and those that the plugin declares, go out as
//!   expressions, for a note with a host id, with absolute pitch as the
//!   tuning from the note-on's pitch.
//! - Everything else goes out as MIDI 1.0 controllers, downgraded by the
//!   specification's Default Translation, and a system message as the legacy
//!   controller event under VST3's number for it.
//! - A SysEx message goes out whole, from room allocated for each group when
//!   the component is built, so two groups' SysEx messages may interleave.
//!
//! A note's pitch bend and management, a note's own message or attribute for
//! a note without a host id, the timing clock and a reset have no VST3 event,
//! so they are dropped, and counted for the exporter's tests. Each packet goes
//! out on its group's event bus. A packet on a bus that the host deactivated
//! is dropped and counted too, with a SysEx counted once, and so is a
//! groupless packet. The engine has already dropped any packet on a group
//! past the plugin's.
//!
//! A note's per-note controller that the component doesn't list is dropped and
//! counted too, because the component gives the host no title or default
//! value for its type.
//!
//! Open: VST3 sets ids -10000 to -1000 aside for a plugin's own notes, so a
//! note the plugin made up could go out under one, with its expressions, once
//! hosts are seen to keep them.

// A panic in audio-path code ends the host, so these lints reject indexing,
// unwrap, expect, panic and unchecked arithmetic. A provably safe site gives
// its reason in an `#[expect]`.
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

use ::vst3::ComRef;
use ::vst3::Steinberg::Vst::{
    ControllerNumbers_, DataEvent, Event as VstEvent, IEventList, IEventListTrait,
    LegacyMIDICCOutEvent, NoteExpressionIntValueEvent, NoteExpressionValueEvent, NoteOffEvent,
    NoteOnEvent, PolyPressureEvent,
};
use ::vst3::Steinberg::{int8, int32, kResultOk, uint8};
use hapto_ump::{
    Attribute, ChannelMessage, Downgrade, Event, MessageType, Midi1Message, Midi1Voice, Origin,
    SysExJoin, scale,
};

use super::super::events::{
    DATA, EXPRESSION, INT_EXPRESSION, LEGACY_CC_OUT, NOTE_OFF, NOTE_ON, POLY_PRESSURE, SYSEX, blank,
};
use super::Buses;
use super::attribute::{self, Edge};
use super::expression::Expression;
use super::midi::{Named, Notes, Place, SYSTEM, system_data};
use crate::engine::SYSEX_BYTES;
use crate::info::{NoteAddress, NoteController};

/// VST3's numbers for the MIDI 1.0 messages it carries as controllers.
const PRESSURE: uint8 = ControllerNumbers_::kAfterTouch as uint8;
const BEND: uint8 = ControllerNumbers_::kPitchBend as uint8;
const PROGRAM: uint8 = ControllerNumbers_::kCtrlProgramChange as uint8;

/// What the component keeps from block to block to send a plugin's MIDI.
pub(crate) struct Out {
    /// The notes the plugin sent under a host's id, with their key and
    /// tuning, so a tuning goes out from its note-on's pitch.
    notes: Notes,
    /// The SysEx message being joined on each group that the plugin sends,
    /// which can run across blocks.
    joining: Box<[SysExJoin]>,
    /// The block's whole SysEx messages, which the host can read until
    /// `process` returns, so they are cleared at the next block.
    block: Vec<u8>,
    /// How many messages VST3 had no event for, or the host refused, since
    /// `Out` was made. Only the exporter's tests read it.
    lost: u64,
}

impl Out {
    /// Allocates room for a plugin that sends `groups` groups of MIDI, or
    /// none for 0, with room for MIDI-CI's replies beside the plugin's own
    /// SysEx if `in_band`.
    pub(crate) fn new(groups: u8, in_band: bool) -> Self {
        let block = if groups > 0 {
            hapto_midi::BLOCK_SYSEX_BYTES.saturating_add(reply_bytes(in_band))
        } else {
            0
        };
        Out {
            notes: Notes::new(),
            joining: (0..groups)
                .map(|_| SysExJoin::with_room(SYSEX_BYTES))
                .collect(),
            block: Vec::with_capacity(block),
            lost: 0,
        }
    }

    /// Clears the notes and any SysEx message under way, as at an activation.
    pub(crate) fn clear(&mut self) {
        self.notes.clear();
        self.joining.iter_mut().for_each(SysExJoin::reset);
    }

    /// Returns how many messages VST3 had no event for, or the host refused,
    /// since `Out` was made.
    #[cfg(test)]
    pub(crate) fn lost(&self) -> u64 {
        self.lost
    }
}

/// Returns the bytes that a block's MIDI-CI replies take beside the plugin's
/// own SysEx when the plugin replies `in_band`, which only the test host lets
/// it do.
const fn reply_bytes(in_band: bool) -> usize {
    #[cfg(any(test, feature = "test-host"))]
    if in_band {
        return crate::engine::REPLY_BYTES;
    }
    let _ = in_band;
    0
}

impl std::fmt::Debug for Out {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Out")
            .field("lost", &self.lost)
            .finish_non_exhaustive()
    }
}

/// Writes `sent`, the plugin's packets from a block, to `events` in order,
/// each on the bus of its group if `buses` holds it, for a plugin that
/// declares the per-note controllers `declared`.
///
/// # Safety
///
/// `events` is alive until this call returns, as the SDK promises for the
/// output events `process` receives.
pub(super) unsafe fn write_events(
    events: ComRef<'_, IEventList>,
    sent: &[Event],
    buses: Buses,
    declared: &[NoteController],
    out: &mut Out,
) {
    out.block.clear();
    let add_on = |group: u8, mut event: VstEvent| {
        event.busIndex = int32::from(group);
        // SAFETY: the caller's contract. The host copies the event, and a
        // SysEx message's bytes stay in `out.block` until the next block.
        unsafe { events.addEvent(&mut event) == kResultOk }
    };
    let mut lost = 0_u64;
    for packet in sent {
        // A groupless packet has no VST3 event.
        let Some(group) = packet.message_type().has_group().then(|| packet.group()) else {
            lost = lost.saturating_add(1);
            continue;
        };
        // A packet on a bus that the host deactivated is dropped rather
        // than merged onto another, and a SysEx is counted once, at its
        // start.
        let join = out
            .joining
            .get_mut(usize::from(group))
            .filter(|_| buses.carry(group));
        let Some(join) = join else {
            let starts = packet.sysex7().is_none_or(|part| part.form.begins());
            lost = lost.saturating_add(u64::from(starts));
            continue;
        };
        let mut add = |event: VstEvent| add_on(group, event);
        // Every packet on a group goes through the group's join, so a
        // packet on a SysEx message's group ends it.
        let joined = join.push(packet);
        let mut dropped = joined.dropped;
        if packet.message_type() == MessageType::SYSEX7 {
            if let Some(whole) = joined.whole
                && !sysex(&mut out.block, whole.framed(), packet.offset, &mut add)
            {
                dropped = dropped.saturating_add(1);
            }
        } else {
            let not_sent = match native(packet, &mut out.notes, declared) {
                Some(Native::Event(event)) => u32::from(!add(event)),
                Some(Native::Attributed {
                    event,
                    expression,
                    edge,
                }) => in_order(event, expression, edge)
                    .into_iter()
                    .fold(0_u32, |lost, event| {
                        lost.saturating_add(event.map_or(1, |event| u32::from(!add(event))))
                    }),
                Some(Native::Lost) => 1,
                None => {
                    let mut refused = 0_u32;
                    let cannot = Downgrade::translate(packet, |midi1| {
                        let sent = match midi_1(&midi1) {
                            Some(event) => add(event),
                            None => false,
                        };
                        if !sent {
                            refused = refused.saturating_add(1);
                        }
                    });
                    cannot.saturating_add(refused)
                }
            };
            dropped = dropped.saturating_add(not_sent);
        }
        lost = lost.saturating_add(u64::from(dropped));
    }
    out.lost = out.lost.saturating_add(lost);
}

/// Returns the host's id for the packet's note, or -1 for none, as in VST3.
fn note_id(packet: &Event) -> int32 {
    match packet.origin {
        Origin::Note { id } => int32::try_from(id).unwrap_or(-1),
        _ => -1,
    }
}

/// What a MIDI 2.0 packet becomes in VST3's own events.
pub(in crate::vst3) enum Native {
    /// VST3's event for it.
    Event(VstEvent),
    /// A note-on or note-off on its `edge`, and the integer note expression
    /// that carries its attribute, or `None` if the note has no host id to
    /// put the attribute on. A note-on's attribute goes out after it, and a
    /// note-off's before it.
    Attributed {
        event: VstEvent,
        expression: Option<VstEvent>,
        edge: Edge,
    },
    /// Nothing, because VST3 has no event for it or no note to put it on.
    Lost,
}

/// Returns a note's `event` and the `expression` that carries its attribute
/// in the order that they go out on the note's `edge`: a note-on's attribute
/// after it, and a note-off's before it. An attribute that has no host id to
/// go on is `None`, which its reader counts as lost.
pub(in crate::vst3) fn in_order(
    event: VstEvent,
    expression: Option<VstEvent>,
    edge: Edge,
) -> [Option<VstEvent>; 2] {
    match edge {
        Edge::On => [Some(event), expression],
        Edge::Off => [expression, Some(event)],
    }
}

/// Converts a MIDI 2.0 note, a note's pressure or its own message to a VST3
/// event, or returns `None` for another packet, which goes out downgraded.
pub(in crate::vst3) fn native(
    packet: &Event,
    notes: &mut Notes,
    declared: &[NoteController],
) -> Option<Native> {
    let voice = packet.channel_voice()?;
    let (offset, group, channel, id) = (packet.offset, voice.group, voice.channel, note_id(packet));
    Some(match voice.message {
        ChannelMessage::NoteOn {
            note,
            velocity,
            attribute,
        } => {
            // A pitch goes out as the note-on's tuning, and another attribute
            // in an expression of its own.
            let (cents, attribute) = match attribute.semitones() {
                Some(pitch) => (((pitch - f64::from(note)) * 100.0) as f32, Attribute::NONE),
                None => (0.0, attribute),
            };
            if id >= 0 {
                notes.start(Named {
                    id,
                    place: Place {
                        group,
                        channel,
                        key: note,
                    },
                    cents,
                });
            }
            // A host that converts it to MIDI 1.0 rounds a velocity below
            // half a step to 0, a note-off, so the velocity goes out at least
            // at MIDI 1.0's lowest step, as the Default Translation does.
            let velocity = (scale::unit_of_16(velocity) as f32).max(1.0 / 127.0);
            let event = note_on(offset, channel, note, velocity, cents, id);
            attributed(event, offset, id, Edge::On, attribute)
        }
        ChannelMessage::NoteOff {
            note,
            velocity,
            attribute,
        } => {
            let cents = notes.find(group, id).map_or(0.0, |named| named.cents);
            let place = Place {
                group,
                channel,
                key: note,
            };
            notes.end(place, id);
            let velocity = scale::unit_of_16(velocity) as f32;
            let event = note_off(offset, channel, note, velocity, cents, id);
            attributed(event, offset, id, Edge::Off, attribute)
        }
        ChannelMessage::PolyPressure { note, value } => {
            let pressure = scale::unit_of_32(value) as f32;
            Native::Event(poly_pressure(offset, channel, note, pressure, id))
        }
        ChannelMessage::RegisteredPerNoteController { note, index, value } => {
            let address = NoteAddress::Registered(index);
            expressed(
                offset,
                expression(group, id, note, address, value, notes, declared),
            )
        }
        ChannelMessage::AssignablePerNoteController { note, index, value } => {
            let address = NoteAddress::Assignable(index);
            expressed(
                offset,
                expression(group, id, note, address, value, notes, declared),
            )
        }
        // VST3 has no event for a note's bend or management.
        ChannelMessage::PerNotePitchBend { .. } | ChannelMessage::PerNoteManagement { .. } => {
            Native::Lost
        }
        _ => return None,
    })
}

/// Returns a note's `event` at `offset` alone for no attribute, or with the
/// integer note expression that carries `attribute` on the note's `edge`,
/// for the note with host id `id`. An attribute for a note without a host id
/// is lost, because VST3 has no note to put it on.
fn attributed(event: VstEvent, offset: u32, id: int32, edge: Edge, attribute: Attribute) -> Native {
    let Some((type_id, value)) = attribute::encode(edge, attribute) else {
        return Native::Event(event);
    };
    let expression = (id >= 0).then(|| int_expression(offset, id, type_id, value));
    Native::Attributed {
        event,
        expression,
        edge,
    }
}

/// Returns an integer note expression of VST3's type `type_id` at `value`,
/// for the note with host id `id`.
fn int_expression(offset: u32, id: int32, type_id: u32, value: u64) -> VstEvent {
    let mut event = blank(offset, INT_EXPRESSION);
    event.__field0.noteExpressionIntValue = NoteExpressionIntValueEvent {
        typeId: type_id,
        noteId: id,
        value,
    };
    event
}

/// Returns a note-on with velocity from 0 to 1, tuning in cents from its
/// key, and the host's `id`, or -1 for none.
fn note_on(offset: u32, channel: u8, pitch: u8, velocity: f32, tuning: f32, id: int32) -> VstEvent {
    let mut event = blank(offset, NOTE_ON);
    event.__field0.noteOn = NoteOnEvent {
        channel: i16::from(channel),
        pitch: i16::from(pitch),
        tuning,
        velocity,
        length: 0,
        noteId: id,
    };
    event
}

/// Returns a note-off, with the arguments that [`note_on`] takes.
fn note_off(
    offset: u32,
    channel: u8,
    pitch: u8,
    velocity: f32,
    tuning: f32,
    id: int32,
) -> VstEvent {
    let mut event = blank(offset, NOTE_OFF);
    event.__field0.noteOff = NoteOffEvent {
        channel: i16::from(channel),
        pitch: i16::from(pitch),
        velocity,
        noteId: id,
        tuning,
    };
    event
}

/// Returns a poly pressure event, with `pressure` from 0 to 1.
fn poly_pressure(offset: u32, channel: u8, pitch: u8, pressure: f32, id: int32) -> VstEvent {
    let mut event = blank(offset, POLY_PRESSURE);
    event.__field0.polyPressure = PolyPressureEvent {
        channel: i16::from(channel),
        pitch: i16::from(pitch),
        pressure,
        noteId: id,
    };
    event
}

/// Returns a legacy controller output event under VST3's `number` for a
/// MIDI 1.0 controller or system message, with values masked to 7 bits.
fn legacy_cc(offset: u32, channel: u8, number: uint8, value: u8, value2: u8) -> VstEvent {
    let mut event = blank(offset, LEGACY_CC_OUT);
    event.__field0.midiCCOut = LegacyMIDICCOutEvent {
        controlNumber: number,
        channel: int8::try_from(channel).unwrap_or(0),
        value: int8::try_from(value & 0x7F).unwrap_or(0),
        value2: int8::try_from(value2 & 0x7F).unwrap_or(0),
    };
    event
}

/// Returns a note expression event at `offset` that carries `value`, or
/// [`Native::Lost`] for none.
fn expressed(offset: u32, value: Option<NoteExpressionValueEvent>) -> Native {
    let Some(value) = value else {
        return Native::Lost;
    };
    let mut event = blank(offset, EXPRESSION);
    event.__field0.noteExpressionValue = value;
    Native::Event(event)
}

/// Converts the per-note controller at `address` of the note with host id
/// `id` on `key` of `group` to its note expression, among VST3's six and the
/// controllers in `declared`, on any channel. Returns `None` if the note has
/// no host id or the controller is neither one of the six nor declared.
fn expression(
    group: u8,
    id: int32,
    key: u8,
    address: NoteAddress,
    value: u32,
    notes: &Notes,
    declared: &[NoteController],
) -> Option<NoteExpressionValueEvent> {
    if id < 0 {
        return None;
    }
    let expression = Expression::by_address(address, declared)?;
    let cents = notes.find(group, id).map_or(0.0, |named| named.cents);
    Some(NoteExpressionValueEvent {
        typeId: expression.id,
        noteId: id,
        value: expression.value(value, key, cents),
    })
}

/// Converts a packet from the downgrade to its VST3 event, or returns `None`
/// if VST3 has none.
///
/// MIDI 1.0 becomes note events and controllers, and a system message its
/// controller.
fn midi_1(packet: &Event) -> Option<VstEvent> {
    match packet.message_type() {
        MessageType::MIDI1 => midi_1_event(packet.offset, packet.midi1_voice()?),
        MessageType::SYSTEM => system_event(packet.offset, packet.words[0]),
        _ => None,
    }
}

/// Converts a system message, from its packet's first word, to the legacy
/// controller event under VST3's number for it.
///
/// Returns `None` for the timing clock, a reset and anything undefined,
/// which VST3 has no number for.
fn system_event(offset: u32, word: u32) -> Option<VstEvent> {
    let [_, status, first, second] = word.to_be_bytes();
    let &(_, number) = SYSTEM.iter().find(|(of, _)| *of == status)?;
    let [value, value2] = system_data(status, [first, second]);
    Some(legacy_cc(offset, 0, number, value, value2))
}

/// Converts a MIDI 1.0 message to its VST3 event, or returns `None` if VST3
/// doesn't carry it.
pub(in crate::vst3) fn midi_1_event(offset: u32, voice: Midi1Voice) -> Option<VstEvent> {
    let channel = voice.channel;
    let unit = |value: u8| f32::from(value) / 127.0;
    let cc =
        |number: uint8, value: u8, value2: u8| legacy_cc(offset, channel, number, value, value2);
    Some(match voice.message {
        // A MIDI 1.0 note-on at velocity 0 is a note-off.
        Midi1Message::NoteOn { note, velocity: 0 } => note_off(offset, channel, note, 0.0, 0.0, -1),
        Midi1Message::NoteOn { note, velocity } => {
            note_on(offset, channel, note, unit(velocity), 0.0, -1)
        }
        Midi1Message::NoteOff { note, velocity } => {
            note_off(offset, channel, note, unit(velocity), 0.0, -1)
        }
        Midi1Message::PolyPressure { note, value } => {
            poly_pressure(offset, channel, note, unit(value), -1)
        }
        Midi1Message::ControlChange { controller, value } => cc(controller, value, 0),
        Midi1Message::ChannelPressure { value } => cc(PRESSURE, value, 0),
        // VST3 takes the bend's low 7 bits first.
        Midi1Message::PitchBend { value } => cc(BEND, (value & 0x7F) as u8, (value >> 7) as u8),
        Midi1Message::ProgramChange { program } => cc(PROGRAM, program, 0),
        _ => return None,
    })
}

/// Sends a whole SysEx message, framed by F0 and F7, from the block's room,
/// and returns false if it doesn't fit or the host refuses it.
pub(in crate::vst3) fn sysex(
    block: &mut Vec<u8>,
    framed: &[u8],
    offset: u32,
    add: &mut impl FnMut(VstEvent) -> bool,
) -> bool {
    let start = block.len();
    if start.saturating_add(framed.len()) > block.capacity() {
        return false;
    }
    // The message fits, so this never allocates.
    block.extend_from_slice(framed);
    let whole = block.get(start..).unwrap_or(&[]);
    let mut event = blank(offset, DATA);
    event.__field0.data = DataEvent {
        size: u32::try_from(whole.len()).unwrap_or(0),
        r#type: SYSEX,
        bytes: whole.as_ptr(),
    };
    add(event)
}
