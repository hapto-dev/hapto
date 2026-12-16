//! The Note-On Orchestral Articulation Profile: its ID and its two details
//! replies.

use hapto_ci::profiles::DataError;
use hapto_ci::profiles::orchestral::{self, CUSTOM, Custom, DETAILS, Details, Features};
use hapto_ci::{Body, WriteError};

use crate::{read, sysex, written};

/// Returns the bytes of a details reply from the device: the profile, the
/// target, the length and `data`.
fn reply(target: u8, data: &[u8]) -> Vec<u8> {
    let len = u16::try_from(data.len()).unwrap();
    let mut body = vec![0x7E, 0x21, 0x01, 0x01, 0x01, target];
    body.extend([(len & 0x7F) as u8, (len >> 7) as u8]);
    body.extend(data);
    sysex(0x29, &body)
}

#[test]
fn the_id_and_targets_are_the_profile_s_table_4_and_section_10() {
    assert_eq!(orchestral::ID.0, [0x7E, 0x21, 0x01, 0x01, 0x01]);
    assert_eq!((DETAILS, CUSTOM), (0x01, 0x40));
}

#[test]
fn a_reply_to_target_0x01_reads_as_tables_21_to_23_and_writes_back() {
    // Table 21's bitmap, the mutes and note off velocity, then Table 22's
    // eight declarations of 16 bytes, each subclass from 0x0 (Table 23).
    let mut data = vec![0b000_1011, 0x00];
    for classification in 0..8u8 {
        data.extend((0..16u8).map(|subclass| (classification + subclass) % 17));
    }
    assert_eq!(data.len(), Details::LEN);
    // Target 0x01, then a length of 130, 0x02 0x01 lowest first.
    let wire = reply(DETAILS, &data);
    assert_eq!(&wire[18..21], &[0x01, 0x02, 0x01]);
    let Body::DetailsReply {
        profile,
        target: DETAILS,
        data: read_data,
    } = read(&wire)
    else {
        panic!("not a reply to target 0x01");
    };
    assert_eq!(profile, orchestral::ID);
    let details = Details::read(read_data).unwrap();
    assert_eq!(
        details.features,
        Features::MUTE_TYPE | Features::MUTE_AMOUNT | Features::NOTE_OFF_VELOCITY
    );
    for (classification, row) in details.variations.iter().enumerate() {
        for (subclass, &count) in row.iter().enumerate() {
            assert_eq!(usize::from(count), (classification + subclass) % 17);
        }
    }
    let bytes = details.to_bytes().unwrap();
    assert_eq!(bytes.as_slice(), data.as_slice());
    assert_eq!(
        written(Body::DetailsReply {
            profile: orchestral::ID,
            target: DETAILS,
            data: &bytes,
        }),
        wire
    );
}

#[test]
fn each_feature_is_its_bit_of_table_21_and_the_second_byte_holds_bits_7_to_13() {
    for (feature, bit) in [
        (Features::MUTE_TYPE, 0),
        (Features::MUTE_AMOUNT, 1),
        (Features::PLAYING_POSITION, 2),
        (Features::NOTE_OFF_VELOCITY, 3),
        (Features::CUSTOM_SOUNDS, 4),
    ] {
        let details = Details {
            features: feature,
            ..Details::default()
        };
        assert_eq!(&details.to_bytes().unwrap()[..2], &[1 << bit, 0x00]);
    }
    // Bit 13, which Figure 7 puts in the second byte's bit 6, is reserved and
    // kept.
    let mut data = [0; Details::LEN];
    data[1] = 0x40;
    let details = Details::read(&data).unwrap();
    assert_eq!(details.features.bits(), 1 << 13);
    assert_eq!(details.to_bytes().unwrap(), data);
    assert_eq!(Features::from_bits(1 << 13).unwrap().bits(), 1 << 13);
    assert_eq!(Features::from_bits(1 << 14), None);
}

#[test]
fn a_reply_to_target_0x40_reads_as_tables_24_and_25_and_writes_back() {
    // Six declarations, for classifications 0x1A to 0x1F.
    let mut data = vec![0; Custom::LEN];
    data[0xF] = 16;
    data[5 * 16] = 3;
    let wire = reply(CUSTOM, &data);
    let Body::DetailsReply {
        target: CUSTOM,
        data: read_data,
        ..
    } = read(&wire)
    else {
        panic!("not a reply to target 0x40");
    };
    let custom = Custom::read(read_data).unwrap();
    assert_eq!(custom.variations[0][0xF], 16);
    assert_eq!(custom.variations[5][0x0], 3);
    let bytes = custom.to_bytes().unwrap();
    assert_eq!(bytes.as_slice(), data.as_slice());
    assert_eq!(
        written(Body::DetailsReply {
            profile: orchestral::ID,
            target: CUSTOM,
            data: &bytes,
        }),
        wire
    );
}

#[test]
fn a_count_past_16_is_kept_and_one_past_127_is_refused() {
    let mut custom = Custom::default();
    custom.variations[2][3] = 17;
    let bytes = custom.to_bytes().unwrap();
    assert_eq!(Custom::read(&bytes).unwrap(), custom);
    custom.variations[2][3] = 128;
    assert_eq!(custom.to_bytes(), Err(WriteError::NotSevenBit));
    let mut details = Details::default();
    details.variations[7][15] = 17;
    let bytes = details.to_bytes().unwrap();
    assert_eq!(Details::read(&bytes).unwrap(), details);
    details.variations[7][15] = 128;
    assert_eq!(details.to_bytes(), Err(WriteError::NotSevenBit));
}

#[test]
fn a_longer_reply_of_a_later_revision_reads_its_first_130_bytes() {
    // The note below Table 22: classifications 0x18 and 0x19 may join the
    // reply, 16 bytes each.
    let mut data = vec![0x01, 0x00];
    data.extend([1; 128]);
    data.extend([2; 32]);
    let details = Details::read(&data).unwrap();
    assert_eq!(details.features, Features::MUTE_TYPE);
    assert_eq!(details.variations, [[1; 16]; 8]);
    assert_eq!(
        details.to_bytes().unwrap().as_slice(),
        &data[..Details::LEN]
    );
}

#[test]
fn a_short_or_eight_bit_reply_does_not_read_and_extra_bytes_are_ignored() {
    let data = [0; Details::LEN + 1];
    assert_eq!(
        Details::read(&data[..Details::LEN - 1]),
        Err(DataError::Short)
    );
    assert_eq!(Details::read(&data).unwrap(), Details::default());
    assert_eq!(
        Custom::read(&data[..Custom::LEN - 1]),
        Err(DataError::Short)
    );
    let mut eight = [0; Custom::LEN];
    eight[95] = 0x80;
    assert_eq!(Custom::read(&eight), Err(DataError::NotSevenBit));
}
