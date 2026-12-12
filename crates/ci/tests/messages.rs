//! Tests that every MIDI-CI message reads and writes as MIDI-CI and the
//! profile specifications lay it out:
//! - Every message round-trips at version 2, and at version 1 without the
//!   fields that version 2 added.
//! - Discovery, a NAK, a Reply to Profile Inquiry, the Piano Profile's details
//!   reply, MPE's profile data, a Property Exchange Get and a MIDI Message
//!   Report inquiry give the specifications' bytes.
//! - A later version reads with the fields that the crate knows.
//! - Each reason a message can't be read or written is reported.

mod common;

use common::{DEFAULT_CC, MPE, PIANO, PIANO_DETAILS, bodies, bytes, daw, device, message, piano};
use hapto_ci::{
    Acknowledgement, Address, Body, Header, Identity, Message, Muid, ProfileIds, ReadError,
    ReportKinds, VERSION, WriteError, report,
};

/// A header's 13 bytes: the address, the Sub-ID#2, the version and both
/// MUIDs.
fn header(address: u8, sub_id: u8, version: u8, source: Muid, destination: Muid) -> Vec<u8> {
    let mut out = vec![0x7E, address, 0x0D, sub_id, version];
    out.extend(source.to_bytes());
    out.extend(destination.to_bytes());
    out
}

/// Returns `body` as a message of version 1 would read: without the fields
/// that version 2 added.
fn without_v2(body: Body<'static>) -> Body<'static> {
    match body {
        Body::Discovery(device) => Body::Discovery(hapto_ci::Discovery {
            output_path: 0,
            ..device
        }),
        Body::DiscoveryReply { device, .. } => Body::DiscoveryReply {
            device: hapto_ci::Discovery {
                output_path: 0,
                ..device
            },
            function_block: None,
        },
        Body::Nak(_) => Body::Nak(Acknowledgement::default()),
        Body::SetProfileOn { profile, .. } => Body::SetProfileOn {
            profile,
            channels: 0,
        },
        Body::ProfileEnabled { profile, .. } => Body::ProfileEnabled {
            profile,
            channels: 0,
        },
        Body::ProfileDisabled { profile, .. } => Body::ProfileDisabled {
            profile,
            channels: 0,
        },
        Body::PropertyCapabilities(capabilities) => {
            Body::PropertyCapabilities(hapto_ci::PropertyCapabilities {
                major: 0,
                minor: 0,
                ..capabilities
            })
        }
        Body::PropertyCapabilitiesReply(capabilities) => {
            Body::PropertyCapabilitiesReply(hapto_ci::PropertyCapabilities {
                major: 0,
                minor: 0,
                ..capabilities
            })
        }
        other => other,
    }
}

#[test]
fn every_message_round_trips_at_version_2() {
    for body in bodies() {
        let sent = message(body);
        let out = bytes(&sent);
        assert_eq!(out.len(), sent.wire_len().unwrap(), "{body:?}");
        let read = Message::read(0, &out).unwrap_or_else(|e| panic!("{body:?}: {e}"));
        assert_eq!(read, sent);
        assert_eq!(read.header(), sent.header());
    }
}

#[test]
fn every_message_round_trips_at_version_1_without_version_2_s_fields() {
    for body in bodies() {
        let sent = Message {
            version: 1,
            ..message(body)
        };
        let out = bytes(&sent);
        let read = Message::read(0, &out).unwrap_or_else(|e| panic!("{body:?}: {e}"));
        assert_eq!(
            read,
            Message {
                body: without_v2(body),
                ..sent
            }
        );
        // What was read writes back to the same bytes.
        assert_eq!(bytes(&read), bytes(&sent), "{body:?}");
    }
}

#[test]
fn a_discovery_is_laid_out_as_midi_ci_s_table_6() {
    let sent = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(device(0)),
    );
    let mut expected = header(0x7F, 0x70, 0x02, daw(), Muid::BROADCAST);
    expected.extend([
        0x7D, 0x00, 0x00, // the research ID
        0x01, 0x00, 0x01, 0x00, // family and model
        0x00, 0x01, 0x00, 0x00, // revision
        0x1C, // profiles, Property Exchange and Process Inquiry
        0x00, 0x40, 0x00, 0x00, // 8,192 bytes
        0x00, // the output path
    ]);
    assert_eq!(bytes(&sent), expected);
    // MIDI-CI counts 32 bytes with the F0 and the F7.
    assert_eq!(expected.len() + 2, 32);
    assert_eq!(&daw().to_bytes(), &[0x43, 0x65, 0x06, 0x05]);
}

#[test]
fn a_discovery_reply_names_its_function_block_or_none() {
    let reply = |function_block| {
        message(Body::DiscoveryReply {
            device: device(2),
            function_block,
        })
    };
    let with = bytes(&reply(Some(0)));
    let without = bytes(&reply(None));
    // MIDI-CI counts 33 bytes with the F0 and the F7.
    assert_eq!(with.len() + 2, 33);
    assert_eq!(&with[29..], &[0x02, 0x00]);
    assert_eq!(&without[29..], &[0x02, 0x7F]);
}

#[test]
fn a_version_1_nak_has_no_fields() {
    let bytes = header(0x7F, 0x7F, 0x01, piano(), daw());
    let read = Message::read(0, &bytes).unwrap();
    assert_eq!(read.body, Body::Nak(Acknowledgement::default()));
    assert_eq!(read.version, 1);
    let mut out = Vec::new();
    read.write(&mut out).unwrap();
    assert_eq!(out, bytes);
}

#[test]
fn a_reply_to_profile_inquiry_counts_each_list() {
    let enabled = [PIANO];
    let sent = Message::new(
        0,
        Address::Channel(0),
        piano(),
        daw(),
        Body::ProfileReply {
            enabled: ProfileIds::new(&enabled),
            disabled: ProfileIds::NONE,
        },
    );
    let mut expected = header(0x00, 0x21, 0x02, piano(), daw());
    expected.extend([0x01, 0x00, 0x7E, 0x20, 0x00, 0x01, 0x01, 0x00, 0x00]);
    assert_eq!(bytes(&sent), expected);
}

#[test]
fn the_piano_profile_s_details_reply_is_laid_out_as_its_table_22() {
    let sent = Message::new(
        0,
        Address::Channel(0),
        piano(),
        daw(),
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &PIANO_DETAILS,
        },
    );
    let mut expected = header(0x00, 0x29, 0x02, piano(), daw());
    expected.extend([0x7E, 0x20, 0x00, 0x01, 0x01, 0x40, 0x1F, 0x00]);
    expected.extend(PIANO_DETAILS);
    assert_eq!(bytes(&sent), expected);
    assert_eq!(expected.len() + 2, 54);
}

#[test]
fn mpe_s_channel_response_type_is_laid_out_as_its_table_5() {
    let sent = Message::new(
        0,
        Address::Channel(0),
        piano(),
        Muid::BROADCAST,
        Body::ProfileData {
            profile: MPE,
            data: &[0x01],
        },
    );
    let mut expected = header(0x00, 0x2F, 0x02, piano(), Muid::BROADCAST);
    // The profile, a length of four bytes, and monophonic.
    expected.extend([0x7E, 0x31, 0x00, 0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0x01]);
    assert_eq!(bytes(&sent), expected);
}

#[test]
fn a_property_get_is_22_bytes_and_its_header() {
    let json = br#"{"resource":"DeviceInfo"}"#;
    let sent = message(Body::PropertyGet(common::chunk(json, b"")));
    let out = bytes(&sent);
    // MIDI-CI's Table 33, which is 24 bytes and the header with the F0 and the
    // F7.
    assert_eq!(out.len(), 22 + json.len());
    assert_eq!(&out[13..16], &[0x03, json.len() as u8, 0x00]);
    assert_eq!(&out[out.len() - 6..], &[0x01, 0x00, 0x01, 0x00, 0x00, 0x00]);
}

#[test]
fn a_message_report_inquiry_keeps_its_reserved_byte() {
    let kinds = ReportKinds {
        system: 0x01,
        channel: 0x06,
        note: 0x09,
    };
    let sent = message(Body::ReportInquiry {
        control: report::CHANGED,
        kinds,
    });
    assert_eq!(&bytes(&sent)[13..], &[0x01, 0x01, 0x00, 0x06, 0x09]);
}

#[test]
fn a_later_minor_version_reads_with_the_fields_this_crate_knows() {
    let mut later = bytes(&Message {
        version: 0x03,
        ..message(Body::Discovery(device(1)))
    });
    later.extend([0x11, 0x22]);
    let read = Message::read(0, &later).unwrap();
    assert_eq!(read.version, 0x03);
    assert_eq!(read.body, Body::Discovery(device(1)));
}

#[test]
fn a_sub_id_that_midi_ci_does_not_define_reads_as_unknown() {
    for sub_id in [0x00, 0x10, 0x15, 0x2A, 0x32, 0x3A, 0x45, 0x50, 0x74] {
        let mut out = header(0x7F, sub_id, VERSION, daw(), piano());
        out.extend([1, 2, 3]);
        let read = Message::read(5, &out).unwrap();
        assert_eq!(
            read.body,
            Body::Unknown {
                sub_id,
                data: &[1, 2, 3]
            }
        );
        assert_eq!(read.group, 5);
    }
}

#[test]
fn a_profile_list_read_from_the_wire_equals_one_from_a_slice() {
    let ids = [DEFAULT_CC, MPE];
    let body = Body::ProfileReply {
        enabled: ProfileIds::NONE,
        disabled: ProfileIds::new(&ids),
    };
    let sent = Message::new(0, Address::Channel(0), piano(), daw(), body);
    let out = bytes(&sent);
    let Body::ProfileReply { disabled, .. } = Message::read(0, &out).unwrap().body else {
        panic!("not a Reply to Profile Inquiry");
    };
    assert_eq!(disabled, ProfileIds::new(&ids));
    assert_eq!(disabled.iter().collect::<Vec<_>>(), ids);
    assert_eq!(disabled.iter().len(), 2);
}

#[test]
fn bytes_that_are_not_midi_ci_are_refused() {
    assert_eq!(Message::read(0, &[]), Err(ReadError::NotCi));
    // An Identity Request, which is a Universal SysEx but not MIDI-CI.
    assert_eq!(
        Message::read(0, &[0x7E, 0x7F, 0x06, 0x01]),
        Err(ReadError::NotCi)
    );
    // A MIDI-CI message from a real-time Universal SysEx's ID.
    assert_eq!(
        Message::read(0, &[0x7F, 0x7F, 0x0D, 0x70]),
        Err(ReadError::NotCi)
    );
    assert_eq!(
        Message::read(0, &[0x7E, 0x80, 0x0D]),
        Err(ReadError::NotSevenBit)
    );
}

#[test]
fn a_reserved_address_or_a_short_header_is_refused() {
    let mut reserved = header(0x7F, 0x70, VERSION, daw(), piano());
    reserved[1] = 0x40;
    assert_eq!(Message::read(0, &reserved), Err(ReadError::Address(0x40)));
    let short = &header(0x7F, 0x70, VERSION, daw(), piano())[..12];
    assert_eq!(Message::read(0, short), Err(ReadError::ShortHeader));
}

#[test]
fn a_reserved_version_bit_is_refused_with_the_header() {
    for version in [0x20, 0x42, 0x62] {
        let out = header(0x7F, 0x70, version, daw(), piano());
        let expected = Header {
            group: 2,
            address: Address::FunctionBlock,
            sub_id: 0x70,
            version,
            source: daw(),
            destination: piano(),
        };
        assert_eq!(Message::read(2, &out), Err(ReadError::Version(expected)));
    }
}

#[test]
fn every_message_cut_short_is_malformed() {
    for body in bodies() {
        let sent = message(body);
        let out = bytes(&sent);
        if out.len() == 13 || matches!(body, Body::Unknown { .. }) {
            continue;
        }
        let cut = &out[..out.len() - 1];
        assert_eq!(
            Message::read(0, cut),
            Err(ReadError::Malformed(sent.header())),
            "{body:?}"
        );
    }
}

#[test]
fn a_field_too_wide_for_the_wire_is_refused_and_nothing_is_written() {
    let wide = Identity {
        family: 0x4000,
        ..device(0).identity
    };
    let too_long = message(Body::Discovery(hapto_ci::Discovery {
        identity: wide,
        ..device(0)
    }));
    let eight_bit = message(Body::DetailsInquiry {
        profile: PIANO,
        target: 0x80,
    });
    let channel = Message {
        address: Address::Channel(16),
        ..message(Body::ProfileInquiry)
    };
    let version = Message {
        version: 0x22,
        ..message(Body::ProfileInquiry)
    };
    let huge = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        piano(),
        Body::Discovery(hapto_ci::Discovery {
            max_sysex: 0x1000_0000,
            ..device(0)
        }),
    );
    for (message, error) in [
        (too_long, WriteError::TooLong),
        (eight_bit, WriteError::NotSevenBit),
        (channel, WriteError::Address),
        (version, WriteError::Version),
        (huge, WriteError::TooLong),
    ] {
        let mut out = Vec::new();
        assert_eq!(message.write(&mut out), Err(error));
        assert_eq!(message.wire_len(), Err(error));
        assert!(out.is_empty());
    }
}

#[test]
fn a_nak_s_text_reads_as_a_string() {
    let Body::Nak(refusal) = bodies()[7] else {
        panic!("the eighth shared body is a NAK");
    };
    let out = bytes(&message(Body::Nak(refusal)));
    let Body::Nak(read) = Message::read(0, &out).unwrap().body else {
        panic!("not a NAK");
    };
    assert_eq!(read.text_str(), Some("No default CC mapping here"));
    let latin = Acknowledgement {
        text: &[0x41, 0xE9],
        ..read
    };
    assert_eq!(latin.text_str(), None);
}
