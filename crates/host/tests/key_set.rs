//! A key set: what a page reads of it, and that a tracker's held notes make
//! one. The bindings' type for it is checked in `values.rs`.

use hapto_host::KeySet;
use hapto_host::midi::{Key, Message, NoteOff, NoteOn, NoteTracker};

/// The key with this number.
fn key(number: u8) -> Key {
    Key::new(number).expect("a key number")
}

#[test]
fn the_page_reads_the_key_numbers_lowest_first() {
    let keys: KeySet = [127, 0, 64].map(key).into_iter().collect();
    let page = serde_json::to_value(keys).expect("JSON");
    assert_eq!(page, serde_json::json!([0, 64, 127]));
    let none = serde_json::to_value(KeySet::EMPTY).expect("JSON");
    assert_eq!(none, serde_json::json!([]));
}

#[test]
fn a_key_goes_in_once_and_comes_out_once() {
    let mut keys = KeySet::default();
    assert_eq!(keys, KeySet::EMPTY);
    assert!(keys.insert(Key::C4));
    assert!(!keys.insert(Key::C4), "it was in the set already");
    assert!(keys.contains(Key::C4) && !keys.contains(Key::A4));
    assert_eq!(keys.iter().collect::<Vec<_>>(), [Key::C4]);
    assert!(keys.remove(Key::C4));
    assert!(!keys.remove(Key::C4), "it was out of the set already");
    assert_eq!(keys, KeySet::EMPTY);
}

#[test]
fn every_key_has_a_bit_of_its_own() {
    let all: KeySet = (0..128).map(key).collect();
    assert_eq!(all.iter().count(), 128);
    for number in 0..128 {
        let mut keys = all;
        assert!(keys.remove(key(number)));
        assert_eq!(keys.iter().count(), 127, "key {number} took one key out");
    }
}

#[test]
fn a_failed_assert_shows_the_key_numbers() {
    let keys: KeySet = [Key::A4, Key::C4].into_iter().collect();
    assert_eq!(format!("{keys:?}"), "{60, 69}");
}

#[test]
fn a_tracker_s_held_notes_make_the_set_and_a_released_key_leaves_it() {
    let mut notes = NoteTracker::new(16);
    for key in [Key::A4, Key::C4] {
        notes.handle(&Message::NoteOn(NoteOn::new(key, 1.0)), |_| {});
    }
    notes.handle(&Message::NoteOff(NoteOff::new(Key::A4, 0.0)), |_| {});
    let keys: KeySet = notes.held().map(|note| note.on.key).collect();
    assert_eq!(keys.iter().collect::<Vec<_>>(), [Key::C4]);
}
