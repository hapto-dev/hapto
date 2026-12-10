//! What the dev host makes of MIDI for a plugin in VST3, as a VST3 host
//! does, since VST3 carries no MIDI as such, and what it makes of the events
//! that the plugin sends.
//!
//! In, each block's packets become:
//!
//! - a note's start and end, and its pressure, as events on the event bus,
//!   with MIDI 2.0's 16-bit velocity and a pitch attribute's tuning kept;
//! - a controller, channel pressure and the pitch bend as a point on the
//!   proxy that the plugin names for them through `IMidiMapping`, at the
//!   packet's frame;
//! - a program change as an event, as a host built on JUCE sends one;
//! - a SysEx message, joined from its packets, as a data event.
//!
//! Out, a note's start and end and its pressure become MIDI 2.0 packets, so
//! nothing of them is lost, and a controller, which VST3 carries as MIDI 1.0
//! data, a MIDI 1.0 packet. A SysEx message becomes SysEx7 packets. All go
//! on group 1, where the dev host's inputs and outputs are.
//!
//! The rest has no VST3 form here and is counted as dropped: MIDI 2.0's
//! registered, assignable and per-note controllers, per-note pitch bend and
//! management, and a note expression that the plugin sends. A block carries
//! at most [`ROOM`] events and [`ROOM`] points, and drops and counts the
//! rest.

#[cfg(test)]
mod tests;

use hapto_host::Event;
use hapto_host::vst3::BusEvent;
use hapto_ump::{
    Attribute, ChannelMessage, ChannelVoice, MessageType, Midi1Message, Midi1Voice, SysEx7,
    SysExJoin,
};

/// The most events, and the most proxy points, that one block carries to the
/// plugin.
pub(crate) const ROOM: usize = 256;

/// VST3's numbers for the controllers past MIDI 1.0's 128: channel pressure
/// and the pitch bend.
const CHANNEL_PRESSURE: u8 = 128;
const PITCH_BEND: u8 = 129;
/// VST3's number for a program change in a legacy controller event.
const PROGRAM_CHANGE: u8 = 130;
/// The controllers that each channel has a proxy for.
const CONTROLLERS: usize = 130;

/// The most SysEx bytes that one block carries to the plugin, framed.
const SYSEX_ROOM: usize = 4096;

/// The host id that each note carries, which is none, so the plugin matches
/// a note by its key.
const NO_ID: i32 = -1;

/// What fills the unused places of a block's events.
const FILLER: BusEvent<'static> = BusEvent::NoteOff {
    offset: 0,
    channel: 0,
    pitch: 0,
    velocity: 0.0,
    id: NO_ID,
};

/// One event of a block, before the SysEx bytes it names are lent out.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Piece {
    /// An event with no bytes of its own.
    Event(BusEvent<'static>),
    /// A SysEx message, with its frame and where its bytes are in the
    /// block's.
    SysEx {
        offset: i32,
        start: usize,
        end: usize,
    },
}

impl Piece {
    fn offset(&self) -> i32 {
        match *self {
            Piece::Event(event) => offset_of(&event),
            Piece::SysEx { offset, .. } => offset,
        }
    }
}

/// The frame of `event`.
fn offset_of(event: &BusEvent<'_>) -> i32 {
    match *event {
        BusEvent::NoteOn { offset, .. }
        | BusEvent::NoteOff { offset, .. }
        | BusEvent::Pressure { offset, .. }
        | BusEvent::Expression { offset, .. }
        | BusEvent::SysEx { offset, .. }
        | BusEvent::Controller { offset, .. } => offset,
    }
}

/// The MIDI of each block, as a VST3 host hands it to the plugin. It is made
/// on the main thread, and allocates nothing after that.
#[derive(Debug)]
pub(crate) struct ToVst3 {
    /// The proxy of each channel's controller, at `channel * 130 +
    /// controller`.
    proxies: Vec<Option<u32>>,
    join: SysExJoin,
    /// The bytes of the block's SysEx messages, framed.
    sysex: Vec<u8>,
    /// The block's events, each with its place among the block's packets.
    pieces: Vec<(Piece, usize)>,
    /// The block's points, each with a parameter, a frame, its place and a
    /// value.
    points: Vec<(u32, i32, usize, f64)>,
    /// The points as each queue lends them, in the points' order.
    values: Vec<(i32, f64)>,
    /// How many packets had no VST3 form or no room, since the last look.
    dropped: u64,
}

impl ToVst3 {
    /// Makes the translation for a plugin whose proxy for a channel's
    /// controller `proxy` returns, as a host asks `IMidiMapping`. Channels
    /// are 0 to 15, and controllers 0 to 129, as VST3 numbers them.
    ///
    /// Thread: main.
    pub(crate) fn new(proxy: impl Fn(u8, u8) -> Option<u32>) -> ToVst3 {
        let mut proxies = Vec::with_capacity(16 * CONTROLLERS);
        for channel in 0..16 {
            for controller in 0..CONTROLLERS {
                proxies.push(proxy(channel, u8::try_from(controller).unwrap_or(u8::MAX)));
            }
        }
        ToVst3 {
            proxies,
            join: SysExJoin::with_room(SYSEX_ROOM - 2),
            sysex: Vec::with_capacity(SYSEX_ROOM),
            pieces: Vec::with_capacity(ROOM),
            points: Vec::with_capacity(ROOM),
            values: Vec::with_capacity(ROOM),
            dropped: 0,
        }
    }

    /// Reads one block's `midi`, and calls `play` with its events, in frame
    /// order, and a queue for each parameter that moves. The queues hold
    /// each of `changes`, a parameter's id and value, at the block's start,
    /// then each proxy's points in frame order. Packets at one frame keep
    /// their order.
    ///
    /// Thread: audio. Allocates nothing.
    pub(crate) fn block<R>(
        &mut self,
        midi: &[Event],
        changes: &[(u32, f64)],
        play: impl FnOnce(&[BusEvent<'_>], &[(u32, &[(i32, f64)])]) -> R,
    ) -> R {
        self.sysex.clear();
        self.pieces.clear();
        self.points.clear();
        for (place, &(id, value)) in changes.iter().enumerate() {
            self.point(id, 0, place, value);
        }
        for (place, event) in midi.iter().enumerate() {
            self.read(event, changes.len() + place);
        }
        self.pieces
            .sort_unstable_by_key(|&(piece, place)| (piece.offset(), place));
        self.points
            .sort_unstable_by_key(|&(id, offset, place, _)| (id, offset, place));
        self.values.clear();
        self.values.extend(
            self.points
                .iter()
                .map(|&(_, offset, _, value)| (offset, value)),
        );
        let mut events = [FILLER; ROOM];
        for (slot, &(piece, _)) in events.iter_mut().zip(&self.pieces) {
            *slot = match piece {
                Piece::Event(event) => event,
                Piece::SysEx { offset, start, end } => BusEvent::SysEx {
                    offset,
                    bytes: self.sysex.get(start..end).unwrap_or_default(),
                },
            };
        }
        let mut queues: [(u32, &[(i32, f64)]); ROOM] = [(0, &[]); ROOM];
        let mut count = 0;
        let mut start = 0;
        for (index, &(id, ..)) in self.points.iter().enumerate() {
            let last = self.points.get(index + 1).is_none_or(|next| next.0 != id);
            if last && let Some(slot) = queues.get_mut(count) {
                *slot = (id, self.values.get(start..=index).unwrap_or_default());
                count += 1;
                start = index + 1;
            }
        }
        let events = events.get(..self.pieces.len()).unwrap_or_default();
        play(events, queues.get(..count).unwrap_or_default())
    }

    /// Returns how many packets had no VST3 form or no room since the last
    /// call, and starts the count again.
    pub(crate) fn take_dropped(&mut self) -> u64 {
        std::mem::take(&mut self.dropped)
    }

    /// Reads one packet, the block's `place`-th.
    fn read(&mut self, event: &Event, place: usize) {
        let joined = self.join.push(event);
        self.dropped += u64::from(joined.dropped);
        if let Some(message) = joined.whole {
            let framed = message.framed();
            let start = self.sysex.len();
            if start + framed.len() <= self.sysex.capacity() && self.pieces.len() < ROOM {
                self.sysex.extend_from_slice(framed);
                let offset = frame(event);
                let end = self.sysex.len();
                self.pieces
                    .push((Piece::SysEx { offset, start, end }, place));
            } else {
                self.dropped += 1;
            }
            return;
        }
        if event.sysex7().is_some() {
            // A part of a SysEx message under way.
            return;
        }
        let offset = frame(event);
        if let Some(voice) = Midi1Voice::decode(event.words) {
            self.midi1(voice, offset, place);
        } else if let Some(voice) = ChannelVoice::decode(event.words) {
            self.midi2(voice, offset, place);
        } else if ![MessageType::UTILITY, MessageType::SYSTEM]
            .contains(&MessageType::of(event.words[0]))
        {
            // A clock, a start or a utility message is no VST3 event either,
            // and a host passes none on, so only the rest count.
            self.dropped += 1;
        }
    }

    fn midi1(&mut self, voice: Midi1Voice, offset: i32, place: usize) {
        let channel = voice.channel;
        let seven = |value: u8| f32::from(value) / 127.0;
        match voice.message {
            Midi1Message::NoteOn { note, velocity } if velocity > 0 => {
                self.note_on(offset, channel, note, seven(velocity), 0.0, place);
            }
            Midi1Message::NoteOn { note, .. } => self.note_off(offset, channel, note, 0.0, place),
            Midi1Message::NoteOff { note, velocity } => {
                self.note_off(offset, channel, note, seven(velocity), place);
            }
            Midi1Message::PolyPressure { note, value } => {
                self.event(
                    BusEvent::Pressure {
                        offset,
                        channel: i16::from(channel),
                        pitch: i16::from(note),
                        pressure: seven(value),
                        id: NO_ID,
                    },
                    place,
                );
            }
            Midi1Message::ControlChange { controller, value } => {
                self.controller(channel, controller, offset, place, f64::from(value) / 127.0);
            }
            Midi1Message::ChannelPressure { value } => {
                let value = f64::from(value) / 127.0;
                self.controller(channel, CHANNEL_PRESSURE, offset, place, value);
            }
            Midi1Message::PitchBend { value } => {
                let value = f64::from(value) / 16383.0;
                self.controller(channel, PITCH_BEND, offset, place, value);
            }
            Midi1Message::ProgramChange { program } => {
                self.program(offset, channel, program, place)
            }
            _ => self.dropped += 1,
        }
    }

    fn midi2(&mut self, voice: ChannelVoice, offset: i32, place: usize) {
        let channel = voice.channel;
        let wide = |value: u32| f64::from(value) / f64::from(u32::MAX);
        let velocity = |value: u16| f32::from(value) / f32::from(u16::MAX);
        match voice.message {
            ChannelMessage::NoteOn {
                note,
                velocity: on,
                attribute,
            } => {
                // In cents from the key, as VST3's tuning takes it.
                let tuning = attribute
                    .semitones()
                    .map_or(0.0, |semitones| (semitones - f64::from(note)) * 100.0);
                self.note_on(offset, channel, note, velocity(on), tuning as f32, place);
            }
            ChannelMessage::NoteOff {
                note,
                velocity: off,
                ..
            } => self.note_off(offset, channel, note, velocity(off), place),
            ChannelMessage::PolyPressure { note, value } => {
                self.event(
                    BusEvent::Pressure {
                        offset,
                        channel: i16::from(channel),
                        pitch: i16::from(note),
                        pressure: wide(value) as f32,
                        id: NO_ID,
                    },
                    place,
                );
            }
            ChannelMessage::ControlChange { controller, value } => {
                self.controller(channel, controller, offset, place, wide(value));
            }
            ChannelMessage::ChannelPressure { value } => {
                self.controller(channel, CHANNEL_PRESSURE, offset, place, wide(value));
            }
            ChannelMessage::PitchBend { value } => {
                self.controller(channel, PITCH_BEND, offset, place, wide(value));
            }
            ChannelMessage::ProgramChange { program, .. } => {
                self.program(offset, channel, program, place);
            }
            _ => self.dropped += 1,
        }
    }

    fn note_on(
        &mut self,
        offset: i32,
        channel: u8,
        note: u8,
        velocity: f32,
        tuning: f32,
        place: usize,
    ) {
        let event = BusEvent::NoteOn {
            offset,
            channel: i16::from(channel),
            pitch: i16::from(note),
            velocity,
            tuning,
            id: NO_ID,
        };
        self.event(event, place);
    }

    fn note_off(&mut self, offset: i32, channel: u8, note: u8, velocity: f32, place: usize) {
        let event = BusEvent::NoteOff {
            offset,
            channel: i16::from(channel),
            pitch: i16::from(note),
            velocity,
            id: NO_ID,
        };
        self.event(event, place);
    }

    fn program(&mut self, offset: i32, channel: u8, program: u8, place: usize) {
        let event = BusEvent::Controller {
            offset,
            channel: i16::from(channel),
            controller: PROGRAM_CHANGE,
            value: i8::try_from(program).unwrap_or(i8::MAX),
            value2: 0,
        };
        self.event(event, place);
    }

    fn event(&mut self, event: BusEvent<'static>, place: usize) {
        if self.pieces.len() < ROOM {
            self.pieces.push((Piece::Event(event), place));
        } else {
            self.dropped += 1;
        }
    }

    /// Moves the proxy of `channel`'s `controller` to `value` at `offset`,
    /// or counts the packet as dropped for a plugin with no such proxy.
    fn controller(&mut self, channel: u8, controller: u8, offset: i32, place: usize, value: f64) {
        let index = usize::from(channel) * CONTROLLERS + usize::from(controller);
        match self.proxies.get(index).copied().flatten() {
            Some(proxy) => self.point(proxy, offset, place, value),
            None => self.dropped += 1,
        }
    }

    fn point(&mut self, id: u32, offset: i32, place: usize, value: f64) {
        if self.points.len() < ROOM {
            self.points.push((id, offset, place, value.clamp(0.0, 1.0)));
        } else {
            self.dropped += 1;
        }
    }
}

/// The frame of `event` in its block, as VST3 counts it.
fn frame(event: &Event) -> i32 {
    i32::try_from(event.offset).unwrap_or(i32::MAX)
}

/// Hands `send` the packets that `event`, which the plugin sent, becomes,
/// on group 1. Returns `false` for an event that MIDI has no message for,
/// which sends nothing.
///
/// Thread: audio. Allocates nothing.
pub(crate) fn from_vst3(event: BusEvent<'_>, mut send: impl FnMut(Event)) -> bool {
    match event {
        BusEvent::NoteOn {
            offset,
            channel,
            pitch,
            velocity,
            ..
        } => send(midi2_out(
            offset,
            channel,
            ChannelMessage::NoteOn {
                note: seven_bits(pitch),
                velocity: sixteen_bits(velocity),
                attribute: Attribute::NONE,
            },
        )),
        BusEvent::NoteOff {
            offset,
            channel,
            pitch,
            velocity,
            ..
        } => send(midi2_out(
            offset,
            channel,
            ChannelMessage::NoteOff {
                note: seven_bits(pitch),
                velocity: sixteen_bits(velocity),
                attribute: Attribute::NONE,
            },
        )),
        BusEvent::Pressure {
            offset,
            channel,
            pitch,
            pressure,
            ..
        } => {
            let wide = f64::from(pressure.clamp(0.0, 1.0)) * f64::from(u32::MAX);
            let message = ChannelMessage::PolyPressure {
                note: seven_bits(pitch),
                value: wide.round() as u32,
            };
            send(midi2_out(offset, channel, message));
        }
        BusEvent::Controller {
            offset,
            channel,
            controller,
            value,
            value2,
        } => {
            let seven = |value: i8| u8::try_from(value).unwrap_or(0) & 0x7F;
            let message = match controller {
                CHANNEL_PRESSURE => Midi1Message::ChannelPressure {
                    value: seven(value),
                },
                PITCH_BEND => Midi1Message::PitchBend {
                    value: u16::from(seven(value)) | u16::from(seven(value2)) << 7,
                },
                PROGRAM_CHANGE => Midi1Message::ProgramChange {
                    program: seven(value),
                },
                controller if controller < 128 => Midi1Message::ControlChange {
                    controller,
                    value: seven(value),
                },
                _ => return false,
            };
            let voice = Midi1Voice {
                group: 0,
                channel: four_bits(channel),
                message,
            };
            send(voice.event(frame_of(offset)));
        }
        BusEvent::SysEx { offset, bytes } => {
            let data = bytes.strip_prefix(&[0xF0]).unwrap_or(bytes);
            let data = data.strip_suffix(&[0xF7]).unwrap_or(data);
            SysEx7::packets(0, data, |words| send(Event::new(frame_of(offset), words)));
        }
        BusEvent::Expression { .. } => return false,
    }
    true
}

/// A MIDI 2.0 packet of `message` on group 1, on `channel` as VST3 numbers
/// it, at `offset`.
fn midi2_out(offset: i32, channel: i16, message: ChannelMessage) -> Event {
    let voice = ChannelVoice {
        group: 0,
        channel: four_bits(channel),
        message,
    };
    voice.event(frame_of(offset))
}

/// The frame of a VST3 offset, which is never below 0.
fn frame_of(offset: i32) -> u32 {
    u32::try_from(offset).unwrap_or(0)
}

/// A VST3 value of 0 to 15, such as a channel.
fn four_bits(value: i16) -> u8 {
    u8::try_from(value).unwrap_or(0) & 0x0F
}

/// A VST3 value of 0 to 127, such as a key.
fn seven_bits(value: i16) -> u8 {
    u8::try_from(value).unwrap_or(0) & 0x7F
}

/// A VST3 value of 0 to 1 as a 16-bit value, such as a velocity.
fn sixteen_bits(value: f32) -> u16 {
    (value.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16
}
