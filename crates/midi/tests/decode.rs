//! Tests decoding packets into messages:
//! - Every channel message's values.
//! - Notes and their ids, and a note's own messages.
//! - What ends a channel's notes, within its group.
//! - SysEx joined across packets.
//! - Each message's line.

use hapto_midi::{
    Centred, Channel, Decoder, Group, Key, Message, NoteId, NoteOn, Program, controller,
};
use hapto_ump::SysExForm::{self, Complete, Continue, End, Start};
use hapto_ump::{Attribute, Event, Origin, SysEx7, scale};
use hapto_ump::{EventList, Midi1Message, Midi1Voice, Upgrade};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

fn packet(words: [u32; 2]) -> Event {
    Event::new(0, [words[0], words[1], 0, 0])
}

fn decode(decoder: &mut Decoder, words: [u32; 2]) -> Vec<Message<'_>> {
    decoder.decode(&packet(words)).collect()
}

fn one(words: [u32; 2]) -> String {
    let mut decoder = Decoder::new();
    let messages = decode(&mut decoder, words);
    assert_eq!(messages.len(), 1, "{words:08X?}");
    messages[0].to_string()
}

const FIRST: (Group, Channel) = (Group::FIRST, Channel::FIRST);

#[test]
fn every_channel_message_decodes_to_its_values() {
    let mut decoder = Decoder::new();
    let first = |messages: Vec<Message<'_>>| messages.first().copied().map(|m| m.to_string());
    let cases: [([u32; 2], Message<'_>); 7] = [
        (
            [0x40B0_0700, u32::MAX],
            Message::Control {
                group: FIRST.0,
                channel: FIRST.1,
                controller: controller::number::VOLUME,
                value: 1.0,
            },
        ),
        (
            [0x40E0_0000, 0x8000_0000],
            Message::Bend {
                group: FIRST.0,
                channel: FIRST.1,
                value: Centred::CENTRE,
            },
        ),
        (
            [0x40D0_0000, 0],
            Message::Pressure {
                group: FIRST.0,
                channel: FIRST.1,
                value: 0.0,
            },
        ),
        (
            [0x40C0_0001, 0x0500_0102],
            Message::Program {
                group: FIRST.0,
                channel: FIRST.1,
                program: Program::number(6),
                bank: Some(1 << 7 | 2),
            },
        ),
        (
            [0x40C0_0000, 0x0500_0000],
            Message::Program {
                group: FIRST.0,
                channel: FIRST.1,
                program: Program::number(6),
                bank: None,
            },
        ),
        (
            [0x4020_0102, u32::MAX],
            Message::Registered {
                group: FIRST.0,
                channel: FIRST.1,
                bank: 1,
                index: 2,
                value: 1.0,
            },
        ),
        (
            [0x4535_0205, 0],
            Message::Assignable {
                group: Group::number(6),
                channel: Channel::number(6),
                bank: 2,
                index: 5,
                value: 0.0,
            },
        ),
    ];
    for (words, expected) in cases {
        let messages = decode(&mut decoder, words);
        assert_eq!(messages, [expected], "{words:08X?}");
        assert_eq!(first(messages), Some(expected.to_string()));
    }
}

/// Returns MIDI 1.0 control changes from a device, upgraded as the engine
/// does.
fn upgraded(sent: &[(u8, u8)]) -> Vec<Event> {
    let events: Vec<Event> = sent
        .iter()
        .map(|&(controller, value)| {
            let message = Midi1Message::ControlChange { controller, value };
            Midi1Voice {
                group: 0,
                channel: 0,
                message,
            }
            .event(0)
        })
        .collect();
    let mut out = EventList::with_capacity(8);
    Upgrade::new().block(&events, &mut out);
    out.as_slice().to_vec()
}

#[test]
fn registered_parameter_0_is_the_bend_range_in_semitones() {
    // MIDI 1.0's RPN 0, 12 semitones and 50 cents.
    let sent = upgraded(&[(101, 0), (100, 0), (6, 12), (38, 50)]);
    // The upgrade makes the four controllers one registered controller.
    assert_eq!(sent.len(), 1);
    let mut decoder = Decoder::new();
    let messages: Vec<Message<'_>> = decoder.decode(&sent[0]).collect();
    assert_eq!(
        messages,
        [Message::BendRange {
            group: FIRST.0,
            channel: FIRST.1,
            semitones: 12.5,
        }]
    );
}

#[test]
fn a_midi_1_controller_upgraded_lands_on_0_the_centre_and_1_exactly() {
    for (sent, expected) in [(0, 0.0), (64, 0.5), (127, 1.0)] {
        let mut decoder = Decoder::new();
        let event = upgraded(&[(1, sent)])[0];
        let message = decoder.decode(&event).next();
        assert!(
            matches!(message, Some(Message::Control { value, .. }) if value == expected),
            "{sent}: {message:?}"
        );
    }
}

fn on(key: u32, velocity: u16) -> [u32; 2] {
    [0x4090_0000 | key << 8, u32::from(velocity) << 16]
}

fn off(key: u32) -> [u32; 2] {
    [0x4080_0000 | key << 8, 0x8000_0000]
}

fn note_id(message: &Message<'_>) -> NoteId {
    match message {
        Message::NoteOn(note) => note.id,
        Message::NoteOff(off) => off.id,
        other => panic!("not a note: {other:?}"),
    }
}

#[test]
fn each_note_has_an_id_of_its_own_that_its_note_off_names() {
    let mut decoder = Decoder::new();
    let first = note_id(&decode(&mut decoder, on(60, 0xFFFF))[0]);
    let second = note_id(&decode(&mut decoder, on(64, 0xFFFF))[0]);
    assert_ne!(first, second);
    assert!(!first.is_hosts());
    assert_eq!(decoder.sounding(), 2);
    let ended: Vec<NoteId> = decode(&mut decoder, off(64)).iter().map(note_id).collect();
    assert_eq!(ended, [second]);
    let ended: Vec<NoteId> = decode(&mut decoder, off(60)).iter().map(note_id).collect();
    assert_eq!((ended, decoder.sounding()), (vec![first], 0));
}

#[test]
fn a_note_off_ends_every_note_on_its_key_and_one_with_none_still_comes() {
    let mut decoder = Decoder::new();
    let a = note_id(&decode(&mut decoder, on(60, 0xFFFF))[0]);
    let b = note_id(&decode(&mut decoder, on(60, 0x8000))[0]);
    let ended: Vec<NoteId> = decode(&mut decoder, off(60)).iter().map(note_id).collect();
    assert_eq!(ended, [a, b]);
    // With no note on the key, a note-off still comes, under an id that no
    // note has, for a plugin that ends notes by key.
    let orphan = decode(&mut decoder, off(60));
    assert_eq!(orphan.len(), 1);
    let id = note_id(&orphan[0]);
    assert!(id != a && id != b);
}

#[test]
fn a_notes_own_message_that_no_host_named_is_for_its_key_and_names_no_note() {
    let mut decoder = Decoder::new();
    let pressure = [0x40A0_3C00, u32::MAX];
    let names_no_note = |messages: &[Message<'_>]| {
        matches!(
            messages,
            [Message::NotePressure { note, value: 1.0 }] if note.id.is_none() && note.key.wire() == 60
        )
    };
    assert!(
        names_no_note(&decode(&mut decoder, pressure)),
        "before a note"
    );
    // Two notes on the key take one pressure for the key, not one each, and
    // the note-off still ends both.
    let a = note_id(&decode(&mut decoder, on(60, 0xFFFF))[0]);
    let b = note_id(&decode(&mut decoder, on(60, 0xFFFF))[0]);
    assert!(
        names_no_note(&decode(&mut decoder, pressure)),
        "while two sound"
    );
    let ended: Vec<NoteId> = decode(&mut decoder, off(60)).iter().map(note_id).collect();
    assert_eq!(ended, [a, b]);
    // Per-note management detaches notes for the plugin to track, and the
    // message stays the key's.
    decode(&mut decoder, on(60, 0xFFFF));
    let detach = decode(&mut decoder, [0x40F0_3C02, 0]);
    assert!(matches!(
        detach[..],
        [Message::NoteManagement { note, detach: true, .. }] if note.id.is_none()
    ));
    assert!(
        names_no_note(&decode(&mut decoder, pressure)),
        "once detached"
    );
}

#[test]
fn a_cymbal_choked_after_its_note_off_takes_its_keys_pressure() {
    // An electronic drum kit's crash: the note-on and note-off within
    // milliseconds, then full pressure when the drummer grabs the cymbal,
    // which still rings.
    let mut decoder = Decoder::new();
    decode(&mut decoder, on(49, 0xFFFF));
    decode(&mut decoder, off(49));
    let choke = decode(&mut decoder, [0x40A0_3100, u32::MAX]);
    assert!(matches!(
        choke[..],
        [Message::NotePressure { note, value: 1.0 }] if note.id.is_none() && note.key.wire() == 49
    ));
}

/// Returns `words` as a packet with the host's note id `id`, as in VST3.
fn named(words: [u32; 2], id: u32) -> Event {
    Event {
        origin: Origin::Note { id },
        ..packet(words)
    }
}

#[test]
fn a_note_its_host_named_keeps_that_id_and_its_note_off_ends_it_alone() {
    let mut decoder = Decoder::new();
    let ids: Vec<NoteId> = [named(on(60, 0xFFFF), 7), named(on(60, 0xFFFF), 9)]
        .iter()
        .map(|event| note_id(&decoder.decode(event).next().expect("a note-on")))
        .collect();
    assert_eq!(ids, [NoteId::hosts(7), NoteId::hosts(9)]);
    assert!(ids[0].is_hosts());
    // With two notes on one key, the note-off that names the first ends it
    // alone.
    let ended: Vec<NoteId> = decoder
        .decode(&named(off(60), 7))
        .map(|m| note_id(&m))
        .collect();
    assert_eq!((ended, decoder.sounding()), (vec![NoteId::hosts(7)], 1));
    // A note-off that names a note the decoder doesn't hold on the key ends
    // the key's held notes, each under its own id, since a host that sent a
    // stale id meant the note it last played there.
    let ended: Vec<NoteId> = decoder
        .decode(&named(off(60), 7))
        .map(|m| note_id(&m))
        .collect();
    assert_eq!((ended, decoder.sounding()), (vec![NoteId::hosts(9)], 0));
    // With none held there, it comes under the host's id.
    let ended: Vec<NoteId> = decoder
        .decode(&named(off(60), 9))
        .map(|m| note_id(&m))
        .collect();
    assert_eq!((ended, decoder.sounding()), (vec![NoteId::hosts(9)], 0));
}

#[test]
fn a_stale_note_off_under_the_pedal_ends_the_note_that_sounds_on_its_key() {
    // With the sustain pedal down and a key played twice, some hosts send
    // the second note-off under the first note's id.
    let mut decoder = Decoder::new();
    let ids = |decoder: &mut Decoder, event: Event| -> Vec<NoteId> {
        decoder.decode(&event).map(|m| note_id(&m)).collect()
    };
    ids(&mut decoder, named(on(60, 0xFFFF), 203));
    assert_eq!(ids(&mut decoder, named(off(60), 203)), [NoteId::hosts(203)]);
    ids(&mut decoder, named(on(60, 0xFFFF), 220));
    assert_eq!(
        ids(&mut decoder, named(off(60), 203)),
        [NoteId::hosts(220)],
        "note 220 ends"
    );
    assert_eq!(decoder.sounding(), 0);
}

#[test]
fn a_note_past_a_full_table_takes_the_oldest_notes_place() {
    let mut decoder = Decoder::with_room(2, 0);
    let ids: Vec<NoteId> = [60, 62, 64]
        .map(|key| note_id(&decode(&mut decoder, on(key, 0xFFFF))[0]))
        .to_vec();
    assert_eq!((decoder.sounding(), decoder.dropped().notes), (2, 1));
    // The table holds the newest notes, and their note-offs name them.
    let ended = note_id(&decode(&mut decoder, off(64))[0]);
    assert_eq!(ended, ids[2]);
    // The oldest note's note-off comes under an id that no note has, for a
    // plugin that ends notes by key.
    let ended = note_id(&decode(&mut decoder, off(60))[0]);
    assert!(!ids.contains(&ended));
    assert_eq!(decoder.sounding(), 1);
    decoder.reset();
    assert_eq!(decoder.sounding(), 0);
}

#[test]
fn all_notes_off_ends_its_channels_notes_in_the_table_and_no_others() {
    let mut decoder = Decoder::new();
    decode(&mut decoder, on(60, 0xFFFF));
    decode(&mut decoder, on(64, 0xFFFF));
    // A note on the second channel.
    decode(&mut decoder, [0x4091_3C00, 0xFFFF_0000]);
    assert_eq!(decoder.sounding(), 3);
    let all_off = decode(&mut decoder, [0x40B0_7B00, 0]);
    assert!(matches!(
        all_off[0],
        Message::Control {
            controller: 123,
            ..
        }
    ));
    assert_eq!(decoder.sounding(), 1, "the second channel's note sounds on");
}

#[test]
fn each_mode_message_and_all_sound_off_end_their_channel_s_notes_in_its_group() {
    // C4 on the first channel and group, and on the second of each.
    let notes = [
        [0x4090_3C00, 0xFFFF_0000],
        [0x4091_3C00, 0xFFFF_0000],
        [0x4190_3C00, 0xFFFF_0000],
    ];
    for controller in 120..=127_u32 {
        let mut decoder = Decoder::new();
        for note in notes {
            decode(&mut decoder, note);
        }
        decode(&mut decoder, [0x40B0_0000 | controller << 8, 0]);
        // Reset All Controllers and Local Control end no note.
        let left = if matches!(controller, 121 | 122) {
            3
        } else {
            2
        };
        assert_eq!(decoder.sounding(), left, "controller {controller}");
    }
    // A note-off on the second group leaves the first group's C4 sounding.
    let mut decoder = Decoder::new();
    decode(&mut decoder, notes[0]);
    decode(&mut decoder, notes[2]);
    decode(&mut decoder, [0x4180_3C00, 0x8000_0000]);
    assert_eq!(decoder.sounding(), 1);
}

#[test]
fn a_note_s_reset_alone_is_for_its_key() {
    let mut decoder = Decoder::new();
    decode(&mut decoder, on(60, 0xFFFF));
    let reset = decode(&mut decoder, [0x40F0_3C01, 0]);
    assert!(matches!(
        reset[..],
        [Message::NoteManagement { note, detach: false, reset: true }]
            if note.id.is_none() && note.key == Key::C4
    ));
    assert_eq!(decoder.sounding(), 1, "a reset ends no note");
}

#[test]
fn a_value_between_the_ends_and_the_centre_reads_as_its_share() {
    let mut decoder = Decoder::new();
    let read = |messages: Vec<Message<'_>>| match messages[..] {
        [Message::Control { value, .. } | Message::Pressure { value, .. }] => value,
        [Message::Bend { value, .. }] => value.get(),
        _ => panic!("{messages:?}"),
    };
    assert_eq!(read(decode(&mut decoder, [0x40B0_0700, 0x4000_0000])), 0.25);
    assert_eq!(read(decode(&mut decoder, [0x40D0_0000, 0xC000_0000])), 0.75);
    assert_eq!(read(decode(&mut decoder, [0x40E0_0000, 0x4000_0000])), -0.5);
    assert_eq!(read(decode(&mut decoder, [0x40E0_0000, 0xC000_0000])), 0.5);
}

#[test]
fn a_notes_own_message_its_host_named_finds_that_note_and_not_the_newest() {
    let mut decoder = Decoder::new();
    decoder.decode(&named(on(60, 0xFFFF), 7)).count();
    decoder.decode(&named(on(60, 0xFFFF), 9)).count();
    let pressure = [0x40A0_3C00, u32::MAX];
    let older = decoder.decode(&named(pressure, 7)).next();
    assert!(matches!(
        older,
        Some(Message::NotePressure { note, .. }) if note.id == Some(NoteId::hosts(7))
    ));
    // A host's id for a note that no longer sounds still names it, since
    // the note can ring on in its release.
    decoder.decode(&named(off(60), 7)).count();
    let released = decoder.decode(&named(pressure, 7)).next();
    assert!(matches!(
        released,
        Some(Message::NotePressure { note, .. }) if note.id == Some(NoteId::hosts(7))
    ));
}

#[test]
fn a_notes_own_message_its_host_named_names_it_after_the_table_gave_its_place_up() {
    let mut decoder = Decoder::with_room(1, 0);
    decoder.decode(&named(on(60, 0xFFFF), 3)).count();
    decoder.decode(&named(on(64, 0xFFFF), 4)).count();
    let bright = decoder.decode(&named([0x4000_3C4A, u32::MAX], 3)).next();
    assert!(matches!(
        bright,
        Some(Message::NoteControl { note, .. }) if note.id == Some(NoteId::hosts(3))
    ));
}

#[test]
fn a_notes_pitch_comes_with_it_or_on_its_own() {
    let mut decoder = Decoder::new();
    // A note-on for A4 with the pitch attribute at 69.5.
    let with_pitch = [0x4090_4503, 0xFFFF_0000 | (69 * 512 + 256)];
    let Message::NoteOn(note) = decode(&mut decoder, with_pitch)[0] else {
        panic!("a note-on");
    };
    assert_eq!(note.pitch().semitones(), 69.5);
    assert_eq!(note.attribute(), Some(Attribute::pitch(69.5)));
    // Registered per-note controller 3 carries 7 bits of key and 25 of
    // fraction.
    let quarter = [0x4000_4503, 60 << 25 | 1 << 23];
    let messages = decode(&mut decoder, quarter);
    assert!(matches!(messages[0], Message::NotePitch { pitch, .. } if pitch.semitones() == 60.25));
    // Another per-note controller keeps its number, such as brightness (74).
    let bright = decode(&mut decoder, [0x4000_454A, u32::MAX]);
    assert!(matches!(
        bright[0],
        Message::NoteControl {
            controller: controller::number::BRIGHTNESS,
            value: 1.0,
            ..
        }
    ));
}

#[test]
fn midi_1_reads_as_nothing_since_it_is_upgraded_before() {
    let mut decoder = Decoder::new();
    assert_eq!(decode(&mut decoder, [0x2090_3C7F, 0]), []);
    assert_eq!(decode(&mut decoder, [0x10F8_0000, 0]), []);
}

/// Returns a 7-bit SysEx packet of `form` on `group`, carrying `bytes`.
fn sysex(group: u8, form: SysExForm, bytes: &[u8]) -> [u32; 2] {
    let [first, second, ..] = SysEx7::new(group, form, bytes).words();
    [first, second]
}

fn data(messages: &[Message<'_>]) -> Vec<Vec<u8>> {
    messages
        .iter()
        .filter_map(|m| match m {
            Message::SysEx { data, .. } => Some(data.to_vec()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_sysex_comes_whole_once_its_last_packet_does() {
    let mut decoder = Decoder::new();
    let identity = decode(&mut decoder, sysex(0, Complete, &[0x7E, 0x7F, 0x06, 0x01]));
    assert_eq!(data(&identity), [vec![0x7E, 0x7F, 0x06, 0x01]]);
    assert_eq!(
        decode(&mut decoder, sysex(0, Start, &[1, 2, 3, 4, 5, 6])),
        []
    );
    // A clock inside it changes nothing.
    assert_eq!(decode(&mut decoder, [0x10F8_0000, 0]), []);
    assert_eq!(decode(&mut decoder, sysex(0, Continue, &[7, 8])), []);
    let whole = decode(&mut decoder, sysex(0, End, &[9]));
    assert_eq!(data(&whole), [(1..=9).collect::<Vec<u8>>()]);
    assert_eq!(decoder.dropped().sysex, 0);
}

#[test]
fn a_sysex_too_long_cut_short_or_begun_elsewhere_is_dropped_and_counted() {
    let mut decoder = Decoder::with_room(8, 4);
    decode(&mut decoder, sysex(0, Start, &[1, 2, 3]));
    assert_eq!(
        decode(&mut decoder, sysex(0, End, &[4, 5])),
        [],
        "past the buffer"
    );
    assert_eq!(decoder.dropped().sysex, 1);
    // A note on the SysEx's group cuts it short.
    decode(&mut decoder, sysex(0, Start, &[1]));
    decode(&mut decoder, on(60, 0xFFFF));
    assert_eq!(decode(&mut decoder, sysex(0, End, &[2])), []);
    assert_eq!(decoder.dropped().sysex, 2);
    // A SysEx begun on another group while one is under way is dropped.
    decode(&mut decoder, sysex(0, Start, &[1]));
    assert_eq!(decode(&mut decoder, sysex(1, Complete, &[9])), []);
    let whole = decode(&mut decoder, sysex(0, End, &[2]));
    assert_eq!(
        (data(&whole), decoder.dropped().sysex),
        (vec![vec![1, 2]], 3)
    );
}

#[test]
fn each_message_is_one_line_in_musicians_numbers() {
    let lines = [
        (
            on(60, 0xFFFF),
            "note on C4, velocity 1.000, channel 1, group 1, note 0",
        ),
        (
            [0x40B9_4000, 0],
            "controller 64 (Sustain Pedal) 0.000, channel 10, group 1",
        ),
        (
            [0x40E0_0000, u32::MAX],
            "pitch bend +1.000, channel 1, group 1",
        ),
        ([0x40C0_0001, 0], "program 1, bank 0, channel 1, group 1"),
        (
            [0x40A0_3D00, 0],
            "pressure 0.000 for C#4, channel 1, group 1, no note",
        ),
        // A note's controller takes its MIDI 2.0 name, which may not be
        // MIDI 1.0's.
        (
            [0x4000_3C0C, 0x8000_0000],
            "controller 12 (Playing Position) 0.500 for C4, channel 1, group 1, no note",
        ),
        (
            sysex(2, Complete, &[0x7E, 0x7F]),
            "SysEx of 2 bytes: 7E 7F, group 3",
        ),
    ];
    for (words, line) in lines {
        assert_eq!(one(words), line);
    }
    let mut decoder = Decoder::new();
    decode(&mut decoder, on(60, 0xFFFF));
    let ended = decode(&mut decoder, off(60));
    assert_eq!(
        ended[0].to_string(),
        "note off C4, velocity 0.500, channel 1, group 1, note 0"
    );
}

#[test]
fn a_bend_from_midi_1_reads_centred() {
    let mut decoder = Decoder::new();
    let rest = scale::up_14_to_32(0x2000);
    let messages = decode(&mut decoder, [0x40E0_0000, rest]);
    assert!(matches!(messages[0], Message::Bend { value, .. } if value == Centred::CENTRE));
}

/// A key pressed or released, for the model below.
#[derive(Debug, Clone, Copy)]
enum Played {
    On(u8),
    Off(u8),
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/decode.proptest-regressions",
        ))),
        cases: 512,
        ..ProptestConfig::default()
    })]

    /// However keys are pressed and released, a note-off ends exactly the
    /// notes that are sounding on its key, in the order that they began, and
    /// every id is the note's own.
    #[test]
    fn a_note_off_ends_the_notes_its_key_has(
        played in prop::collection::vec(
            prop_oneof![(0_u8..4).prop_map(Played::On), (0_u8..4).prop_map(Played::Off)],
            0..64,
        ),
    ) {
        let mut decoder = Decoder::new();
        let mut model: Vec<(u8, NoteId)> = Vec::new();
        for step in played {
            match step {
                Played::On(key) => {
                    let messages = decode(&mut decoder, on(u32::from(key), 0xFFFF));
                    let id = note_id(&messages[0]);
                    prop_assert!(model.iter().all(|&(_, other)| other != id));
                    model.push((key, id));
                }
                Played::Off(key) => {
                    let ended: Vec<NoteId> =
                        decode(&mut decoder, off(u32::from(key))).iter().map(note_id).collect();
                    let expected: Vec<NoteId> =
                        model.iter().filter(|(k, _)| *k == key).map(|&(_, id)| id).collect();
                    if expected.is_empty() {
                        prop_assert_eq!(ended.len(), 1);
                    } else {
                        prop_assert_eq!(ended, expected);
                    }
                    model.retain(|(k, _)| *k != key);
                }
            }
            prop_assert_eq!(decoder.sounding(), model.len());
        }
    }
}

#[test]
fn a_note_off_keeps_its_attribute_in_and_out() {
    let mut decoder = Decoder::new();
    decode(&mut decoder, on(69, 0xFFFF));
    // A note-off for A4 with the pitch attribute at 69.5.
    let with_pitch = [0x4080_4503, 0x8000_0000 | (69 * 512 + 256)];
    let Message::NoteOff(off) = decode(&mut decoder, with_pitch)[0] else {
        panic!("a note-off");
    };
    assert_eq!(off.attribute(), Some(Attribute::pitch(69.5)));
    let sent = hapto_midi::packets_of([(0, off.into())]);
    assert_eq!(sent[0].words, [0x4080_4503, with_pitch[1], 0, 0]);
    let plain = NoteOn::new(Key::A4, 1.0).off(0.5);
    assert_eq!(plain.attribute(), None);
}
