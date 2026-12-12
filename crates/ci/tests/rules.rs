//! Tests of the rules of MIDI-CI that a message can break and still be
//! written:
//! - Every shared message, sent where MIDI-CI allows it, follows them.
//! - Each rule that `check_rules` checks is reported for a message that breaks
//!   it, and not for one that MIDI-CI allows.

mod common;

use common::{MPE, PIANO, bodies, chunk, daw, device, message, piano};
use hapto_ci::{
    Acknowledgement, Address, Body, Discovery, Message, Muid, ReportKinds, RuleError, report,
};

/// A product instance id one character past 42.
static LONG_ID: [u8; 43] = [b'A'; 43];

/// Returns `message` at `address`.
fn at(address: Address, message: Message<'static>) -> Message<'static> {
    Message { address, ..message }
}

/// Returns `message` to `destination`.
fn to(destination: Muid, message: Message<'static>) -> Message<'static> {
    Message {
        destination,
        ..message
    }
}

#[test]
fn every_shared_message_follows_the_rules() {
    for body in bodies() {
        assert_eq!(message(body).check_rules(), Ok(()), "{body:?}");
    }
}

#[test]
fn a_deprecated_or_reserved_version_breaks_the_rules() {
    for version in [0x00, 0x10, 0x12, 0x20] {
        let old = Message {
            version,
            ..message(Body::ProfileInquiry)
        };
        assert_eq!(old.check_rules(), Err(RuleError::Version), "{version:#X}");
    }
    let later = Message {
        version: 0x0F,
        ..message(Body::ProfileInquiry)
    };
    assert_eq!(later.check_rules(), Ok(()));
}

#[test]
fn a_broadcast_or_reserved_muid_breaks_the_rules_where_a_device_s_own_is_needed() {
    let reserved = Muid::new(0x0FFF_FF00).unwrap();
    let from_all = Message {
        source: Muid::BROADCAST,
        ..message(Body::ProfileInquiry)
    };
    let from_reserved = Message {
        source: reserved,
        ..message(Body::ProfileInquiry)
    };
    let to_reserved = to(reserved, message(Body::ProfileInquiry));
    for broken in [from_all, from_reserved, to_reserved] {
        assert_eq!(broken.check_rules(), Err(RuleError::Muid));
    }
}

#[test]
fn an_unknown_message_with_a_defined_sub_id_breaks_the_rules() {
    let disguised = message(Body::Unknown {
        sub_id: 0x70,
        data: &[],
    });
    assert_eq!(disguised.check_rules(), Err(RuleError::SubId));
    let deprecated = message(Body::Unknown {
        sub_id: 0x10,
        data: &[],
    });
    assert_eq!(deprecated.check_rules(), Ok(()));
}

#[test]
fn a_message_at_an_address_that_midi_ci_does_not_allow_breaks_the_rules() {
    let get = message(Body::PropertyGet(chunk(
        br#"{"resource":"DeviceInfo"}"#,
        b"",
    )));
    let system = ReportKinds {
        system: 0x01,
        channel: 0,
        note: 0,
    };
    let report_of_system = message(Body::ReportInquiry {
        control: report::FULL,
        kinds: system,
    });
    for broken in [
        at(Address::Channel(0), get),
        at(Address::Group, message(Body::Discovery(device(0)))),
        at(Address::Channel(3), message(Body::ProcessCapabilities)),
        at(Address::Channel(0), report_of_system),
    ] {
        assert_eq!(
            broken.check_rules(),
            Err(RuleError::Address),
            "{:?}",
            broken.body
        );
    }
    // A report of system messages covers the whole function block, and an
    // ACK or a profile's messages may go anywhere.
    let ack = message(Body::Ack(Acknowledgement::default()));
    for allowed in [
        at(Address::FunctionBlock, report_of_system),
        at(Address::Channel(9), ack),
        at(Address::Group, message(Body::ProfileInquiry)),
    ] {
        assert_eq!(allowed.check_rules(), Ok(()), "{:?}", allowed.body);
    }
}

#[test]
fn a_message_to_the_wrong_destination_breaks_the_rules() {
    let enabled = message(Body::ProfileEnabled {
        profile: PIANO,
        channels: 1,
    });
    for broken in [
        to(piano(), message(Body::Discovery(device(0)))),
        to(piano(), enabled),
        to(
            Muid::BROADCAST,
            message(Body::Nak(Acknowledgement::default())),
        ),
        to(Muid::BROADCAST, message(Body::ProfileInquiry)),
    ] {
        assert_eq!(
            broken.check_rules(),
            Err(RuleError::Destination),
            "{:?}",
            broken.body
        );
    }
    // Profile Specific Data may go to one device or to every device.
    let data = Body::ProfileData {
        profile: MPE,
        data: &[0],
    };
    assert_eq!(to(Muid::BROADCAST, message(data)).check_rules(), Ok(()));
    assert_eq!(to(piano(), message(data)).check_rules(), Ok(()));
}

#[test]
fn a_value_that_midi_ci_fixes_breaks_the_rules_when_it_differs() {
    let small = Discovery {
        max_sysex: 127,
        ..device(0)
    };
    let block_32 = Body::DiscoveryReply {
        device: device(0),
        function_block: Some(32),
    };
    let channels_at_group = Body::SetProfileOn {
        profile: PIANO,
        channels: 1,
    };
    let two_chunks = hapto_ci::PropertyChunk {
        chunks: 2,
        ..chunk(br#"{"resource":"DeviceInfo"}"#, b"")
    };
    let reply_with_data = chunk(br#"{"status":200}"#, b"{}");
    for (broken, error) in [
        (
            to(Muid::BROADCAST, message(Body::Discovery(small))),
            RuleError::SysExSize,
        ),
        (to(daw(), message(block_32)), RuleError::FunctionBlock),
        (
            at(Address::Group, message(channels_at_group)),
            RuleError::Channels,
        ),
        (message(Body::PropertyGet(two_chunks)), RuleError::Chunk),
        (
            message(Body::PropertySetReply(reply_with_data)),
            RuleError::Chunk,
        ),
        (
            message(Body::EndpointReply {
                status: 0,
                data: b"",
            }),
            RuleError::ProductInstanceId,
        ),
        (
            message(Body::EndpointReply {
                status: 0,
                data: &LONG_ID,
            }),
            RuleError::ProductInstanceId,
        ),
        (
            message(Body::EndpointReply {
                status: 0,
                data: b"UNIT\x1F",
            }),
            RuleError::ProductInstanceId,
        ),
        (
            message(Body::ReportInquiry {
                control: 0x02,
                kinds: ReportKinds::default(),
            }),
            RuleError::Report,
        ),
    ] {
        assert_eq!(broken.check_rules(), Err(error), "{:?}", broken.body);
    }
    // A channel count at a channel, another status's data, and the three
    // controls MIDI-CI defines are allowed.
    for allowed in [
        message(channels_at_group),
        message(Body::EndpointReply {
            status: 1,
            data: b"",
        }),
        message(Body::ReportInquiry {
            control: report::NONE,
            kinds: ReportKinds::default(),
        }),
    ] {
        assert_eq!(allowed.check_rules(), Ok(()), "{:?}", allowed.body);
    }
}
