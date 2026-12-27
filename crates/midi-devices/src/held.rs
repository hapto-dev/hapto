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

use hapto_ump::{Attribute, ChannelMessage, ChannelVoice, Event, Midi1Message, Midi1Voice, scale};

/// The damper pedal's controller (64).
const DAMPER: u8 = 64;

/// The sostenuto pedal's controller (66).
const SOSTENUTO: u8 = 66;

/// The release velocity of a note-off that the table sends, the value MIDI
/// 1.0 gives a note-off from a device that has no release velocity.
const RELEASE: u8 = 64;

/// The notes and pedals that a port holds down, for 16 groups of 16
/// channels by 128 keys.
///
/// It reads what a port's device sent, or what an output sent its device,
/// and lists what ends all of it. Each group's channels count apart, as a
/// MIDI 2.0 device's are. A MIDI 1.0 device's packets are all on group 1,
/// because an input moves them there and an output's feed counts them there,
/// so they count on one set of channels.
///
/// Only a note-off or a note-on at velocity 0 turns a note off here, and only
/// a pedal's own controller at 0 lifts it, because a plugin or a device may
/// follow a damper that is down part of the way. A message that ends notes
/// for a whole channel, such as All Notes Off, leaves the table as it is,
/// because a plugin or a device may ignore it.
///
/// It allocates nothing once made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Held {
    groups: [Group; 16],
}

/// What one group's channels hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Group {
    /// For each channel, a bit for each key whose note is on.
    notes: [u128; 16],
    /// A bit for each channel whose damper is down.
    damper: u16,
    /// A bit for each channel whose sostenuto is down.
    sostenuto: u16,
}

impl Group {
    const EMPTY: Group = Group {
        notes: [0; 16],
        damper: 0,
        sostenuto: 0,
    };

    /// Returns the channels that hold `pedal` down, one bit each.
    fn pedals(&self, pedal: Pedal) -> u16 {
        match pedal {
            Pedal::Damper => self.damper,
            Pedal::Sostenuto => self.sostenuto,
        }
    }

    /// Returns [`pedals`](Self::pedals) to change.
    fn pedals_mut(&mut self, pedal: Pedal) -> &mut u16 {
        match pedal {
            Pedal::Damper => &mut self.damper,
            Pedal::Sostenuto => &mut self.sostenuto,
        }
    }
}

/// A pedal that holds notes on, which the table follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pedal {
    Damper,
    Sostenuto,
}

impl Pedal {
    /// Returns the pedal that `controller` moves, if it moves one.
    fn of(controller: u8) -> Option<Pedal> {
        match controller {
            DAMPER => Some(Pedal::Damper),
            SOSTENUTO => Some(Pedal::Sostenuto),
            _ => None,
        }
    }

    /// Returns the controller that moves the pedal.
    fn controller(self) -> u8 {
        match self {
            Pedal::Damper => DAMPER,
            Pedal::Sostenuto => SOSTENUTO,
        }
    }
}

/// One message that ends something that a port held, on the group and
/// channel where it was held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ending {
    pub(crate) group: u8,
    pub(crate) channel: u8,
    pub(crate) what: Ended,
}

/// What an [`Ending`] ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The note on this key.
    Note(u8),
    /// This pedal, which the ending lifts.
    Pedal(Pedal),
}

impl Ending {
    /// Returns the ending as a MIDI 1.0 channel voice message: a note-off at
    /// the release velocity, or the pedal's controller at 0.
    pub(crate) fn midi1(self) -> [u32; 4] {
        let message = match self.what {
            Ended::Note(note) => Midi1Message::NoteOff {
                note,
                velocity: RELEASE,
            },
            Ended::Pedal(pedal) => Midi1Message::ControlChange {
                controller: pedal.controller(),
                value: 0,
            },
        };
        Midi1Voice {
            group: self.group,
            channel: self.channel,
            message,
        }
        .words()
    }

    /// Returns the ending as a MIDI 2.0 channel voice message, the one that the
    /// Default Translation upgrades [`midi1`](Self::midi1)'s message to.
    #[cfg_attr(
        not(any(hapto_backend, test)),
        expect(
            dead_code,
            reason = "only a backend's output feed ends notes in MIDI 2.0"
        )
    )]
    pub(crate) fn midi2(self) -> [u32; 4] {
        let message = match self.what {
            Ended::Note(note) => ChannelMessage::NoteOff {
                note,
                velocity: scale::up_7_to_16(RELEASE),
                attribute: Attribute::NONE,
            },
            Ended::Pedal(pedal) => ChannelMessage::ControlChange {
                controller: pedal.controller(),
                value: 0,
            },
        };
        ChannelVoice {
            group: self.group,
            channel: self.channel,
            message,
        }
        .words()
    }
}

impl Held {
    /// The table with nothing held.
    pub(crate) const EMPTY: Held = Held::new();

    /// Returns a table with nothing held.
    pub(crate) const fn new() -> Held {
        Held {
            groups: [Group::EMPTY; 16],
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
            group,
            channel,
            message,
        }) = event.midi1_voice()
        {
            match message {
                Midi1Message::NoteOn { note, velocity } => {
                    self.note(group, channel, note, velocity > 0);
                }
                Midi1Message::NoteOff { note, .. } => self.note(group, channel, note, false),
                Midi1Message::ControlChange { controller, value } => {
                    self.pedal(group, channel, controller, value > 0);
                }
                _ => {}
            }
        } else if let Some(voice) = event.channel_voice() {
            let (group, channel) = (voice.group, voice.channel);
            match voice.message {
                // A MIDI 2.0 note-on at velocity 0 still starts a note.
                ChannelMessage::NoteOn { note, .. } => self.note(group, channel, note, true),
                ChannelMessage::NoteOff { note, .. } => self.note(group, channel, note, false),
                ChannelMessage::ControlChange { controller, value } => {
                    self.pedal(group, channel, controller, value > 0);
                }
                _ => {}
            }
        }
    }

    /// Reads one packet that the device refused but may still get, as from a
    /// queue that is read late. What it starts is held, and what it ends stays
    /// held.
    ///
    /// Thread: any. Allocates nothing.
    #[cfg_attr(
        not(any(hapto_backend, test)),
        expect(dead_code, reason = "only a backend's output feed is refused")
    )]
    pub(crate) fn read_refused(&mut self, words: [u32; 4]) {
        let mut started = Held::new();
        started.read(words);
        for (group, started) in self.groups.iter_mut().zip(&started.groups) {
            for (keys, started) in group.notes.iter_mut().zip(&started.notes) {
                *keys |= started;
            }
            group.damper |= started.damper;
            group.sostenuto |= started.sostenuto;
        }
    }

    fn note(&mut self, group: u8, channel: u8, note: u8, on: bool) {
        let Some(keys) = self
            .groups
            .get_mut(usize::from(group))
            .and_then(|group| group.notes.get_mut(usize::from(channel)))
        else {
            return;
        };
        let key = 1_u128.checked_shl(u32::from(note)).unwrap_or(0);
        if on {
            *keys |= key;
        } else {
            *keys &= !key;
        }
    }

    fn pedal(&mut self, group: u8, channel: u8, controller: u8, down: bool) {
        let (Some(group), Some(pedal)) = (
            self.groups.get_mut(usize::from(group)),
            Pedal::of(controller),
        ) else {
            return;
        };
        let pedals = group.pedals_mut(pedal);
        if down {
            *pedals |= bit(channel);
        } else {
            *pedals &= !bit(channel);
        }
    }

    /// Calls `send` with each [`Ending`] of what is held and not in `keep`,
    /// until it returns `false` for one that wasn't taken, and holds what it
    /// ended no more.
    ///
    /// The groups go in order. In each, the note-offs come first, by channel
    /// and key, then each sostenuto and each damper lifted, so a note that
    /// only a pedal still holds ends as that pedal lifts. What wasn't taken
    /// stays held, so the next release goes on in the same order where this
    /// one stopped.
    ///
    /// Thread: any. Allocates nothing itself, but `send` may.
    pub(crate) fn release(&mut self, keep: &Held, mut send: impl FnMut(Ending) -> bool) {
        for (group, (held, keep)) in (0..16_u8).zip(self.groups.iter_mut().zip(&keep.groups)) {
            let mut ends = |channel: u8, what: Ended| {
                send(Ending {
                    group,
                    channel,
                    what,
                })
            };
            for (channel, (keys, keep)) in (0..16_u8).zip(held.notes.iter_mut().zip(&keep.notes)) {
                while *keys & !keep != 0 {
                    let note = (*keys & !keep).trailing_zeros();
                    if !ends(channel, Ended::Note(note as u8)) {
                        return;
                    }
                    *keys &= !1_u128.wrapping_shl(note);
                }
            }
            for pedal in [Pedal::Sostenuto, Pedal::Damper] {
                let keep = keep.pedals(pedal);
                let pedals = held.pedals_mut(pedal);
                while *pedals & !keep != 0 {
                    let channel = (*pedals & !keep).trailing_zeros() as u8;
                    if !ends(channel, Ended::Pedal(pedal)) {
                        return;
                    }
                    *pedals &= !bit(channel);
                }
            }
        }
    }

    /// Returns whether nothing is held.
    pub(crate) fn is_empty(&self) -> bool {
        *self == Held::EMPTY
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

    /// Returns each ending that a release of `most` at most sends.
    fn released_at_most(held: &mut Held, most: usize) -> Vec<Ending> {
        let mut sent = Vec::new();
        held.release(&Held::EMPTY, |ending| {
            let taken = sent.len() < most;
            if taken {
                sent.push(ending);
            }
            taken
        });
        sent
    }

    fn released(held: &mut Held) -> Vec<Ending> {
        released_at_most(held, usize::MAX)
    }

    fn ending(group: u8, channel: u8, what: Ended) -> Ending {
        Ending {
            group,
            channel,
            what,
        }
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
        assert_eq!(released(&mut held), [ending(0, 0, Ended::Note(60))]);
        assert_eq!(held, Held::new(), "a release holds nothing after it");
    }

    #[test]
    fn a_refused_packet_starts_what_it_starts_and_ends_nothing() {
        let mut held = Held::new();
        held.read(on(0, 60));
        held.read_refused(midi_1(
            0,
            Midi1Message::NoteOff {
                note: 60,
                velocity: 0,
            },
        ));
        held.read_refused(on(0, 64));
        held.read_refused(cc(0, DAMPER, 127));
        held.read_refused(cc(0, DAMPER, 0));
        let ends = [
            Ended::Note(60),
            Ended::Note(64),
            Ended::Pedal(Pedal::Damper),
        ];
        assert_eq!(released(&mut held), ends.map(|what| ending(0, 0, what)));
    }

    #[test]
    fn the_pedals_are_held_until_they_are_all_the_way_up_and_lifted_after_the_notes() {
        let mut held = Held::new();
        held.read(cc(3, SOSTENUTO, 1));
        held.read(cc(2, DAMPER, 127));
        held.read(on(2, 48));
        held.read(cc(5, DAMPER, 100));
        held.read(cc(5, DAMPER, 0));
        assert_eq!(
            released(&mut held),
            [
                ending(0, 2, Ended::Note(48)),
                ending(0, 3, Ended::Pedal(Pedal::Sostenuto)),
                ending(0, 2, Ended::Pedal(Pedal::Damper)),
            ]
        );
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
        let whole = released(&mut held.clone());
        assert_eq!(whole.len(), 6);
        let first = released_at_most(&mut held, 2);
        assert_eq!(
            first,
            [ending(0, 0, Ended::Note(60)), ending(0, 0, Ended::Note(62))],
            "the notes first"
        );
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
    fn midi_2_counts_on_its_own_group_and_a_note_on_at_velocity_0_starts_a_note() {
        let mut held = Held::new();
        let voice = |group, channel, message| {
            ChannelVoice {
                group,
                channel,
                message,
            }
            .words()
        };
        let damper = |value| ChannelMessage::ControlChange {
            controller: DAMPER,
            value,
        };
        let note_on = ChannelMessage::NoteOn {
            note: 64,
            velocity: 0,
            attribute: Attribute::NONE,
        };
        held.read(voice(4, 1, note_on));
        held.read(voice(9, 1, note_on));
        // The least that a damper can be down holds it.
        held.read(voice(4, 1, damper(1)));
        held.read(voice(4, 2, damper(u32::MAX)));
        held.read(voice(4, 2, damper(0)));
        assert_eq!(
            released(&mut held),
            [
                ending(4, 1, Ended::Note(64)),
                ending(4, 1, Ended::Pedal(Pedal::Damper)),
                ending(9, 1, Ended::Note(64)),
            ],
            "each on the group that holds it"
        );
    }

    #[test]
    fn an_ending_is_a_note_off_or_a_lifted_pedal_in_either_protocol() {
        let off = ending(4, 1, Ended::Note(64));
        assert_eq!(off.midi1(), [0x2481_4040, 0, 0, 0]);
        assert_eq!(off.midi2(), [0x4481_4000, 0x8000_0000, 0, 0]);
        let lift = ending(4, 1, Ended::Pedal(Pedal::Damper));
        assert_eq!(lift.midi1(), [0x24B1_4000, 0, 0, 0]);
        assert_eq!(lift.midi2(), [0x44B1_4000, 0, 0, 0]);
    }

    #[test]
    fn every_key_of_every_channel_of_every_group_is_ended_and_nothing_else_is_sent() {
        let mut held = Held::new();
        for group in 0..16 {
            for channel in 0..16 {
                let voice = |message| {
                    Midi1Voice {
                        group,
                        channel,
                        message,
                    }
                    .words()
                };
                for note in 0..128 {
                    held.read(voice(Midi1Message::NoteOn {
                        note,
                        velocity: 100,
                    }));
                }
                // All Notes Off leaves the table as it is.
                held.read(voice(Midi1Message::ControlChange {
                    controller: 123,
                    value: 0,
                }));
            }
        }
        // The clock, which holds nothing.
        held.read([0x10F8_0000, 0, 0, 0]);
        assert_eq!(released(&mut held).len(), 16 * 16 * 128);
        assert!(released(&mut held).is_empty());
    }
}
