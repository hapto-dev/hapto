//! Tests what a plugin sends:
//! - A note moved to another key, with its pitch.
//! - A pitch or a velocity of NaN.
//! - A note of the plugin's own beside the host's.
//! - A SysEx, whole or not at all.
//! - The bend range at its edges.
//! - A registered controller that holds a number, such as the coarse tuning.
//! - Refusing a controller that could never be read.
//! - A parameter number, as its own message and as four controllers.

use hapto_midi::controller::{COARSE_TUNING, Controller};
use hapto_midi::{
    Centred, Channel, Decoder, Group, Key, Message, MidiOut, NoteId, NoteKey, NoteOn, Pitch,
};
use hapto_ump::{ChannelMessage, Downgrade, Event, EventList, Midi1Message};

/// Returns the lines of what `send` sent, decoded again, and its drops.
fn sent(room: usize, send: impl FnOnce(&mut MidiOut<'_>)) -> (Vec<String>, u32) {
    let mut packets = EventList::with_capacity(room);
    let mut out = MidiOut::new(&mut packets);
    send(&mut out);
    let dropped = out.dropped();
    let mut decoder = Decoder::new();
    let lines = packets
        .as_slice()
        .iter()
        .flat_map(|event| {
            decoder
                .decode(event)
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    (lines, dropped)
}

/// Returns the note-on that `words` decodes to.
fn note_on(words: [u32; 2]) -> NoteOn {
    let event = Event::new(0, [words[0], words[1], 0, 0]);
    match Decoder::new().decode(&event).next() {
        Some(Message::NoteOn(on)) => on,
        other => panic!("not a note-on: {other:?}"),
    }
}

#[test]
fn a_note_moved_to_another_key_moves_its_own_pitch_with_it() {
    // A4 a quarter tone sharp, in MIDI 2.0's 7.9 fixed-point pitch
    // attribute, where a key is 512.
    let a4 = note_on([0x4090_4503, 0xFFFF_0000 | 69 << 9 | 0x100]);
    assert_eq!(a4.pitch().semitones(), 69.5);
    let e5_key = Key::new(76).expect("a key");
    let e5 = a4.with_key(e5_key);
    assert_eq!(
        (e5.key, e5.pitch().semitones(), e5.id),
        (e5_key, 76.5, a4.id)
    );
    // It goes out with its pitch moved too.
    let (lines, _) = sent(4, |out| out.send(0, e5));
    let sounded = lines.first().cloned().unwrap_or_default();
    assert!(sounded.contains("E5"), "{sounded}");
    // A note with no pitch of its own sounds at its key.
    let plain = NoteOn::new(Key::C4, 1.0).with_key(Key::new(48).expect("a key"));
    assert_eq!(plain.pitch().semitones(), 48.0);
}

#[test]
fn a_nan_pitch_is_the_key_s_own_and_a_nan_velocity_the_one_of_no_velocity() {
    // A4 at a pitch of NaN sounds at A4, in its note-on and in its pitch.
    let note = NoteOn::new(Key::A4, 1.0).with_pitch(Pitch::new(f32::NAN));
    assert_eq!(note.pitch(), Pitch::from(Key::A4));
    let mut packets = EventList::with_capacity(4);
    let mut out = MidiOut::new(&mut packets);
    out.send(0, note);
    let pitch = Pitch::new(f32::NAN);
    out.send(
        1,
        Message::NotePitch {
            note: NoteKey::new(Key::A4),
            pitch,
        },
    );
    // A velocity of NaN goes out as a MIDI 1.0 sender's 64 does.
    out.send(2, NoteOn::new(Key::A4, f32::NAN));
    out.send(3, NoteOn::new(Key::A4, 1.0).off(f32::NAN));
    let words: Vec<[u32; 2]> = packets
        .as_slice()
        .iter()
        .map(|event| [event.words[0], event.words[1]])
        .collect();
    assert_eq!(
        words,
        [
            // No pitch attribute, so the note sounds at its key.
            [0x4090_4500, 0xFFFF_0000],
            // Absolute pitch, in 7.25 fixed point, at the key.
            [0x4000_4503, 69 << 25],
            [0x4090_4500, 0x8000_0000],
            [0x4080_4500, 0x8000_0000],
        ]
    );
}

#[test]
fn a_note_of_the_plugins_own_never_meets_a_hosts_or_a_made_up_one() {
    let made_up = note_on([0x4090_3C00, 0xFFFF_0000]).id;
    let own = NoteId::own(made_up.get() & 0x3FFF_FFFF);
    assert!(!own.is_hosts());
    assert_ne!(own, made_up);
    assert_ne!(own, NoteId::hosts(own.get()));
    assert_eq!(NoteId::own(3).to_string(), "plugin's note 3");
    // A chord's fifth, beside the host's note, under an id of its own.
    let root = NoteOn::new(Key::C4, 1.0).with_id(NoteId::hosts(7));
    let fifth = root
        .with_key(Key::new(67).expect("a key"))
        .with_id(NoteId::own(1));
    assert_ne!(root.id, fifth.id);
}

#[test]
fn a_sysex_goes_out_whole_or_not_at_all() {
    let (group, data) = (Group::FIRST, [0x7D_u8; 20]);
    // Four packets of six bytes, with room for three.
    let (lines, dropped) = sent(3, |out| out.send(0, Message::SysEx { group, data: &data }));
    assert_eq!(
        (lines.len(), dropped),
        (0, 1),
        "nothing half sent, one dropped"
    );
    // Room for all four.
    let (lines, dropped) = sent(4, |out| out.send(0, Message::SysEx { group, data: &data }));
    assert_eq!((lines.len(), dropped), (1, 0));
}

#[test]
fn a_bend_range_carries_its_cents_and_a_nan_is_none() {
    let range = |semitones: f32| {
        let message = Message::BendRange {
            group: Group::FIRST,
            channel: Channel::FIRST,
            semitones,
        };
        let mut packets = EventList::with_capacity(4);
        MidiOut::new(&mut packets).send(0, message);
        match Decoder::new().decode(&packets.as_slice()[0]).next() {
            Some(Message::BendRange { semitones, .. }) => semitones,
            other => panic!("not a bend range: {other:?}"),
        }
    };
    assert_eq!(range(12.5), 12.5);
    // As registered parameter 0 scales up, with no low bits of its own.
    let mut packets = EventList::with_capacity(4);
    let message = Message::BendRange {
        group: Group::FIRST,
        channel: Channel::FIRST,
        semitones: 127.99,
    };
    MidiOut::new(&mut packets).send(0, message);
    let sent = packets.as_slice()[0]
        .channel_voice()
        .map(|voice| voice.message);
    let bits = hapto_ump::scale::extend_14_to_32(127 << 7 | 99);
    assert_eq!(
        sent,
        Some(hapto_ump::ChannelMessage::RegisteredController {
            bank: 0,
            index: 0,
            value: bits
        })
    );
    assert_eq!(range(1.999), 2.0, "100 cents carry to the next semitone");
    assert_eq!(range(f32::NAN), 0.0);
    assert_eq!(range(500.0), 127.99, "held to the most MIDI carries");
}

#[test]
#[should_panic(expected = "the pitch bend's range")]
fn a_registered_controller_on_the_bend_range_is_refused() {
    let _never_reads = Controller::<f32>::registered(0, 0, 0.0);
}

/// Returns the MIDI 1.0 controllers, as (controller, value), that `messages`
/// go out as once a plugin sends them and the downgrade takes them.
fn to_midi_1(messages: &[Message<'_>]) -> Vec<(u8, u8)> {
    let mut packets = EventList::with_capacity(16);
    let mut out = MidiOut::new(&mut packets);
    for message in messages {
        out.send(0, *message);
    }
    let mut midi_1 = EventList::with_capacity(16);
    let lost = Downgrade::block(packets.as_slice(), &mut midi_1);
    assert_eq!(lost, 0);
    midi_1
        .as_slice()
        .iter()
        .filter_map(|event| match event.midi1_voice()?.message {
            Midi1Message::ControlChange { controller, value } => Some((controller, value)),
            _ => None,
        })
        .collect()
}

/// Returns the 32 bits that `message`, a registered controller, goes out with.
fn registered_bits(message: Message<'_>) -> u32 {
    let mut packets = EventList::with_capacity(4);
    MidiOut::new(&mut packets).send(0, message);
    match packets.as_slice()[0].channel_voice().map(|v| v.message) {
        Some(ChannelMessage::RegisteredController { value, .. }) => value,
        other => panic!("not a registered controller: {other:?}"),
    }
}

/// MIDI 2.0 reads the coarse tuning, the tuning program and bank and MPE's
/// member channels from the top 7 bits alone.
#[test]
fn a_registered_controller_that_holds_a_number_goes_out_with_it_in_its_top_7_bits() {
    let (group, channel) = (Group::FIRST, Channel::FIRST);
    for index in 2..=7 {
        for number in 0..128_u8 {
            let bits = registered_bits(Message::Registered {
                group,
                channel,
                bank: 0,
                index,
                value: f32::from(number) / 128.0,
            });
            assert_eq!(bits, u32::from(number) << 25, "controller {index}");
        }
    }
    let semitones =
        |semitones: f32| COARSE_TUNING.message(group, channel, Centred::new(semitones / 64.0));
    assert_eq!(registered_bits(semitones(-64.0)) >> 25, 0);
    assert_eq!(registered_bits(semitones(63.0)) >> 25, 127);
    assert_eq!(
        registered_bits(semitones(64.0)) >> 25,
        127,
        "held to the most"
    );
    // An octave up, to a MIDI 1.0 synth: data entry 64 + 12, and nothing below.
    assert_eq!(
        to_midi_1(&[semitones(12.0)]),
        [(101, 0), (100, 2), (6, 76), (38, 0)]
    );
}

#[test]
fn a_parameter_number_goes_out_as_its_own_message_and_not_as_four_controllers() {
    let (group, channel) = (Group::FIRST, Channel::FIRST);
    // As its own message, it goes out as MIDI 1.0's four controllers.
    let assignable = Message::Assignable {
        group,
        channel,
        bank: 1,
        index: 2,
        value: 1.0,
    };
    assert_eq!(
        to_midi_1(&[assignable]),
        [(99, 1), (98, 2), (6, 127), (38, 127)]
    );
    // Spelled as four control changes, each data entry goes out after the
    // null number, so the value sets no number.
    let control = |controller, value| Message::Control {
        group,
        channel,
        controller,
        value,
    };
    let four = [
        control(101, 0.0),
        control(100, 0.0),
        control(6, 12.0 / 127.0),
        control(38, 0.0),
    ];
    assert_eq!(
        to_midi_1(&four),
        [
            (101, 0),
            (100, 0),
            (101, 127),
            (100, 127),
            (6, 12),
            (101, 127),
            (100, 127),
            (38, 0),
        ]
    );
}
