//! What a port turned on and has not turned off: its notes and its damper
//! and sostenuto pedals, so that a close or a loss can end them.

// An input's table is read on the audio thread, where a panic ends the
// app's audio, so indexing, unwrap, expect, panic and unchecked arithmetic
// are denied. A provably safe site gives its reason in an `#[expect]`.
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

use hapto_ump::{ChannelMessage, Event, Midi1Message, Midi1Voice};

/// The damper pedal's controller (64).
const DAMPER: u8 = 64;
/// The sostenuto pedal's controller (66).
const SOSTENUTO: u8 = 66;
/// The release velocity of a note-off that the table sends, the value MIDI
/// 1.0 gives a note-off from a device that has no release velocity.
const RELEASE: u8 = 64;

/// The notes and pedals that a port holds down, for 16 channels by 128 keys.
///
/// It reads what a port's device sent, or what an output sent its device,
/// and lists the MIDI 1.0 messages that end all of it. A port has one set of
/// channels, as a MIDI 1.0 device has no groups, so every group's channel
/// voice messages count on their channel.
///
/// Only a note-off or a note-on at velocity 0 turns a note off here, and only
/// a pedal's own controller below its half way lifts it. A message that ends
/// notes for a whole channel, such as All Notes Off, leaves the table as it
/// is, because a plugin or a device may ignore it.
///
/// It allocates nothing once made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    /// For each channel, a bit for each key whose note is on.
    notes: [u128; 16],
    /// A bit for each channel whose damper is down.
    damper: u16,
    /// A bit for each channel whose sostenuto is down.
    sostenuto: u16,
}

impl Held {
    /// Returns a table with nothing held.
    pub(crate) const fn new() -> Held {
        Held {
            notes: [0; 16],
            damper: 0,
            sostenuto: 0,
        }
    }

    /// Reads one packet, a MIDI 1.0 or MIDI 2.0 channel voice message, and
    /// ignores any other.
    ///
    /// Thread: any. Allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn read(&mut self, words: [u32; 4]) {
        let event = Event::new(0, words);
        if let Some(Midi1Voice {
            channel, message, ..
        }) = event.midi1_voice()
        {
            match message {
                Midi1Message::NoteOn { note, velocity } => self.note(channel, note, velocity > 0),
                Midi1Message::NoteOff { note, .. } => self.note(channel, note, false),
                Midi1Message::ControlChange { controller, value } => {
                    self.pedal(channel, controller, value >= 64);
                }
                _ => {}
            }
        } else if let Some(voice) = event.channel_voice() {
            match voice.message {
                // A MIDI 2.0 note-on at velocity 0 still starts a note.
                ChannelMessage::NoteOn { note, .. } => self.note(voice.channel, note, true),
                ChannelMessage::NoteOff { note, .. } => self.note(voice.channel, note, false),
                ChannelMessage::ControlChange { controller, value } => {
                    self.pedal(voice.channel, controller, value >= 0x8000_0000);
                }
                _ => {}
            }
        }
    }

    fn note(&mut self, channel: u8, note: u8, on: bool) {
        let Some(keys) = self.notes.get_mut(usize::from(channel)) else {
            return;
        };
        let key = 1_u128.checked_shl(u32::from(note)).unwrap_or(0);
        if on {
            *keys |= key;
        } else {
            *keys &= !key;
        }
    }

    fn pedal(&mut self, channel: u8, controller: u8, down: bool) {
        let pedals = match controller {
            DAMPER => &mut self.damper,
            SOSTENUTO => &mut self.sostenuto,
            _ => return,
        };
        if down {
            *pedals |= bit(channel);
        } else {
            *pedals &= !bit(channel);
        }
    }

    /// Calls `send` with each MIDI 1.0 message, on group 1, that ends what
    /// is held, `most` messages at most, and holds what it ended no more.
    ///
    /// The note-offs come first, by channel and key, then each sostenuto
    /// and each damper lifted, so a note that only a pedal still holds ends
    /// as that pedal lifts. What is past `most` stays held, so the next
    /// release goes on in the same order where this one stopped.
    ///
    /// Thread: any. Allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn release(&mut self, most: usize, mut send: impl FnMut([u32; 4])) {
        let mut left = most;
        let mut ends = |channel: u8, message: Midi1Message| {
            let Some(after) = left.checked_sub(1) else {
                return false;
            };
            left = after;
            let voice = Midi1Voice {
                group: 0,
                channel,
                message,
            };
            send(voice.words());
            true
        };
        for (channel, keys) in (0..16_u8).zip(&mut self.notes) {
            while *keys != 0 {
                let note = keys.trailing_zeros() as u8;
                let off = Midi1Message::NoteOff {
                    note,
                    velocity: RELEASE,
                };
                if !ends(channel, off) {
                    return;
                }
                // Clears the lowest key that is set.
                *keys &= keys.wrapping_sub(1);
            }
        }
        for (controller, pedals) in [(SOSTENUTO, &mut self.sostenuto), (DAMPER, &mut self.damper)] {
            while *pedals != 0 {
                let channel = pedals.trailing_zeros() as u8;
                let lift = Midi1Message::ControlChange {
                    controller,
                    value: 0,
                };
                if !ends(channel, lift) {
                    return;
                }
                // Clears the lowest channel that is set.
                *pedals &= pedals.wrapping_sub(1);
            }
        }
    }

    /// Returns whether nothing is held.
    pub(crate) fn is_empty(&self) -> bool {
        *self == Held::new()
    }
}

/// Returns the bit of `channel` in a set of channels.
fn bit(channel: u8) -> u16 {
    1_u16.checked_shl(u32::from(channel)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use hapto_ump::{ChannelVoice, Midi1Message, Midi1Voice};

    use super::*;

    fn midi_1(channel: u8, message: Midi1Message) -> [u32; 4] {
        Midi1Voice {
            group: 0,
            channel,
            message,
        }
        .words()
    }

    fn on(channel: u8, note: u8) -> [u32; 4] {
        midi_1(
            channel,
            Midi1Message::NoteOn {
                note,
                velocity: 100,
            },
        )
    }

    fn cc(channel: u8, controller: u8, value: u8) -> [u32; 4] {
        midi_1(channel, Midi1Message::ControlChange { controller, value })
    }

    /// Returns each channel and message that a release of `most` messages
    /// at most sends.
    fn released_at_most(held: &mut Held, most: usize) -> Vec<(u8, Midi1Message)> {
        let mut sent = Vec::new();
        held.release(most, |words| {
            let voice = Event::new(0, words).midi1_voice().expect("MIDI 1.0");
            assert_eq!(voice.group, 0);
            sent.push((voice.channel, voice.message));
        });
        sent
    }

    fn released(held: &mut Held) -> Vec<Midi1Message> {
        let sent = released_at_most(held, usize::MAX);
        sent.into_iter().map(|(_, message)| message).collect()
    }

    #[test]
    fn a_note_on_is_held_until_its_note_off_or_a_note_on_at_velocity_0() {
        let mut held = Held::new();
        held.read(on(0, 60));
        held.read(on(0, 62));
        held.read(on(9, 36));
        held.read(midi_1(
            0,
            Midi1Message::NoteOff {
                note: 62,
                velocity: 0,
            },
        ));
        held.read(midi_1(
            9,
            Midi1Message::NoteOn {
                note: 36,
                velocity: 0,
            },
        ));
        let off = |note| Midi1Message::NoteOff {
            note,
            velocity: RELEASE,
        };
        assert_eq!(released(&mut held), [off(60)]);
        assert_eq!(held, Held::new(), "a release holds nothing after it");
    }

    #[test]
    fn the_pedals_are_held_from_half_way_down_and_lifted_after_the_notes() {
        let mut held = Held::new();
        held.read(cc(3, SOSTENUTO, 64));
        held.read(cc(2, DAMPER, 127));
        held.read(on(2, 48));
        held.read(cc(5, DAMPER, 100));
        held.read(cc(5, DAMPER, 63));
        let sent = released_at_most(&mut held, usize::MAX);
        let lift = |controller| Midi1Message::ControlChange {
            controller,
            value: 0,
        };
        let off = Midi1Message::NoteOff {
            note: 48,
            velocity: RELEASE,
        };
        assert_eq!(sent, [(2, off), (3, lift(SOSTENUTO)), (2, lift(DAMPER))]);
    }

    #[test]
    fn a_release_with_less_room_sends_in_order_and_keeps_the_rest_for_the_next() {
        let mut held = Held::new();
        held.read(on(0, 60));
        held.read(on(0, 62));
        held.read(on(3, 48));
        held.read(cc(2, SOSTENUTO, 127));
        held.read(cc(1, DAMPER, 127));
        held.read(cc(4, DAMPER, 127));
        let whole = released_at_most(&mut held.clone(), usize::MAX);
        assert_eq!(whole.len(), 6);
        let first = released_at_most(&mut held, 2);
        let off = |note| Midi1Message::NoteOff {
            note,
            velocity: RELEASE,
        };
        assert_eq!(first, [(0, off(60)), (0, off(62))], "the notes first");
        assert!(!held.is_empty(), "the rest stays held");
        let mut parts = first;
        for most in [0, 2, 5] {
            let part = released_at_most(&mut held, most);
            assert!(part.len() <= most, "{part:?}");
            parts.extend(part);
        }
        assert_eq!(parts, whole, "the parts are one release, in its order");
        assert!(held.is_empty());
        assert!(released(&mut held).is_empty());
    }

    #[test]
    fn midi_2_counts_as_midi_1_does_and_a_note_on_at_velocity_0_starts_a_note() {
        let mut held = Held::new();
        let voice = |channel, message| {
            ChannelVoice {
                group: 4,
                channel,
                message,
            }
            .event(0)
            .words
        };
        let damper = |value| ChannelMessage::ControlChange {
            controller: DAMPER,
            value,
        };
        held.read(voice(
            1,
            ChannelMessage::NoteOn {
                note: 64,
                velocity: 0,
                attribute: hapto_ump::Attribute::NONE,
            },
        ));
        // Half way down holds the damper, and just short of it doesn't.
        held.read(voice(1, damper(0x8000_0000)));
        held.read(voice(2, damper(0x7FFF_FFFF)));
        let sent = released_at_most(&mut held, usize::MAX);
        let off = Midi1Message::NoteOff {
            note: 64,
            velocity: RELEASE,
        };
        let lift = Midi1Message::ControlChange {
            controller: DAMPER,
            value: 0,
        };
        assert_eq!(sent, [(1, off), (1, lift)], "the note and one damper");
    }

    #[test]
    fn every_key_of_every_channel_is_ended_and_nothing_else_is_sent() {
        let mut held = Held::new();
        for channel in 0..16 {
            for note in 0..128 {
                held.read(on(channel, note));
            }
            // All Notes Off leaves the table as it is.
            held.read(cc(channel, 123, 0));
        }
        // The clock, which holds nothing.
        held.read([0x10F8_0000, 0, 0, 0]);
        let sent = released(&mut held);
        assert_eq!(sent.len(), 16 * 128);
        assert!(released(&mut held).is_empty());
    }
}
