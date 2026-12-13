//! The Default Drum Note Map Profile: its ID, its tables and its details
//! reply, in each of the three lengths that its specification gives.

use hapto_ci::Body;
use hapto_ci::profiles::DataError;
use hapto_ci::profiles::drum_map::{
    self, DETAILS, Details, EXCLUSIVE, FIRST, Features, LAST, NAMES, PANS, Sounds,
};

use crate::{read, sysex, written};

/// The profile, target 0x01 and a length, before a reply's data.
fn reply(len: u8, data: &[u8]) -> Vec<u8> {
    let mut body = vec![0x7E, 0x20, 0x03, 0x01, 0x01, 0x01, len, 0x00];
    body.extend(data);
    sysex(0x29, &body)
}

#[test]
fn the_id_and_target_are_the_profile_s_table_4_and_table_9() {
    assert_eq!(drum_map::ID.0, [0x7E, 0x20, 0x03, 0x01, 0x01]);
    assert_eq!(DETAILS, 0x01);
    assert_eq!((FIRST, LAST), (27, 88));
}

#[test]
fn the_ten_bytes_of_table_11_read_and_write_back() {
    // Per-note controllers, then the kick (36, byte 3 bit 2), the snare (38,
    // byte 3 bit 4), the hi-hats (42, 44 and 46, byte 4 bits 1, 3 and 5) and
    // the applause (88, byte 10 bit 5).
    let data = [0x01, 0x00, 0x14, 0x2A, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20];
    let wire = reply(10, &data);
    let Body::DetailsReply {
        profile,
        target: DETAILS,
        data: read_data,
    } = read(&wire)
    else {
        panic!("not a reply to target 0x01");
    };
    assert_eq!(profile, drum_map::ID);
    let details = Details::read(read_data).unwrap();
    assert_eq!(details.features, Features::PER_NOTE_CONTROLLERS);
    assert_eq!(
        details.sounds.notes().collect::<Vec<_>>(),
        [36, 38, 42, 44, 46, 88]
    );
    let bytes = details.to_bytes();
    assert_eq!(bytes, data);
    assert_eq!(
        written(Body::DetailsReply {
            profile: drum_map::ID,
            target: DETAILS,
            data: &bytes,
        }),
        wire
    );
}

#[test]
fn a_reply_of_11_or_20_bytes_as_table_10_gives_them_reads_the_same() {
    let data = [0x03, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x7F, 0x3F];
    let ten = Details::read(&data).unwrap();
    assert_eq!(ten.sounds, Sounds::ALL);
    assert_eq!(
        ten.features,
        Features::PER_NOTE_CONTROLLERS | Features::KEY_BASED_SYSEX
    );
    // Table 10's row says 11 bytes, and its length field says 0x14, 20.
    for len in [11, 20] {
        let mut padded = data.to_vec();
        padded.resize(len, 0);
        let wire = reply(len as u8, &padded);
        let Body::DetailsReply { data, .. } = read(&wire) else {
            panic!("not a details reply");
        };
        assert_eq!(data.len(), len);
        assert_eq!(Details::read(data).unwrap(), ten);
    }
}

#[test]
fn each_note_is_the_bit_that_table_5_gives_it() {
    for note in FIRST..=LAST {
        let offset = usize::from(note - FIRST);
        let bytes = Details {
            features: Features::NONE,
            sounds: Sounds::NONE.with(note),
        }
        .to_bytes();
        let mut expected = [0; Details::LEN];
        // Table 5's byte, from 1, and bit.
        let (byte, bit) = (2 + offset / 7, offset % 7);
        expected[byte - 1] = 1 << bit;
        assert_eq!(bytes, expected, "note {note}");
    }
    // A few rows of Table 5, as the table prints them.
    for (note, byte, bit) in [(27, 2, 0), (34, 3, 0), (44, 4, 3), (71, 8, 2), (88, 10, 5)] {
        let bytes = Details {
            features: Features::NONE,
            sounds: Sounds::NONE.with(note),
        }
        .to_bytes();
        assert_eq!(bytes[byte - 1], 1 << bit, "note {note}");
    }
}

#[test]
fn the_reserved_bits_are_kept_and_notes_outside_the_map_have_no_sound() {
    // Bit 6 of byte 1 and of byte 10, which Table 11 reserves.
    let data = [0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0x40];
    let details = Details::read(&data).unwrap();
    assert_eq!(details.sounds.notes().count(), 0);
    assert_eq!(details.to_bytes(), data);
    assert!(!Sounds::ALL.contains(26));
    assert!(!Sounds::ALL.contains(89));
    assert_eq!(Sounds::ALL.notes().count(), 62);
    assert_eq!(Sounds::NONE.checked_with(26), None);
    assert_eq!(Sounds::NONE.checked_with(89), None);
    assert_eq!(Sounds::from_bits(1 << 63), None);
    assert_eq!(Features::from_bits(0x80), None);
}

#[test]
#[should_panic(expected = "the drum map's notes are 27 to 88")]
fn a_note_outside_the_map_panics_in_with() {
    let _ = Sounds::NONE.with(89);
}

#[test]
fn a_short_or_eight_bit_reply_does_not_read() {
    assert_eq!(Details::read(&[0x01; 9]), Err(DataError::Short));
    let mut data = [0; 10];
    data[4] = 0x80;
    assert_eq!(Details::read(&data), Err(DataError::NotSevenBit));
}

#[test]
fn the_tables_name_each_note_and_its_set() {
    // Table 5's rows at either end and at each set.
    let name = |note: u8| NAMES[usize::from(note - FIRST)];
    let pan = |note: u8| PANS[usize::from(note - FIRST)];
    assert_eq!((name(27), pan(27)), ("High Q", -23));
    assert_eq!((name(36), pan(36)), ("Bass Drum 1", 0));
    assert_eq!((name(42), pan(42)), ("Closed Hi-hat", 32));
    assert_eq!((name(47), pan(47)), ("Low-Mid Tom", 10));
    assert_eq!((name(70), pan(70)), ("Maracas", -63));
    assert_eq!((name(84), pan(84)), ("Bell Tree", 60));
    assert_eq!((name(88), pan(88)), ("Applause", 0));
    // The section after Table 5 lists the sets, as MES 1 to 7.
    let sets: Vec<Vec<&str>> = EXCLUSIVE
        .iter()
        .map(|set| set.iter().map(|&note| name(note)).collect())
        .collect();
    assert_eq!(
        sets,
        [
            vec!["Closed Hi-hat", "Pedal Hi-hat", "Open Hi-hat"],
            vec!["Short Whistle", "Long Whistle"],
            vec!["Short Guiro", "Long Guiro"],
            vec!["Mute Cuica", "Open Cuica"],
            vec!["Mute Triangle", "Open Triangle"],
            vec!["Mute Surdo", "Open Surdo"],
            vec!["Scratch Push", "Scratch Pull"],
        ]
    );
    // Each set's sounds pan alike.
    for set in EXCLUSIVE {
        assert!(set.iter().all(|&note| pan(note) == pan(set[0])), "{set:?}");
    }
}
