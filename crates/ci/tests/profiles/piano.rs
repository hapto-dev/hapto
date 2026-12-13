//! The Piano Profile: its ID, its details reply and its velocity curves.

use hapto_ci::profiles::DataError;
use hapto_ci::profiles::piano::{
    self, Command, Count, Curve, DETAILS, Details, Features, Parts, Points, Receiver, Sender,
};
use hapto_ci::{Body, WriteError, level};

use crate::common::PIANO_DETAILS;
use crate::{read, sysex, written};

/// Each feature, with the byte of the profile's Table 23 that carries it for a
/// sender, from 1, and its bit. A receiver's byte is 12 later.
const FEATURES: [(Features, usize, u8); 49] = [
    (Features::KEY_VELOCITY, 2, 0),
    (Features::NOTE_OFF_VELOCITY, 2, 1),
    (Features::HALF_PEDAL, 2, 2),
    (Features::SOSTENUTO, 2, 3),
    (Features::UNA_CORDA, 2, 4),
    (Features::CONTINUOUS_UNA_CORDA, 2, 5),
    (Features::VOLUME, 2, 6),
    (Features::EXPRESSION, 3, 0),
    (Features::RELEASE_TIME, 3, 1),
    (Features::BRIGHTNESS, 3, 2),
    (Features::ALL_SOUND_OFF, 3, 3),
    (Features::RESET_ALL_CONTROLLERS, 3, 4),
    (Features::ALL_NOTES_OFF, 3, 5),
    (Features::PIANO_SIZE, 4, 0),
    (Features::PIANO_TYPE, 4, 1),
    (Features::SCALE_TUNING, 4, 2),
    (Features::SCALE_TONIC, 4, 3),
    (Features::MINIMUM_VELOCITY, 4, 4),
    (Features::DYNAMIC_RANGE, 4, 5),
    (Features::REVERB_TYPE, 4, 6),
    (Features::LID_POSITION, 5, 0),
    (Features::RENDERING_DELAY, 5, 1),
    (Features::SOUND_GENERATOR, 5, 2),
    (Features::HIGHEST_DAMPER, 5, 3),
    (Features::SORDINO, 6, 0),
    (Features::STRETCH_TUNING, 6, 1),
    (Features::UNISON_WIDTH, 6, 2),
    (Features::PEDAL_NOISE, 6, 3),
    (Features::DAMPER_NOISE, 6, 4),
    (Features::HAMMER_THUMP, 6, 5),
    (Features::KEY_RELEASE_NOISE, 6, 6),
    (Features::KEY_DOWN_NOISE, 7, 0),
    (Features::HAMMER_HARDNESS, 7, 1),
    (Features::SOUNDBOARD_RESONANCE, 7, 2),
    (Features::STRING_RESONANCE, 7, 3),
    (Features::VELOCITY_CURVE_OFFSET, 7, 4),
    (Features::FIXED_VELOCITY, 7, 5),
    (Features::REVERB_SEND, 7, 6),
    (Features::KEY_POSITION, 8, 0),
    (Features::HAMMER_POSITION, 8, 1),
    (Features::DAMPER_POSITION, 8, 2),
    (Features::DESCRIPTION, 9, 0),
    (Features::GET_CURVE, 10, 0),
    (Features::GET_9_POINTS, 10, 1),
    (Features::GET_129_POINTS, 10, 2),
    (Features::GET_1025_POINTS, 10, 3),
    (Features::SET_9_POINTS, 10, 4),
    (Features::SET_129_POINTS, 10, 5),
    (Features::SET_1025_POINTS, 10, 6),
];

/// The default curve in 9 points, which plays each velocity as it's received
/// (the profile's Figure 11).
const DEFAULT_9: [u16; 9] = [
    0x0000, 0x2000, 0x4000, 0x6000, 0x8000, 0xA000, 0xC000, 0xE000, 0xFFFF,
];

/// Returns the bytes of a point, three for each velocity.
fn point_bytes(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|&value| {
            [
                (value & 0x7F) as u8,
                (value >> 7 & 0x7F) as u8,
                (value >> 14) as u8,
            ]
        })
        .collect()
}

#[test]
fn the_id_is_the_piano_profile_s_table_5() {
    assert_eq!(piano::ID.0, [0x7E, 0x20, 0x00, 0x01, 0x01]);
    assert_eq!(piano::ID, crate::common::PIANO);
    assert_eq!(piano::ID.with_level(level::PARTIAL).level(), 0x00);
    assert_eq!(DETAILS, 0x40);
}

#[test]
fn the_details_inquiry_of_table_21_names_the_piano_and_target_0x40() {
    let wire = [0x7E, 0x00, 0x0D, 0x28, 0x02]
        .into_iter()
        .chain(crate::common::daw().to_bytes())
        .chain(crate::common::piano().to_bytes())
        .chain([0x7E, 0x20, 0x00, 0x01, 0x01, 0x40])
        .collect::<Vec<_>>();
    let message = hapto_ci::Message::read(0, &wire).unwrap();
    assert_eq!(
        message.body,
        Body::DetailsInquiry {
            profile: piano::ID,
            target: DETAILS,
        }
    );
}

#[test]
fn a_tone_generator_s_reply_reads_as_table_23_and_writes_back() {
    // Table 22: the profile, target 0x40, a length of 31, then Table 23.
    let mut body = vec![0x7E, 0x20, 0x00, 0x01, 0x01, 0x40, 0x1F, 0x00];
    body.extend(PIANO_DETAILS);
    let wire = sysex(0x29, &body);
    let Body::DetailsReply {
        profile,
        target: DETAILS,
        data,
    } = read(&wire)
    else {
        panic!("not a reply to target 0x40");
    };
    assert_eq!(profile, piano::ID);
    let details = Details::read(data).unwrap();
    let receiver = Features::NOTE_OFF_VELOCITY
        | Features::HALF_PEDAL
        | Features::SOSTENUTO
        | Features::UNA_CORDA
        | Features::CONTINUOUS_UNA_CORDA
        | Features::VOLUME
        | Features::EXPRESSION
        | Features::RELEASE_TIME
        | Features::BRIGHTNESS
        | Features::ALL_SOUND_OFF
        | Features::RESET_ALL_CONTROLLERS
        | Features::ALL_NOTES_OFF
        | Features::SCALE_TUNING
        | Features::SCALE_TONIC
        | Features::MINIMUM_VELOCITY
        | Features::DYNAMIC_RANGE
        | Features::HIGHEST_DAMPER
        | Features::PEDAL_NOISE
        | Features::DAMPER_NOISE
        | Features::STRING_RESONANCE
        | Features::VELOCITY_CURVE_OFFSET
        | Features::FIXED_VELOCITY
        | Features::DAMPER_POSITION;
    assert_eq!(
        details,
        Details {
            parts: Parts::TONE_GENERATOR,
            sender: Sender::default(),
            receiver: Receiver {
                features: receiver,
                size: 0,
                highest_damper: 0,
                lowest_note: 21,
                highest_note: 108,
                min_delay: 0,
                delay: 0,
            },
        }
    );
    let bytes = details.to_bytes().unwrap();
    assert_eq!(bytes, PIANO_DETAILS);
    let reply = Body::DetailsReply {
        profile: piano::ID,
        target: DETAILS,
        data: &bytes,
    };
    assert_eq!(written(reply), wire);
}

#[test]
fn each_feature_is_the_bit_of_table_23_for_a_sender_and_a_receiver() {
    let mut seen = Features::NONE;
    for (feature, byte, bit) in FEATURES {
        assert!(!seen.contains(feature), "{feature:?} is listed twice");
        seen = seen | feature;
        let mut details = Details::default();
        details.sender.features = feature;
        let mut expected = [0; Details::LEN];
        expected[byte - 1] = 1 << bit;
        assert_eq!(details.to_bytes().unwrap(), expected, "{feature:?}");
        let mut details = Details::default();
        details.receiver.features = feature;
        let mut expected = [0; Details::LEN];
        expected[byte + 11] = 1 << bit;
        assert_eq!(details.to_bytes().unwrap(), expected, "{feature:?}");
    }
    // The rest of the 63 bits are the ones that Table 23 reserves: bit 6 of
    // byte 3, bits 4 to 6 of byte 5, bits 3 to 6 of byte 8 and bits 1 to 6 of
    // byte 9.
    let reserved = !seen.bits() & ((1 << 63) - 1);
    assert_eq!(reserved.count_ones(), 1 + 3 + 4 + 6);
}

#[test]
fn the_parts_sizes_notes_and_delays_are_where_table_23_puts_them() {
    let details = Details {
        parts: Parts::SENDER | Parts::TONE_GENERATOR | Parts::REPRODUCING_UNIT,
        sender: Sender {
            features: Features::NONE,
            size: 1800,
            highest_damper: 88,
        },
        receiver: Receiver {
            features: Features::NONE,
            size: 0x3FFF,
            highest_damper: 90,
            lowest_note: 21,
            highest_note: 108,
            min_delay: 250,
            delay: 500,
        },
    };
    let bytes = details.to_bytes().unwrap();
    // Byte 1, then bytes 11 to 13 and 23 to 31, numbered from 1.
    assert_eq!(bytes[0], 0x07);
    assert_eq!(&bytes[10..13], &[0x08, 0x0E, 88]);
    assert_eq!(
        &bytes[22..31],
        &[0x7F, 0x7F, 90, 21, 108, 0x7A, 0x01, 0x74, 0x03]
    );
    assert_eq!(Details::read(&bytes).unwrap(), details);
}

#[test]
fn reserved_bits_are_kept_and_bytes_after_the_reply_are_ignored() {
    let mut bytes = PIANO_DETAILS.to_vec();
    // Bit 3 of byte 1 and bit 6 of byte 15, which Table 23 reserves.
    bytes[0] |= 0x08;
    bytes[14] |= 0x40;
    let details = Details::read(&bytes).unwrap();
    assert_eq!(details.parts.bits(), 0x0A);
    assert_eq!(details.to_bytes().unwrap().as_slice(), bytes.as_slice());
    bytes.push(0x7F);
    assert_eq!(Details::read(&bytes).unwrap(), details);
}

#[test]
fn a_short_or_eight_bit_reply_does_not_read() {
    assert_eq!(Details::read(&PIANO_DETAILS[..30]), Err(DataError::Short));
    let mut bytes = PIANO_DETAILS;
    bytes[30] = 0x80;
    assert_eq!(Details::read(&bytes), Err(DataError::NotSevenBit));
}

#[test]
fn a_note_past_127_or_a_size_past_14_bits_is_refused() {
    let mut details = Details::default();
    details.receiver.highest_note = 128;
    assert_eq!(details.to_bytes(), Err(WriteError::NotSevenBit));
    let mut details = Details::default();
    details.sender.size = 0x4000;
    assert_eq!(details.to_bytes(), Err(WriteError::TooLong));
    let mut details = Details::default();
    details.receiver.delay = 0x4000;
    assert_eq!(details.to_bytes(), Err(WriteError::TooLong));
    assert_eq!(Features::from_bits(1 << 63), None);
    assert_eq!(Parts::from_bits(0x80), None);
}

#[test]
fn a_set_of_9_points_reads_as_table_19_from_a_message_of_table_18() {
    // Table 18: the profile, a four-byte length, then Table 19: set (0x00), 9
    // points (0x01), the curve in use (0x00), notes 0x35 to 0x45, and the
    // points.
    let louder = [
        0x0000, 0x2400, 0x4400, 0x6400, 0x8400, 0xA400, 0xC400, 0xE400, 0xFFFF,
    ];
    let mut data = vec![0x00, 0x01, 0x00, 0x35, 0x45];
    data.extend(point_bytes(&louder));
    assert_eq!(data.len(), 5 + 9 * 3);
    let mut body = vec![0x7E, 0x20, 0x00, 0x01, 0x01, 32, 0x00, 0x00, 0x00];
    body.extend(&data);
    let wire = sysex(0x2F, &body);
    let Body::ProfileData { profile, data } = read(&wire) else {
        panic!("not Profile Specific Data");
    };
    assert_eq!(profile, piano::ID);
    let curve = Curve::read(data).unwrap();
    let points = Points::new(&louder).unwrap();
    assert_eq!(
        curve,
        Curve {
            preset: 0,
            lowest: 0x35,
            highest: 0x45,
            command: Command::Set(points),
        }
    );
    let Command::Set(read_points) = curve.command else {
        panic!("not a set");
    };
    assert_eq!(read_points.iter().collect::<Vec<_>>(), louder);
    let mut out = Vec::new();
    curve.write(&mut out).unwrap();
    assert_eq!(out, data);
    // The curve from the slice writes the same bytes as the one read.
    let mut again = Vec::new();
    Curve {
        command: Command::Set(points),
        ..curve
    }
    .write(&mut again)
    .unwrap();
    assert_eq!(again, data);
    assert_eq!(
        written(Body::ProfileData {
            profile: piano::ID,
            data: &out,
        }),
        wire
    );
}

#[test]
fn a_get_has_no_points_and_names_the_count_that_it_prefers() {
    // Table 20's codes for a get: none preferred, then 9, 129 and 1025.
    for (code, prefer) in [
        (0x00, None),
        (0x01, Some(Count::Points9)),
        (0x02, Some(Count::Points129)),
        (0x03, Some(Count::Points1025)),
    ] {
        let data = [0x01, code, 0x05, 0x00, 0x7F];
        let curve = Curve::read(&data).unwrap();
        assert_eq!(
            curve,
            Curve {
                preset: 5,
                lowest: 0,
                highest: 127,
                command: Command::Get(prefer),
            }
        );
        assert_eq!(curve.wire_len(), Ok(5));
        let mut out = [0; 5];
        assert_eq!(curve.write_to(&mut out), Ok(5));
        assert_eq!(out, data);
    }
}

#[test]
fn a_declaration_of_each_count_writes_three_bytes_a_point() {
    for (count, code) in [
        (Count::Points9, 0x01),
        (Count::Points129, 0x02),
        (Count::Points1025, 0x03),
    ] {
        let values: Vec<u16> = (0..count.points())
            .map(|index| count.x(index).unwrap())
            .collect();
        let declared = Curve {
            preset: 0x7F,
            lowest: 60,
            highest: 60,
            command: Command::Declare(Points::new(&values).unwrap()),
        };
        let mut out = Vec::new();
        declared.write(&mut out).unwrap();
        assert_eq!(&out[..5], &[0x02, code, 0x7F, 60, 60]);
        assert_eq!(out.len(), 5 + 3 * count.points());
        assert_eq!(declared.wire_len(), Ok(out.len()));
        assert_eq!(Curve::read(&out).unwrap(), declared);
    }
}

#[test]
fn a_point_s_velocity_is_seven_bits_seven_bits_and_two_as_figure_12_shows() {
    assert_eq!(
        point_bytes(&[0x0000, 0x007F, 0x0080, 0x3FFF, 0x4000, 0xD145, 0xFFFF]),
        [
            0x00, 0x00, 0x00, // 0
            0x7F, 0x00, 0x00, // the first byte's seven bits
            0x00, 0x01, 0x00, // bit 7, the second byte's lowest
            0x7F, 0x7F, 0x00, // 14 bits
            0x00, 0x00, 0x01, // bit 14, the third byte's lowest
            0x45, 0x22, 0x03, // ff's centre, from the profile's Table 6
            0x7F, 0x7F, 0x03, // the most
        ]
    );
    let values = [0x0000, 0x007F, 0x0080, 0x3FFF, 0x4000, 0xD145, 0xFFFF, 0, 0];
    let declared = Curve {
        preset: 0,
        lowest: 0,
        highest: 127,
        command: Command::Declare(Points::new(&values).unwrap()),
    };
    let mut out = Vec::new();
    declared.write(&mut out).unwrap();
    assert_eq!(&out[5..], point_bytes(&values).as_slice());
}

#[test]
fn the_points_are_spaced_as_figure_11_with_the_last_space_one_smaller() {
    let nine: Vec<u16> = (0..10)
        .filter_map(|index| Count::Points9.x(index))
        .collect();
    assert_eq!(nine, DEFAULT_9);
    assert_eq!(Count::Points129.x(1), Some(0x0200));
    assert_eq!(Count::Points129.x(127), Some(0xFE00));
    assert_eq!(Count::Points129.x(128), Some(0xFFFF));
    assert_eq!(Count::Points129.x(129), None);
    assert_eq!(Count::Points1025.x(1), Some(0x0040));
    assert_eq!(Count::Points1025.x(1023), Some(0xFFC0));
    assert_eq!(Count::Points1025.x(1024), Some(0xFFFF));
    assert_eq!(Count::Points1025.x(1025), None);
}

#[test]
fn a_reserved_bit_of_a_point_is_kept_and_its_velocity_ignores_it() {
    let mut data = vec![0x02, 0x01, 0x00, 0x00, 0x7F];
    data.extend(point_bytes(&DEFAULT_9));
    // Bit 2 of the last point's third byte, which Figure 12 reserves.
    data[31] |= 0x04;
    let curve = Curve::read(&data).unwrap();
    let Command::Declare(points) = curve.command else {
        panic!("not a declaration");
    };
    assert_eq!(points.get(8), Some(0xFFFF));
    assert_eq!(points, Points::new(&DEFAULT_9).unwrap());
    let mut out = Vec::new();
    curve.write(&mut out).unwrap();
    assert_eq!(out, data);
}

#[test]
fn a_reserved_command_or_count_and_a_short_curve_do_not_read() {
    let mut data = vec![0x00, 0x01, 0x00, 0x00, 0x7F];
    data.extend(point_bytes(&DEFAULT_9));
    assert!(Curve::read(&data).is_ok());
    // Command 0x03 and up are reserved.
    let mut reserved = data.clone();
    reserved[0] = 0x03;
    assert_eq!(Curve::read(&reserved), Err(DataError::Reserved));
    // A set names its count, which 0x00 doesn't.
    let mut no_count = data.clone();
    no_count[1] = 0x00;
    assert_eq!(Curve::read(&no_count), Err(DataError::Reserved));
    assert_eq!(
        Curve::read(&[0x01, 0x04, 0x00, 0x00, 0x7F]),
        Err(DataError::Reserved)
    );
    assert_eq!(Curve::read(&data[..31]), Err(DataError::Short));
    assert_eq!(Curve::read(&data[..4]), Err(DataError::Short));
    data[2] = 0x80;
    assert_eq!(Curve::read(&data), Err(DataError::NotSevenBit));
}

#[test]
fn a_curve_that_cannot_be_written_writes_nothing() {
    let points = Points::new(&DEFAULT_9).unwrap();
    let past = Curve {
        preset: 0,
        lowest: 0,
        highest: 128,
        command: Command::Set(points),
    };
    let mut out = vec![0xAA];
    assert_eq!(past.write(&mut out), Err(WriteError::NotSevenBit));
    assert_eq!(out, [0xAA]);
    let fits = Curve {
        highest: 127,
        ..past
    };
    let mut short = [0; 31];
    assert_eq!(fits.write_to(&mut short), Err(WriteError::NoRoom));
    assert_eq!(short, [0; 31]);
    assert!(Points::new(&DEFAULT_9[..8]).is_none());
    assert!(Points::new(&[0; 130]).is_none());
}
