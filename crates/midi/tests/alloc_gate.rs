//! Tests that these neither allocate nor free:
//! - Decoding every kind of message, notes and their ids, a note's own
//!   messages and a SysEx joined across packets.
//! - Reading a block's list whole and in parts.
//! - Sending.
//! - A list and decoder run past each of their rooms.
//! - Voices playing every message that they act on, with MPE on, a note's
//!   own messages on more keys than they keep, and a reset.
//! - A note tracker that follows the same messages and reports its notes, and
//!   each way of reading or dropping them.

hapto_testkit::install_alloc_gate!();

use std::f32::consts::TAU;

use hapto_audio::AudioBuf;
use hapto_audio::layout::Mono;
use hapto_midi::controller::{self, number};
use hapto_midi::{
    Centred, Channel, Decoder, Expression, Group, Key, Message, MidiList, MidiOut, NoteEvent,
    NoteId, NoteKey, NoteOff, NoteOn, NoteTracker, Pitch, Poly, Voice, VoiceAudio,
};
use hapto_testkit::alloc::assert_no_allocations;
use hapto_ump::{Event, EventList};

#[test]
fn decoding_every_kind_of_packet_does_not_allocate() {
    let packets: Vec<Event> = [
        [0x4090_3C00, 0xFFFF_0000],
        [0x4090_3C03, 0xFFFF_8A00],
        [0x40A0_3C00, 0x8000_0000],
        [0x4000_3C4A, 0x8000_0000],
        [0x4060_3C00, 0x8000_0000],
        [0x40F0_3C03, 0],
        [0x40B0_0700, u32::MAX],
        [0x40C0_0001, 0x0500_0102],
        [0x40D0_0000, 0x1234_5678],
        [0x40E0_0000, 0x8000_0000],
        [0x4020_0000, 0x1800_0000],
        [0x4030_0205, 1],
        [0x3016_0102, 0x0304_0506],
        [0x10F8_0000, 0],
        [0x3032_0708, 0],
        [0x4080_3C00, 0x8000_0000],
    ]
    .into_iter()
    .map(|[first, second]| Event::new(0, [first, second, 0, 0]))
    .collect();
    let mut decoder = Decoder::new();
    let seen = assert_no_allocations("packets decoded", || {
        let mut seen = 0;
        for _ in 0..4 {
            for packet in &packets {
                for message in decoder.decode(packet) {
                    if let Message::SysEx { data, .. } = message {
                        seen += data.len();
                    }
                    seen += 1;
                }
            }
        }
        seen
    });
    // Per round, twelve packets give one message each, the note-off two for
    // its key's two notes, and the whole SysEx one plus its eight bytes. The
    // SysEx's first packet and the clock give none.
    assert_eq!(seen, 4 * (12 + 2 + 1 + 8));
}

#[test]
fn reading_a_block_and_sending_does_not_allocate() {
    let mut packets = EventList::with_capacity(16);
    for (offset, words) in [
        (0, [0x4090_3C00, 0xFFFF_0000]),
        (3, [0x40B0_0700, u32::MAX]),
        (5, [0x3016_0102, 0x0304_0506]),
        (6, [0x3032_0708, 0]),
        (9, [0x4080_3C00, 0x8000_0000]),
    ] {
        packets.push(Event::new(offset, [words[0], words[1], 0, 0]));
    }
    let mut list = MidiList::new();
    let mut sent = EventList::with_capacity(64);
    let seen = assert_no_allocations("a block read and sent", || {
        let mut seen = 0;
        for _ in 0..4 {
            sent.clear();
            list.read(&packets, 16);
            let midi = list.midi();
            for part in [midi, midi.between(0, 8), midi.between(8, 16)] {
                let mut out = MidiOut::new(&mut sent);
                for (frame, message) in part {
                    out.send(frame, message);
                    seen += 1;
                }
                out.extend(part.packets());
                out.thru(part);
            }
            MidiOut::new(&mut sent).send(0, NoteOn::new(Key::C4, 1.0));
        }
        seen
    });
    // The block's four messages, read whole and then in its two halves.
    assert_eq!(seen, 4 * 8);
}

#[test]
fn a_small_list_and_decoder_run_past_every_room_without_allocating() {
    // Room a block for six messages and six packets, and for 16 bytes of
    // SysEx; four notes held, and a SysEx joined up to 8 bytes.
    let mut list = MidiList::with_room(6, 16, Decoder::with_room(4, 8));
    let block = |packets: &[(u32, [u32; 2])]| {
        let mut list = EventList::with_capacity(16);
        for &(offset, [first, second]) in packets {
            list.push(Event::new(offset, [first, second, 0, 0]));
        }
        list
    };
    let on = |offset, key: u32| (offset, [0x4090_0000 | key << 8, 0xFFFF_0000]);
    let off = |offset, key: u32| (offset, [0x4080_0000 | key << 8, 0x8000_0000]);
    let clock = |offset| (offset, [0x10F8_0000, 0]);
    // A SysEx's 6-byte start, its 2- or 3-byte end, and a whole one of 6.
    let start = |offset| (offset, [0x3016_0102, 0x0304_0506]);
    let end = |offset, length: u32| (offset, [0x3030_0708 | length << 16, 0x0900_0000]);
    let whole = |offset| (offset, [0x3006_0102, 0x0304_0506]);
    let blocks = [
        // Six notes, past the four held.
        block(&(0..6).map(|key| on(key, 60 + key)).collect::<Vec<_>>()),
        // Eight clocks, past the packets' room.
        block(&(0..8).map(clock).collect::<Vec<_>>()),
        // Five notes on one key and the note-off that ends the four held,
        // past the messages' room.
        block(&[
            on(0, 70),
            on(1, 70),
            on(2, 70),
            on(3, 70),
            on(4, 70),
            off(5, 70),
        ]),
        // A SysEx of 8 bytes, which the join holds, then one of 9.
        block(&[start(0), end(1, 2), start(2), end(3, 3)]),
        // Three of 6 bytes, past the block's 16.
        block(&[whole(0), whole(1), whole(2)]),
        // One begun at the block's end and ended in the next.
        block(&[start(15)]),
        block(&[end(0, 2)]),
        // The note-offs of the first six notes.
        block(&(0..6).map(|key| off(key, 60 + key)).collect::<Vec<_>>()),
        // Two notes, and All Notes Off, which ends both.
        block(&[on(0, 80), on(1, 81), (2, [0x40B0_7B00, 0])]),
    ];
    // Each block's messages and packets, then its drops: messages, SysEx
    // and notes.
    let mut seen = [[0; 5]; 9];
    assert_no_allocations("a small list and decoder run past every room", || {
        for _ in 0..4 {
            for (block, seen) in blocks.iter().zip(&mut seen) {
                list.read(block, 16);
                let midi = list.midi();
                let dropped = midi.dropped();
                *seen = [
                    midi.len() as u64,
                    midi.packets().len() as u64,
                    dropped.messages,
                    dropped.sysex,
                    dropped.notes,
                ];
            }
        }
    });
    assert_eq!(
        seen,
        [
            [6, 6, 0, 0, 2],
            [0, 6, 2, 0, 0],
            [6, 6, 3, 0, 5],
            [1, 4, 0, 1, 0],
            [2, 3, 0, 1, 0],
            [0, 1, 0, 0, 0],
            [1, 1, 0, 0, 0],
            [6, 6, 0, 0, 0],
            [3, 3, 0, 0, 0],
        ]
    );
}

/// A sine that reads every part of its note's expression.
#[derive(Debug, Default)]
struct Tone {
    phase: f32,
    held: bool,
}

impl Voice<Mono> for Tone {
    fn start(&mut self, _: &NoteOn) {
        (self.phase, self.held) = (0.0, true);
    }

    fn release(&mut self, _: &NoteOff) {
        self.held = false;
    }

    fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_, Mono>) {
        let step = expression.pitch.hz() / 48_000.0;
        let level = expression.get(controller::VOLUME) * (1.0 - expression.damper)
            + expression.pressure
            + expression.timbre.get()
            + expression.pan.get();
        for frame in out.frames_mut() {
            frame.add(0.01 * level * (self.phase * TAU).sin());
            self.phase = (self.phase + step).fract();
        }
    }

    fn is_done(&self) -> bool {
        !self.held
    }
}

fn note(channel: u8, key: u8, id: NoteId) -> NoteOn {
    let mut note = NoteOn::new(Key::from_wire(key), 1.0).with_id(id);
    note.channel = Channel::number(channel);
    note
}

fn place(channel: u8, key: u8, id: Option<NoteId>) -> NoteKey {
    let mut place = NoteKey::new(Key::from_wire(key));
    (place.channel, place.id) = (Channel::number(channel), id);
    place
}

fn control(channel: u8, controller: u8, value: f32) -> Message<'static> {
    Message::Control {
        group: Group::FIRST,
        channel: Channel::number(channel),
        controller,
        value,
    }
}

fn registered(channel: u8, index: u8, value: f32) -> Message<'static> {
    Message::Registered {
        group: Group::FIRST,
        channel: Channel::number(channel),
        bank: 0,
        index,
        value,
    }
}

fn bend_range(channel: u8, semitones: f32) -> Message<'static> {
    Message::BendRange {
        group: Group::FIRST,
        channel: Channel::number(channel),
        semitones,
    }
}

/// Returns note `n` on a member channel, named by its host or not, with a
/// pitch of its own or not, each kind of a note's own message, its channel's
/// messages and its note-off.
fn a_note_and_its_messages(n: u8) -> [Message<'static>; 11] {
    let (channel, key) = (2 + n % 6, 60 + n);
    let id = match n % 3 {
        0 => NoteId::hosts(u32::from(n)),
        _ => NoteId::own(u32::from(n)),
    };
    let on = match n % 4 {
        0 => note(channel, key, id).with_pitch(Pitch::new(f32::from(key) + 0.5)),
        _ => note(channel, key, id),
    };
    let (named, unnamed) = (place(channel, key, Some(id)), place(channel, key, None));
    [
        Message::NoteOn(on),
        Message::NotePitch {
            note: unnamed,
            pitch: Pitch::new(61.0),
        },
        Message::NoteBend {
            note: named,
            value: Centred::new(0.25),
        },
        Message::NotePressure {
            note: unnamed,
            value: 0.5,
        },
        Message::NoteControl {
            note: named,
            controller: number::BRIGHTNESS,
            value: 0.75,
        },
        Message::NoteManagement {
            note: unnamed,
            detach: n.is_multiple_of(2),
            reset: n.is_multiple_of(3),
        },
        Message::Bend {
            group: Group::FIRST,
            channel: Channel::number(channel),
            value: Centred::new(-0.5),
        },
        Message::Pressure {
            group: Group::FIRST,
            channel: Channel::number(channel),
            value: 0.25,
        },
        control(channel, number::BRIGHTNESS, 0.5),
        control(channel, number::PAN, 0.25),
        Message::NoteOff(on.off(0.5)),
    ]
}

/// Returns every kind of message that voices act on: notes past the voices'
/// count on member channels and the master, a note's own messages on more
/// keys than the voices keep, the channel's messages, the pedals, controllers
/// 120 to 127, the registered controllers they read and two zone changes.
fn every_message() -> Vec<Message<'static>> {
    let mut messages = vec![
        registered(1, 6, 7.0 / 128.0),
        registered(1, 1, 0.75),
        registered(1, 2, 0.5),
        registered(2, 7, 0.25),
        bend_range(2, 12.0),
        bend_range(1, 2.0),
        control(1, number::SUSTAIN, 1.0),
    ];
    messages.extend((0..12).flat_map(a_note_and_its_messages));
    for channel in 9..=11 {
        messages.extend((0..=127).map(|key| Message::NoteBend {
            note: place(channel, key, None),
            value: Centred::new(0.5),
        }));
    }
    messages.extend([
        Message::NoteOn(note(1, 48, NoteId::own(100))),
        control(1, number::SOSTENUTO, 1.0),
        control(1, number::SOSTENUTO, 0.0),
        control(1, number::SUSTAIN, 0.0),
        Message::NoteOn(note(3, 50, NoteId::own(101))),
        Message::NoteOn(note(16, 52, NoteId::own(102))),
        // An upper zone takes channels 13 to 16 from the lower one.
        registered(16, 6, 3.0 / 128.0),
        control(3, number::RESET_ALL_CONTROLLERS, 0.0),
        control(3, number::ALL_NOTES_OFF, 0.0),
        control(1, number::ALL_SOUND_OFF, 0.0),
    ]);
    messages.extend((124..=127).map(|mode| control(4, mode, 0.0)));
    messages
}

#[test]
fn playing_voices_does_not_allocate() {
    let mut voices: Poly<Tone, Mono> = Poly::new(8, Tone::default).with_mpe();
    let messages = every_message();
    let mut buffer = AudioBuf::<Mono>::new(16);
    let mut packets = EventList::with_capacity(4);
    for (offset, words) in [
        (0, [0x4091_4000, 0xFFFF_0000]),
        (4, [0x40E1_0000, 0xA000_0000]),
        (8, [0x4081_4000, 0x8000_0000]),
    ] {
        packets.push(Event::new(offset, [words[0], words[1], 0, 0]));
    }
    let mut list = MidiList::new();
    let heard = assert_no_allocations("voices played and reset", || {
        let mut heard = 0.0_f32;
        for _ in 0..4 {
            for message in &messages {
                voices.handle(message);
                buffer.audio().clear();
                voices.render(&mut buffer.audio());
                heard = heard.max(buffer.audio().peak());
            }
            list.read(&packets, 16);
            voices.play(buffer.audio(), list.midi());
            voices.reset();
        }
        heard
    });
    assert!(heard > 0.0, "the voices played");
}

#[test]
fn tracking_notes_does_not_allocate() {
    let mut notes = NoteTracker::new(8).with_mpe();
    let messages = every_message();
    let (seen, pitch) = assert_no_allocations("notes tracked, read and reset", || {
        let (mut seen, mut pitch) = ([0_usize; 4], 0.0_f32);
        for round in 0..4 {
            for message in &messages {
                notes.handle(message, |event| {
                    let kind = match event {
                        NoteEvent::Start { .. } => 0,
                        NoteEvent::KeyUp { .. } => 1,
                        NoteEvent::Release { .. } => 2,
                        NoteEvent::Cut { .. } => 3,
                    };
                    seen[kind] += 1;
                });
                for note in notes.held().rev() {
                    let found = notes.get(note.id).map(|note| note.expression());
                    pitch = pitch.max(found.map_or(0.0, |found| found.pitch.semitones()));
                }
                let dampers = notes.dampers();
                assert!(dampers.iter().all(|damper| (0.0..=1.0).contains(damper)));
                if round % 2 == 0 {
                    notes.retain(|note| note.is_held());
                }
            }
            notes.reset();
        }
        (seen, pitch)
    });
    assert!(seen.iter().all(|&count| count > 0), "{seen:?}");
    assert!(pitch > 0.0, "the notes were held");
}
