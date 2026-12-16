//! The Drawbar Organ Profile: its ID, its levels and its details reply.

use hapto_ci::profiles::DataError;
use hapto_ci::profiles::drawbar_organ::{self, DETAILS, Details, Features, LEVEL_EXTENDED};
use hapto_ci::{Body, level};

use crate::{read, sysex, written};

#[test]
fn the_id_levels_and_target_are_the_profile_s_table_4_and_section_4_2() {
    assert_eq!(drawbar_organ::ID.0, [0x7E, 0x20, 0x01, 0x01, 0x01]);
    assert_eq!(drawbar_organ::ID.with_level(LEVEL_EXTENDED).level(), 0x02);
    assert_eq!(level::HIGHEST, 0x7F);
    assert_eq!(DETAILS, 0x01);
}

#[test]
fn the_features_reply_reads_as_table_5_and_writes_back() {
    // The soft pedal, the percussion and the crosstalk.
    let wire = sysex(
        0x29,
        &[0x7E, 0x20, 0x01, 0x01, 0x01, 0x01, 0x01, 0x00, 0x15],
    );
    let Body::DetailsReply {
        profile,
        target: DETAILS,
        data,
    } = read(&wire)
    else {
        panic!("not a reply to target 0x01");
    };
    assert_eq!(profile, drawbar_organ::ID);
    let details = Details::read(data).unwrap();
    assert_eq!(
        details.features,
        Features::SOFT_PEDAL | Features::PERCUSSION | Features::CROSSTALK
    );
    let bytes = details.to_bytes();
    assert_eq!(
        written(Body::DetailsReply {
            profile,
            target: DETAILS,
            data: &bytes,
        }),
        wire
    );
}

#[test]
fn each_feature_is_its_bit_of_table_5() {
    for (feature, bit) in [
        (Features::SOFT_PEDAL, 0),
        (Features::VIBRATO_CHORUS, 1),
        (Features::PERCUSSION, 2),
        (Features::KEY_CLICK, 3),
        (Features::CROSSTALK, 4),
    ] {
        assert_eq!(Details { features: feature }.to_bytes(), [1 << bit]);
    }
}

#[test]
fn reserved_bits_and_a_later_revision_s_bytes_are_kept_or_ignored() {
    // Bits 5 and 6 are reserved for later features, and so is any later byte.
    let details = Details::read(&[0x60, 0x7F]).unwrap();
    assert_eq!(details.features.bits(), 0x60);
    assert_eq!(details.to_bytes(), [0x60]);
    assert_eq!(Details::read(&[]), Err(DataError::Short));
    assert_eq!(Details::read(&[0x80]), Err(DataError::NotSevenBit));
    assert_eq!(Features::from_bits(0x80), None);
}
