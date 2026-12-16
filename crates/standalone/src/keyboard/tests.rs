//! The keyboard without its window: what its page posts, the packets that
//! its notes are, their place in a block, and the keys that it lights.

use hapto_host::midi::Key;
use hapto_host::standalone::Port;
use hapto_host::{Event, KeySet, MAX_EVENTS};

use super::{KeysIn, Lights, Link, Note, PLAYED_ROOM, Posted, Sender};

/// A device's note-on for middle C on the first group, at `frame`.
fn device_note(frame: u32) -> Event {
    Event::new(frame, [0x4090_3C00, 0x8000_0000, 0, 0])
}

/// The first packet of a SysEx on the first group that goes on.
const SYSEX_START: [u32; 4] = [0x3016_7E7F, 0x0D70_0200, 0, 0];
/// The packet that ends it.
const SYSEX_END: [u32; 4] = [0x3031_0100, 0, 0, 0];

#[test]
fn the_page_s_messages_are_read_and_any_other_text_is_not() {
    assert_eq!(Posted::read("ready"), Some(Posted::Ready));
    let middle_c = Posted::Note(Note::On(Key::C4));
    assert_eq!(Posted::read("down 60"), Some(middle_c));
    assert_eq!(
        Posted::read("up 69"),
        Some(Posted::Note(Note::Off(Key::A4)))
    );
    for text in ["", "down", "down 128", "down -1", "down c4", "press 60"] {
        assert_eq!(Posted::read(text), None, "{text:?}");
    }
}

#[test]
fn a_key_is_a_midi_2_note_on_the_first_group_s_first_channel() {
    let on = Note::On(Key::C4).words();
    assert_eq!(
        on,
        [0x4090_3C00, 0xCCCC_0000, 0, 0],
        "at 0.8 of the velocity"
    );
    let off = Note::Off(Key::C4).words();
    assert_eq!(off, [0x4080_3C00, 0, 0, 0]);
    assert_eq!(Note::read(on), Some(Note::On(Key::C4)));
    assert_eq!(Note::read(off), Some(Note::Off(Key::C4)));
    // A device's note on any group and channel is a note, and no other
    // message is: a controller, and a MIDI 1.0 packet that nothing upgraded.
    assert_eq!(
        Note::read([0x439A_4500, 0, 0, 0]),
        Some(Note::On(Key::A4)),
        "group 4, channel 11"
    );
    assert_eq!(Note::read([0x40B0_4000, 0xFFFF_FFFF, 0, 0]), None);
    assert_eq!(Note::read([0x2090_3C7F, 0, 0, 0]), None);
}

#[test]
fn a_played_note_comes_first_in_the_next_block_at_frame_0_and_only_once() {
    let link = Link::new();
    let mut keys = KeysIn::new(&link);
    assert!(link.play(Note::On(Key::A4)));
    let (midi, ports) = ([device_note(5)], [Port(3)]);
    let (joined, joined_ports) = keys.join(&midi, &ports);
    let played = Event::new(0, Note::On(Key::A4).words());
    assert_eq!(joined, [played, device_note(5)]);
    assert_eq!(joined_ports, [Port(0), Port(3)], "a port for each packet");
    let (again, _) = keys.join(&midi, &ports);
    assert_eq!(again, midi, "the note went into one block");
}

#[test]
fn a_note_waits_while_a_device_s_sysex_is_under_way_on_the_first_group() {
    let link = Link::new();
    let mut keys = KeysIn::new(&link);
    let start = [Event::new(0, SYSEX_START)];
    assert_eq!(keys.join(&start, &[]).0, start);
    assert!(link.play(Note::On(Key::C4)));
    assert_eq!(keys.join(&[], &[]).0, [], "the note would cut the SysEx");
    let end = [Event::new(0, SYSEX_END)];
    assert_eq!(keys.join(&end, &[]).0, end, "and its last block too");
    let played = Event::new(0, Note::On(Key::C4).words());
    assert_eq!(keys.join(&[], &[]).0, [played]);
}

#[test]
fn notes_wait_for_a_block_with_room_and_take_no_more_than_it_has() {
    let link = Link::new();
    let mut keys = KeysIn::new(&link);
    assert!(link.play(Note::On(Key::C4)));
    assert!(link.play(Note::Off(Key::C4)));
    let full = vec![device_note(0); MAX_EVENTS];
    assert_eq!(keys.join(&full, &[]).0.len(), MAX_EVENTS);
    let one_short = &full[1..];
    let (joined, _) = keys.join(one_short, &[]);
    assert_eq!(joined.len(), MAX_EVENTS);
    assert_eq!(joined[0].words, Note::On(Key::C4).words());
    let (rest, _) = keys.join(&[], &[]);
    assert_eq!(rest, [Event::new(0, Note::Off(Key::C4).words())]);
}

#[test]
fn a_note_off_that_finds_the_ring_full_is_sent_once_it_fits() {
    let link = Link::new();
    let mut keys = KeysIn::new(&link);
    let mut sender = Sender::new(link);
    for _ in 0..PLAYED_ROOM {
        sender.play(Note::On(Key::A4));
    }
    sender.play(Note::Off(Key::C4));
    sender.settle();
    let on = Event::new(0, Note::On(Key::A4).words());
    assert_eq!(
        keys.join(&[], &[]).0,
        vec![on; PLAYED_ROOM],
        "it didn't fit"
    );
    sender.settle();
    let off = Event::new(0, Note::Off(Key::C4).words());
    assert_eq!(keys.join(&[], &[]).0, [off]);
    sender.settle();
    assert_eq!(keys.join(&[], &[]).0, [], "and it is sent once");
}

#[test]
fn a_key_pressed_again_gets_its_owed_note_off_first() {
    let link = Link::new();
    let mut keys = KeysIn::new(&link);
    let mut sender = Sender::new(link);
    for _ in 0..PLAYED_ROOM {
        sender.play(Note::On(Key::A4));
    }
    sender.play(Note::Off(Key::C4));
    sender.play(Note::On(Key::C4));
    assert_eq!(keys.join(&[], &[]).0.len(), PLAYED_ROOM, "neither fit");
    sender.play(Note::On(Key::C4));
    let off = Event::new(0, Note::Off(Key::C4).words());
    let on = Event::new(0, Note::On(Key::C4).words());
    assert_eq!(keys.join(&[], &[]).0, [off, on]);
}

#[test]
fn a_new_stream_starts_with_no_note_waiting() {
    let link = Link::new();
    assert!(link.play(Note::On(Key::C4)));
    let mut keys = KeysIn::new(&link);
    assert_eq!(keys.join(&[], &[]).0, [], "no stream took it in time");
}

#[test]
fn the_main_thread_hears_the_notes_that_a_device_played() {
    let link = Link::new();
    let mut keys = KeysIn::new(&link);
    let controller = Event::new(0, [0x40B0_4000, 0xFFFF_FFFF, 0, 0]);
    let off = Event::new(9, [0x4080_3C00, 0, 0, 0]);
    let _joined = keys.join(&[device_note(0), controller, off], &[]);
    let mut heard = Vec::new();
    link.heard(|note| heard.push(note));
    assert_eq!(heard, [Note::On(Key::C4), Note::Off(Key::C4)]);
    link.heard(|note| heard.push(note));
    assert_eq!(heard.len(), 2, "each note once");
}

#[test]
fn a_key_that_is_down_already_plays_no_second_note() {
    let mut lights = Lights::default();
    assert!(lights.play(Note::On(Key::C4)));
    assert!(
        !lights.play(Note::On(Key::C4)),
        "the system repeats a held key"
    );
    assert!(lights.play(Note::Off(Key::C4)));
    assert!(!lights.play(Note::Off(Key::C4)));
}

#[test]
fn the_page_is_told_its_own_keys_and_a_device_s_when_they_change() {
    let set = |keys: &[Key]| keys.iter().copied().collect::<KeySet>();
    let mut lights = Lights::default();
    assert_eq!(lights.changed(), Some(KeySet::EMPTY), "a new page is told");
    assert_eq!(lights.changed(), None);
    lights.play(Note::On(Key::C4));
    lights.hear(Note::On(Key::A4));
    assert_eq!(lights.changed(), Some(set(&[Key::C4, Key::A4])));
    assert_eq!(lights.changed(), None);
    // A close lets go of the keyboard's own keys, and a device's stay lit.
    assert_eq!(lights.release(), set(&[Key::C4]));
    assert_eq!(lights.changed(), Some(set(&[Key::A4])));
    lights.hear(Note::Off(Key::A4));
    assert_eq!(lights.changed(), Some(KeySet::EMPTY));
    // A page that loads again shows nothing, so it is told again.
    lights.forget_shown();
    assert_eq!(lights.changed(), Some(KeySet::EMPTY));
}
