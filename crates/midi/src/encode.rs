//! Encodes a block's outgoing messages as MIDI 2.0 packets.

use hapto_ump::scale::{self, extend_14_to_32};
use hapto_ump::{Bank, ChannelMessage, ChannelVoice, SysEx7};

use crate::message::Message;
use crate::values::{Centred, Key, Pitch, held};

/// The velocity of a sender that has none, MIDI 1.0's 64 upgraded, which a
/// velocity of NaN goes out as.
const NO_VELOCITY: u16 = 0x8000;

/// Calls `send` with each of `message`'s MIDI 2.0 packets.
///
/// Most messages take one, and a SysEx takes one for each six bytes.
pub(crate) fn encode(message: &Message<'_>, mut send: impl FnMut([u32; 4])) {
    let group = message.group().wire();
    if let Message::SysEx { data, .. } = *message {
        SysEx7::packets(group, data, send);
        return;
    }
    let (Some(channel), Some(voice)) = (
        message.channel(),
        note_message(message).or_else(|| channel_message(message)),
    ) else {
        return;
    };
    let voice = ChannelVoice {
        group,
        channel: channel.wire(),
        message: voice,
    };
    send(voice.words());
}

/// Returns a note's message in MIDI 2.0, or `None` for a channel's.
fn note_message(message: &Message<'_>) -> Option<ChannelMessage> {
    Some(match *message {
        Message::NoteOn(on) => ChannelMessage::NoteOn {
            note: on.key.wire(),
            velocity: velocity(on.velocity),
            attribute: on.attribute,
        },
        Message::NoteOff(off) => ChannelMessage::NoteOff {
            note: off.key.wire(),
            velocity: velocity(off.velocity),
            attribute: off.attribute,
        },
        Message::NotePitch { note, pitch } => ChannelMessage::RegisteredPerNoteController {
            note: note.key.wire(),
            index: ChannelMessage::PER_NOTE_PITCH,
            value: pitch_7_25(pitch, note.key),
        },
        Message::NoteBend { note, value } => ChannelMessage::PerNotePitchBend {
            note: note.key.wire(),
            value: centred(value),
        },
        Message::NotePressure { note, value } => ChannelMessage::PolyPressure {
            note: note.key.wire(),
            value: bits(value),
        },
        Message::NoteControl {
            note,
            controller,
            value,
        } => ChannelMessage::RegisteredPerNoteController {
            note: note.key.wire(),
            index: controller,
            value: bits(value),
        },
        Message::NoteAssignable { note, index, value } => {
            ChannelMessage::AssignablePerNoteController {
                note: note.key.wire(),
                index,
                value: bits(value),
            }
        }
        Message::NoteManagement {
            note,
            detach,
            reset,
        } => ChannelMessage::PerNoteManagement {
            note: note.key.wire(),
            detach,
            reset,
        },
        _ => return None,
    })
}

/// Returns a channel's message in MIDI 2.0, or `None` for a note's or a
/// SysEx.
fn channel_message(message: &Message<'_>) -> Option<ChannelMessage> {
    Some(match *message {
        Message::Bend { value, .. } => ChannelMessage::PitchBend {
            value: centred(value),
        },
        Message::BendRange { semitones, .. } => ChannelMessage::RegisteredController {
            bank: 0,
            index: 0,
            value: bend_range(semitones),
        },
        Message::Pressure { value, .. } => ChannelMessage::ChannelPressure { value: bits(value) },
        Message::Control {
            controller, value, ..
        } => ChannelMessage::ControlChange {
            controller,
            value: bits(value),
        },
        Message::Registered {
            bank, index, value, ..
        } => ChannelMessage::RegisteredController {
            bank,
            index,
            value: registered(bank, index, value),
        },
        Message::Assignable {
            bank, index, value, ..
        } => ChannelMessage::AssignableController {
            bank,
            index,
            value: bits(value),
        },
        Message::Program { program, bank, .. } => ChannelMessage::ProgramChange {
            program: program.wire(),
            bank: bank.map(|bank| Bank {
                msb: ((bank >> 7) & 0x7F) as u8,
                lsb: (bank & 0x7F) as u8,
            }),
        },
        _ => return None,
    })
}

/// Returns a value from 0 to 1 as 32 bits, clamped.
fn bits(value: f32) -> u32 {
    scale::unit_to_32(f64::from(value))
}

/// Returns a registered controller's value from 0 to 1 as 32 bits, clamped.
///
/// Controllers 2 to 7, such as the coarse tuning, hold a number in their top 7
/// bits, so 1 of 128 is 2^25 there. On [`bits`]' scale, whose 1 is 2^32 - 1, a
/// number above 64 would come out just below itself.
fn registered(bank: u8, index: u8, value: f32) -> u32 {
    match (bank, index) {
        (0, 2..=7) => (f64::from(value) * 4_294_967_296.0) as u32,
        _ => bits(value),
    }
}

/// Returns a value from 0 to 1 as 16 bits, clamped.
fn sixteen(value: f32) -> u16 {
    scale::unit_to_16(f64::from(value))
}

/// Returns a velocity from 0 to 1 as 16 bits, clamped, or [`NO_VELOCITY`]
/// for NaN.
fn velocity(value: f32) -> u16 {
    if value.is_nan() {
        NO_VELOCITY
    } else {
        sixteen(value)
    }
}

/// Returns a centred value as MIDI 2.0's 32 bits, with its centre at
/// `0x8000_0000`.
fn centred(value: Centred) -> u32 {
    const CENTRE: f64 = 2_147_483_648.0;
    let value = f64::from(value.get());
    let bits = if value >= 0.0 {
        CENTRE + value * (f64::from(u32::MAX) - CENTRE)
    } else {
        CENTRE + value * CENTRE
    };
    bits.round() as u32
}

/// Returns a pitch as MIDI 2.0's 7.25 fixed-point value, or `key`'s own
/// for NaN.
fn pitch_7_25(pitch: Pitch, key: Key) -> u32 {
    let semitones = pitch.semitones();
    let semitones = if semitones.is_nan() {
        f32::from(key.wire())
    } else {
        semitones
    };
    scale::pitch_7_25(f64::from(semitones))
}

/// Returns a bend range as registered parameter 0's value, in semitones and
/// cents as MIDI 1.0 sends them, scaled up by zero extension as the
/// specification scales registered parameters 0 to 31.
fn bend_range(semitones: f32) -> u32 {
    // Rounds to whole cents, so 1.999 carries to 2 semitones, and NaN gives 0.
    let cents = (held(semitones, 0.0, 127.99, 0.0) * 100.0).round() as u16;
    let (whole, cents) = (
        cents.checked_div(100).unwrap_or(0),
        cents.checked_rem(100).unwrap_or(0),
    );
    extend_14_to_32(whole << 7 | cents)
}
