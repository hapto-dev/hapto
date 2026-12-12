//! Tests that each MIDI-CI message is read and written in the layout that
//! MIDI-CI and the profile specifications give:
//! - Every message round-trips at version 2, and at version 1 without the
//!   fields that version 2 added.
//! - Discovery and its reply, a version 1 NAK, a Reply to Profile Inquiry, the
//!   Piano Profile's details reply, MPE's profile data, a Property Exchange Get
//!   and a MIDI Message Report inquiry give the specifications' bytes.
//! - Versions 0, 1 and later minor ones are read with their own fields, extra
//!   bytes are ignored, and reserved bytes are written as zero.
//! - Each reason that a message can't be read or written is reported, and a
//!   message that can't be written leaves the buffer as it was.
//! - `Muid`, `Categories`, `ProfileIds` and an acknowledgement's text keep
//!   their edges.

mod common;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use common::{
    DEFAULT_CC, MPE, PIANO, PIANO_DETAILS, bodies, bytes, daw, device, message, piano, without_v2,
};
use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Discovery, Header, Identity, Message, Muid,
    ProfileId, ProfileIds, ReadError, ReportKinds, VERSION, WriteError, nak, report,
};

/// Returns a header's 13 bytes: the address, the Sub-ID#2, the version and
/// both MUIDs.
fn header(address: u8, sub_id: u8, version: u8, source: Muid, destination: Muid) -> Vec<u8> {
    let mut out = vec![0x7E, address, 0x0D, sub_id, version];
    out.extend(source.to_bytes());
    out.extend(destination.to_bytes());
    out
}

/// A data field one byte past 14 bits.
static LONG: [u8; 0x4000] = [0; 0x4000];
/// A list one profile past 14 bits.
static MANY: [ProfileId; 0x4000] = [PIANO; 0x4000];

/// Returns a hash of `value`.
fn hash_of(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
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
        assert_eq!(bytes(&read), out, "{body:?}");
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
fn a_discovery_reply_is_laid_out_as_midi_ci_s_table_8() {
    let reply = |function_block| {
        Message::new(
            0,
            Address::FunctionBlock,
            piano(),
            daw(),
            Body::DiscoveryReply {
                device: device(2),
                function_block,
            },
        )
    };
    let mut expected = header(0x7F, 0x71, 0x02, piano(), daw());
    expected.extend([
        0x7D, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x1C, 0x00, 0x40, 0x00,
        0x00, // as in Discovery
        0x02, // the output path, repeated
        0x00, // function block 0
    ]);
    assert_eq!(bytes(&reply(Some(0))), expected);
    // MIDI-CI counts 33 bytes with the F0 and the F7.
    assert_eq!(expected.len() + 2, 33);
    // No function block is 0x7F.
    *expected.last_mut().unwrap() = 0x7F;
    assert_eq!(bytes(&reply(None)), expected);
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
    // Table 22 gives the framing. The 31 bytes inside are the shared piano's.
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
    // The profile, a four-byte length of 1, and monophonic (1).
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
fn a_message_report_inquiry_writes_a_zero_reserved_byte_after_the_system_bitmap() {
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
fn reserved_bytes_are_read_as_anything_and_written_as_zero() {
    let mut off = header(0x00, 0x23, 0x02, daw(), piano());
    off.extend([0x7E, 0x20, 0x00, 0x01, 0x01, 0x11, 0x22]);
    let read = Message::read(0, &off).unwrap();
    assert_eq!(read.body, Body::SetProfileOff { profile: PIANO });
    assert_eq!(&bytes(&read)[18..], &[0x00, 0x00]);

    let mut reply = header(0x00, 0x43, 0x02, piano(), daw());
    reply.extend([0x01, 0x33, 0x06, 0x09]);
    let read = Message::read(0, &reply).unwrap();
    assert_eq!(&bytes(&read)[13..], &[0x01, 0x00, 0x06, 0x09]);
}

#[test]
fn a_later_minor_version_is_read_and_its_extra_bytes_are_ignored() {
    let mut later = bytes(&Message {
        version: 0x03,
        ..message(Body::Discovery(device(1)))
    });
    later.extend([0x11, 0x22]);
    let read = Message::read(0, &later).unwrap();
    assert_eq!(read.version, 0x03);
    assert_eq!(read.body, Body::Discovery(device(1)));
    // The extra bytes are found by comparing the lengths.
    assert_eq!(later.len() - read.wire_len().unwrap(), 2);
}

#[test]
fn versions_0_and_1_are_read_without_version_2_s_fields() {
    for version in [0x00, 0x01] {
        let mut out = header(0x7F, 0x70, version, daw(), Muid::BROADCAST);
        out.extend([
            0x7D, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x04, 0x00, 0x04,
            0x00, 0x00,
        ]);
        // A byte where version 2's output path would be is ignored.
        out.push(0x05);
        let read = Message::read(0, &out).unwrap();
        let Body::Discovery(found) = read.body else {
            panic!("not a Discovery");
        };
        assert_eq!(found.output_path, 0);
        assert_eq!(found.max_sysex, 512);
        assert_eq!(read.version, version);
    }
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
fn a_profile_list_read_from_the_wire_equals_and_hashes_as_one_from_a_slice() {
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
    assert_eq!(hash_of(&disabled), hash_of(&ProfileIds::new(&ids)));
    assert_eq!(disabled.iter().collect::<Vec<_>>(), ids);
    assert_eq!(disabled.iter().next_back(), Some(MPE));
    assert_eq!(disabled.iter().len(), 2);
    // A list of the same length with other IDs differs.
    let other = [DEFAULT_CC, PIANO];
    assert_ne!(disabled, ProfileIds::new(&other));
}

#[test]
fn bytes_that_are_not_midi_ci_are_refused() {
    assert_eq!(Message::read(0, &[]), Err(ReadError::NotCi));
    // An Identity Request, which is a Universal SysEx but not MIDI-CI.
    assert_eq!(
        Message::read(0, &[0x7E, 0x7F, 0x06, 0x01]),
        Err(ReadError::NotCi)
    );
    // MIDI-CI's Sub-ID#1 after a real-time Universal SysEx's ID.
    assert_eq!(
        Message::read(0, &[0x7F, 0x7F, 0x0D, 0x70]),
        Err(ReadError::NotCi)
    );
    assert_eq!(
        Message::read(0, &[0x7E, 0x80, 0x0D]),
        Err(ReadError::NotSevenBit)
    );
    // A byte past a whole header is refused before anything is read.
    let mut late = header(0x7F, 0x70, VERSION, daw(), Muid::BROADCAST);
    late.push(0x80);
    assert_eq!(Message::read(0, &late), Err(ReadError::NotSevenBit));
}

#[test]
fn a_reserved_address_or_a_short_header_is_refused() {
    for device in [0x10, 0x40, 0x7D] {
        let mut reserved = header(0x7F, 0x70, VERSION, daw(), piano());
        reserved[1] = device;
        assert_eq!(Message::read(0, &reserved), Err(ReadError::Address(device)));
    }
    for (device, address) in [
        (0x0F, Address::Channel(15)),
        (0x7E, Address::Group),
        (0x7F, Address::FunctionBlock),
    ] {
        let out = header(device, 0x20, VERSION, daw(), piano());
        let read = Message::read(0, &out).unwrap();
        assert_eq!(read.address, address);
    }
    let short = &header(0x7F, 0x70, VERSION, daw(), piano())[..12];
    assert_eq!(Message::read(0, short), Err(ReadError::ShortHeader));
}

#[test]
fn a_reserved_version_bit_is_refused_with_the_header() {
    for version in [0x10, 0x12, 0x20, 0x42, 0x62, 0x70] {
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
fn every_message_cut_short_anywhere_is_malformed() {
    for version in [0x01, 0x02] {
        for body in bodies() {
            if matches!(body, Body::Unknown { .. }) {
                continue;
            }
            let sent = Message {
                version,
                ..message(body)
            };
            let out = bytes(&sent);
            for len in 13..out.len() {
                assert_eq!(
                    Message::read(0, &out[..len]),
                    Err(ReadError::Malformed(sent.header())),
                    "{body:?} at version {version}, cut to {len} bytes"
                );
            }
        }
    }
}

#[test]
fn a_message_that_cannot_be_written_is_refused_and_writes_nothing() {
    let wide = Identity {
        family: 0x4000,
        ..device(0).identity
    };
    let cases: [(Message<'_>, WriteError); 11] = [
        (
            message(Body::Discovery(Discovery {
                identity: wide,
                ..device(0)
            })),
            WriteError::TooLong,
        ),
        (
            message(Body::Discovery(Discovery {
                max_sysex: 0x1000_0000,
                ..device(0)
            })),
            WriteError::TooLong,
        ),
        (
            message(Body::DetailsReply {
                profile: PIANO,
                target: 0x40,
                data: &LONG,
            }),
            WriteError::TooLong,
        ),
        (
            message(Body::ProfileReply {
                enabled: ProfileIds::new(&MANY),
                disabled: ProfileIds::NONE,
            }),
            WriteError::TooLong,
        ),
        (
            message(Body::SetProfileOn {
                profile: PIANO,
                channels: 0x4000,
            }),
            WriteError::TooLong,
        ),
        (
            message(Body::DetailsInquiry {
                profile: PIANO,
                target: 0x80,
            }),
            WriteError::NotSevenBit,
        ),
        (
            Message {
                version: 0x80,
                ..message(Body::ProfileInquiry)
            },
            WriteError::NotSevenBit,
        ),
        (
            message(Body::Unknown {
                sub_id: 0x80,
                data: &[],
            }),
            WriteError::NotSevenBit,
        ),
        (
            message(Body::ProfileAdded {
                profile: ProfileId([0x7E, 0x80, 0, 1, 1]),
            }),
            WriteError::NotSevenBit,
        ),
        (
            Message {
                address: Address::Channel(16),
                ..message(Body::ProfileInquiry)
            },
            WriteError::Address,
        ),
        (
            message(Body::DiscoveryReply {
                device: device(0),
                function_block: Some(0x7F),
            }),
            WriteError::FunctionBlock,
        ),
    ];
    for (message, error) in cases {
        let mut out = vec![0xAA];
        assert_eq!(
            message.write(&mut out),
            Err(error),
            "{:?}",
            message.body.sub_id()
        );
        assert_eq!(message.wire_len(), Err(error));
        assert_eq!(out, [0xAA]);
    }
}

#[test]
fn the_first_field_that_cannot_be_written_is_the_error() {
    // The address comes before the target on the wire.
    let both = Message {
        address: Address::Channel(16),
        ..message(Body::DetailsInquiry {
            profile: PIANO,
            target: 0x80,
        })
    };
    assert_eq!(both.wire_len(), Err(WriteError::Address));
}

#[test]
fn write_to_fills_a_buffer_that_fits_and_leaves_a_short_one_as_it_was() {
    let sent = message(Body::DetailsInquiry {
        profile: PIANO,
        target: 0x40,
    });
    let len = sent.wire_len().unwrap();
    let mut exact = vec![0xAA; len];
    assert_eq!(sent.write_to(&mut exact), Ok(len));
    assert_eq!(exact, bytes(&sent));
    let mut short = vec![0xAA; len - 1];
    assert_eq!(sent.write_to(&mut short), Err(WriteError::NoRoom));
    assert!(short.iter().all(|&byte| byte == 0xAA));
    let mut roomy = vec![0xAA; len + 4];
    assert_eq!(sent.write_to(&mut roomy), Ok(len));
    assert_eq!(&roomy[len..], &[0xAA; 4]);
}

#[test]
fn an_acknowledgement_s_text_reads_as_a_string_only_when_it_is_ascii() {
    let refusal = Acknowledgement {
        original: 0x28,
        status: nak::PROFILE_NOT_SUPPORTED,
        status_data: 0,
        details: DEFAULT_CC.0,
        text: b"No default CC mapping here",
    };
    let out = bytes(&message(Body::Nak(refusal)));
    let Body::Nak(read) = Message::read(0, &out).unwrap().body else {
        panic!("not a NAK");
    };
    assert_eq!(read.text_str(), Some("No default CC mapping here"));
    // "é" in UTF-8, which is valid UTF-8 but not ASCII.
    let accented = Acknowledgement {
        text: "é".as_bytes(),
        ..read
    };
    assert_eq!(accented.text_str(), None);
}

#[test]
fn a_muid_keeps_its_edges() {
    assert_eq!(Muid::new(0x0FFF_FFFF), Some(Muid::BROADCAST));
    assert_eq!(Muid::new(0x1000_0000), None);
    assert!(Muid::BROADCAST.is_broadcast());
    assert!(!Muid::BROADCAST.is_reserved());
    for (value, reserved) in [
        (0x0FFF_FEFF, false),
        (0x0FFF_FF00, true),
        (0x0FFF_FFFE, true),
    ] {
        let muid = Muid::new(value).unwrap();
        assert_eq!(muid.is_reserved(), reserved, "{value:#X}");
        assert!(!muid.is_broadcast());
    }
    for (bits, value) in [
        (0x0FFF_FEFF, 0x0FFF_FEFF),
        (0x0FFF_FF00, 0x0FFF_FE00),
        (0x0FFF_FFFF, 0x0FFF_FEFF),
        (0xF000_0005, 0x0000_0005),
    ] {
        assert_eq!(Muid::from_random(bits).value(), value, "{bits:#X}");
    }
    assert_eq!(Muid::from_bytes([0x80, 0, 0, 0]), None);
    assert_eq!(Muid::from_bytes([0x7F; 4]), Some(Muid::BROADCAST));
}

#[test]
fn categories_keep_reserved_bits_but_refuse_the_top_bit() {
    assert_eq!(Categories::from_bits(0x80), None);
    let all = Categories::from_bits(0x7F).unwrap();
    assert_eq!(all.bits(), 0x7F);
    assert!(all.contains(Categories::PROFILES | Categories::PROCESS_INQUIRY));
}
