//! The reply to details target 0x00, the number of channels.

use hapto_ci::profiles::{CHANNELS, Channels, DataError};
use hapto_ci::{Body, ProfileId, WriteError, level};

use crate::{read, sysex, written};

#[test]
fn the_reply_to_target_0x00_reads_as_the_common_rules_lay_it_out() {
    // MPE's Table 12, the common rules' Table 10 for MPE: in use, then the
    // most, each two bytes, lowest first. The device plays on 4 channels of
    // its 16.
    let mpe = ProfileId::standard(0x31, 0x00, 0x01, level::MINIMUM);
    let wire = sysex(
        0x29,
        &[
            0x7E, 0x31, 0x00, 0x01, 0x01, 0x00, 0x04, 0x00, 0x04, 0x00, 0x10, 0x00,
        ],
    );
    let Body::DetailsReply {
        profile,
        target: CHANNELS,
        data,
    } = read(&wire)
    else {
        panic!("not a reply to target 0x00");
    };
    assert_eq!(profile, mpe);
    assert_eq!(data.len(), Channels::LEN);
    let reply = Channels::read(data).unwrap();
    assert_eq!(reply, Channels { in_use: 4, max: 16 });
    let bytes = reply.to_bytes().unwrap();
    assert_eq!(
        written(Body::DetailsReply {
            profile,
            target: CHANNELS,
            data: &bytes,
        }),
        wire
    );
}

#[test]
fn a_count_past_14_bits_is_refused_and_a_short_reply_does_not_read() {
    let past = Channels {
        in_use: 0,
        max: 0x4000,
    };
    assert_eq!(past.to_bytes(), Err(WriteError::TooLong));
    let most = Channels {
        in_use: 0x3FFF,
        max: 0x3FFF,
    };
    assert_eq!(most.to_bytes().unwrap(), [0x7F, 0x7F, 0x7F, 0x7F]);
    assert_eq!(Channels::read(&[0x01, 0x00, 0x10]), Err(DataError::Short));
    assert_eq!(
        Channels::read(&[0x01, 0x00, 0x90, 0x00]),
        Err(DataError::NotSevenBit)
    );
    // Bytes after the reply are ignored.
    assert_eq!(
        Channels::read(&[0x01, 0x00, 0x10, 0x00, 0x7F]).unwrap(),
        Channels { in_use: 1, max: 16 }
    );
}
