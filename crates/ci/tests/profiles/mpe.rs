//! The MPE Profile: its ID, its details reply, its channel response, and the
//! negotiation of channels in its Appendix A.

use hapto_ci::profiles::mpe::{self, DETAILS, Details, Features, Response, Support};
use hapto_ci::profiles::{CHANNELS, Channels, DataError};
use hapto_ci::{Body, Message};

use crate::common::{daw, piano};
use crate::{read, sysex, written};

/// MPE's ID as its tables print it.
const MPE: [u8; 5] = [0x7E, 0x31, 0x00, 0x01, 0x01];

/// Returns the SysEx of a message from the initiator to the device.
fn from_initiator(sub_id: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x7E, 0x00, 0x0D, sub_id, 0x02];
    out.extend(daw().to_bytes());
    out.extend(piano().to_bytes());
    out.extend(body);
    out
}

#[test]
fn the_id_and_target_are_the_profile_s_table_4_and_table_6() {
    assert_eq!(mpe::ID.0, MPE);
    assert_eq!(DETAILS, 0x01);
    let inquiry = from_initiator(0x28, &[MPE.as_slice(), &[0x01]].concat());
    assert_eq!(
        Message::read(0, &inquiry).unwrap().body,
        Body::DetailsInquiry {
            profile: mpe::ID,
            target: DETAILS,
        }
    );
}

#[test]
fn the_features_reply_reads_as_tables_7_and_8_and_writes_back() {
    // The response notification, pitch bend, bipolar pressure and CC 74.
    let data = [0x01, 0x01, 0x02, 0x01];
    let wire = sysex(0x29, &[MPE.as_slice(), &[0x01, 0x04, 0x00], &data].concat());
    let Body::DetailsReply {
        profile,
        target: DETAILS,
        data: read_data,
    } = read(&wire)
    else {
        panic!("not a reply to target 0x01");
    };
    assert_eq!(profile, mpe::ID);
    let details = Details::read(read_data).unwrap();
    assert_eq!(
        details,
        Details {
            features: Features::RESPONSE_NOTIFICATION,
            pitch_bend: Support::DEFAULT_MESSAGE,
            pressure: Support::BIPOLAR,
            third_dimension: Support::DEFAULT_MESSAGE,
        }
    );
    let bytes = details.to_bytes();
    assert_eq!(bytes, data);
    assert_eq!(
        written(Body::DetailsReply {
            profile: mpe::ID,
            target: DETAILS,
            data: &bytes,
        }),
        wire
    );
}

#[test]
fn the_channel_response_reads_as_table_5_and_writes_back() {
    for (byte, response) in [(0x00, Response::POLYPHONIC), (0x01, Response::MONOPHONIC)] {
        // The profile, a four-byte length of 1, and the response.
        let wire = sysex(
            0x2F,
            &[MPE.as_slice(), &[0x01, 0x00, 0x00, 0x00, byte]].concat(),
        );
        let Body::ProfileData { profile, data } = read(&wire) else {
            panic!("not Profile Specific Data");
        };
        assert_eq!(profile, mpe::ID);
        assert_eq!(Response::read(data).unwrap(), response);
        let bytes = response.to_bytes();
        assert_eq!(
            written(Body::ProfileData {
                profile: mpe::ID,
                data: &bytes,
            }),
            wire
        );
    }
}

#[test]
fn appendix_a_negotiates_the_channels_with_target_0x00() {
    // Step 1, Table 11: the inquiry for the number of channels.
    let step_1 = from_initiator(0x28, &[MPE.as_slice(), &[CHANNELS]].concat());
    assert_eq!(
        Message::read(0, &step_1).unwrap().body,
        Body::DetailsInquiry {
            profile: mpe::ID,
            target: CHANNELS,
        }
    );
    // Step 2, Table 12: none in use, and 16 at most.
    let step_2 = sysex(
        0x29,
        &[MPE.as_slice(), &[0x00, 0x04, 0x00, 0x00, 0x00, 0x10, 0x00]].concat(),
    );
    let Body::DetailsReply {
        target: CHANNELS,
        data,
        ..
    } = read(&step_2)
    else {
        panic!("not a reply to target 0x00");
    };
    let offered = Channels::read(data).unwrap();
    assert_eq!(offered, Channels { in_use: 0, max: 16 });
    // Step 3, Table 13: Set Profile On for 8 channels, no more than the most.
    let step_3 = from_initiator(0x22, &[MPE.as_slice(), &[0x08, 0x00]].concat());
    let Body::SetProfileOn { profile, channels } = Message::read(0, &step_3).unwrap().body else {
        panic!("not Set Profile On");
    };
    assert_eq!((profile, channels), (mpe::ID, 8));
    assert!(channels <= offered.max);
    // Step 4, Table 14: the profile is on for 8 channels.
    let step_4 = sysex(0x24, &[MPE.as_slice(), &[0x08, 0x00]].concat());
    assert_eq!(
        read(&step_4),
        Body::ProfileEnabled {
            profile: mpe::ID,
            channels: 8,
        }
    );
}

#[test]
fn reserved_values_are_kept_and_a_short_reply_does_not_read() {
    // Bits 0 and 6 of the features, bit 6 being reserved, pitch bend's 0x02,
    // pressure's 0x03 and a response of 0x05, all but bit 0 values that the
    // profile reserves.
    let data = [0x41, 0x02, 0x03, 0x00];
    let details = Details::read(&data).unwrap();
    assert_eq!(details.features.bits(), 0x41);
    assert_eq!(details.to_bytes(), data);
    assert_eq!(Response::read(&[0x05]).unwrap().to_bytes(), [0x05]);
    assert_eq!(Support::from_byte(0x03).unwrap().to_byte(), 0x03);
    assert_eq!(Response::from_byte(0x05).unwrap().to_byte(), 0x05);
    assert_eq!(Response::from_byte(0x01), Some(Response::MONOPHONIC));
    assert_eq!(Response::from_byte(0x80), None);
    assert_eq!(Details::read(&data[..3]), Err(DataError::Short));
    assert_eq!(Response::read(&[]), Err(DataError::Short));
    assert_eq!(Response::read(&[0x81]), Err(DataError::NotSevenBit));
    assert_eq!(Support::from_byte(0x80), None);
    assert_eq!(Features::from_bits(0x80), None);
}
