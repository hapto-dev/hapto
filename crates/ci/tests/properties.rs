//! Property tests of reading and writing:
//! - Any bytes after a MIDI-CI header are either read or refused, and a
//!   message that is read writes bytes that read back as the same message.
//! - A message of any kind, built from any fields that fit the wire, at any
//!   address and to any destination, reads back as itself at version 2 or
//!   later, and without version 2's fields at versions 0 and 1.
//! - A MUID made from random bits is never reserved or the broadcast MUID.

use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Discovery, Identity, Message, Muid, ProfileId,
    ProfileIds, PropertyCapabilities, PropertyChunk, ReportKinds,
};
use proptest::prelude::*;

mod common;

use common::without_v2;

/// A 7-bit byte.
fn seven_bit() -> impl Strategy<Value = u8> {
    0u8..0x80
}

/// Up to `max` 7-bit bytes.
fn data(max: usize) -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(seven_bit(), 0..max)
}

/// The fields from which [`body`] builds a message of every kind.
#[derive(Debug, Clone)]
struct Fields {
    pick: u8,
    a: u8,
    b: u8,
    c: u8,
    wide: u16,
    size: u32,
    id: [u8; 5],
    details: [u8; 5],
    ids: Vec<[u8; 5]>,
    first: Vec<u8>,
    second: Vec<u8>,
}

fn fields() -> impl Strategy<Value = Fields> {
    (
        (
            0u8..36,
            seven_bit(),
            seven_bit(),
            seven_bit(),
            0u16..0x4000,
            0u32..0x1000_0000,
        ),
        (
            prop::array::uniform5(seven_bit()),
            prop::array::uniform5(seven_bit()),
        ),
        (
            prop::collection::vec(prop::array::uniform5(seven_bit()), 0..4),
            data(40),
            data(40),
        ),
    )
        .prop_map(
            |((pick, a, b, c, wide, size), (id, details), (ids, first, second))| Fields {
                pick,
                a,
                b,
                c,
                wide,
                size,
                id,
                details,
                ids,
                first,
                second,
            },
        )
}

/// Builds a body of the kind that `fields.pick` names from the other fields.
#[expect(
    clippy::too_many_lines,
    reason = "one arm for each of MIDI-CI's messages"
)]
fn body<'a>(fields: &'a Fields, ids: &'a [ProfileId]) -> Body<'a> {
    let f = fields;
    let profile = ProfileId(f.id);
    let device = Discovery {
        identity: Identity {
            manufacturer: [f.a, f.b, f.c],
            family: f.wide,
            model: f.wide,
            revision: f.details[..4].try_into().unwrap(),
        },
        categories: Categories::from_bits(f.a).unwrap(),
        max_sysex: f.size,
        output_path: f.b,
    };
    let acknowledgement = Acknowledgement {
        original: f.a,
        status: f.b,
        status_data: f.c,
        details: f.details,
        text: &f.first,
    };
    let chunk = PropertyChunk {
        request: f.a,
        header: &f.first,
        chunks: f.wide,
        chunk: f.wide,
        data: &f.second,
    };
    let capabilities = PropertyCapabilities {
        requests: f.a,
        major: f.b,
        minor: f.c,
    };
    let kinds = ReportKinds {
        system: f.a,
        channel: f.b,
        note: f.c,
    };
    match f.pick {
        0 => Body::Discovery(device),
        1 => Body::DiscoveryReply {
            device,
            function_block: (f.c < 0x7F).then_some(f.c),
        },
        2 => Body::EndpointInquiry { status: f.a },
        3 => Body::EndpointReply {
            status: f.a,
            data: &f.first,
        },
        4 => Body::Ack(acknowledgement),
        5 => Body::InvalidateMuid {
            target: Muid::from_random(f.size),
        },
        6 => Body::Nak(acknowledgement),
        7 => Body::ProfileInquiry,
        8 => Body::ProfileReply {
            enabled: ProfileIds::new(ids),
            disabled: ProfileIds::new(&ids[..ids.len() / 2]),
        },
        9 => Body::SetProfileOn {
            profile,
            channels: f.wide,
        },
        10 => Body::SetProfileOff { profile },
        11 => Body::ProfileEnabled {
            profile,
            channels: f.wide,
        },
        12 => Body::ProfileDisabled {
            profile,
            channels: f.wide,
        },
        13 => Body::ProfileAdded { profile },
        14 => Body::ProfileRemoved { profile },
        15 => Body::DetailsInquiry {
            profile,
            target: f.a,
        },
        16 => Body::DetailsReply {
            profile,
            target: f.a,
            data: &f.first,
        },
        17 => Body::ProfileData {
            profile,
            data: &f.first,
        },
        18 => Body::PropertyCapabilities(capabilities),
        19 => Body::PropertyCapabilitiesReply(capabilities),
        20 => Body::PropertyGet(chunk),
        21 => Body::PropertyGetReply(chunk),
        22 => Body::PropertySet(chunk),
        23 => Body::PropertySetReply(chunk),
        24 => Body::Subscription(chunk),
        25 => Body::SubscriptionReply(chunk),
        26 => Body::Notify(chunk),
        27 => Body::ProcessCapabilities,
        28 => Body::ProcessCapabilitiesReply { features: f.a },
        29 => Body::ReportInquiry {
            control: f.a,
            kinds,
        },
        30 => Body::ReportReply(kinds),
        31 => Body::ReportEnd,
        // Sub-IDs that MIDI-CI reserves.
        32 => Body::Unknown {
            sub_id: 0x10 + f.a % 6,
            data: &f.first,
        },
        33 => Body::Unknown {
            sub_id: 0x50 + f.a % 0x20,
            data: &f.first,
        },
        34 => Body::Unknown {
            sub_id: 0x45 + f.a % 0x0B,
            data: &f.first,
        },
        _ => Body::Unknown {
            sub_id: 0x74 + f.a % 0x09,
            data: &f.first,
        },
    }
}

proptest! {
    #[test]
    fn a_message_read_from_any_bytes_writes_back_and_reads_the_same(
        sub_id in seven_bit(),
        version in prop::sample::select(vec![0x00u8, 0x01, 0x02, 0x03, 0x0F]),
        device in prop::sample::select(vec![0x00u8, 0x0F, 0x7E, 0x7F]),
        body in data(64),
    ) {
        let mut bytes = vec![0x7E, device, 0x0D, sub_id, version, 1, 2, 3, 4, 5, 6, 7, 8];
        bytes.extend(&body);
        if let Ok(read) = Message::read(0, &bytes) {
            let mut out = Vec::new();
            read.write(&mut out).unwrap();
            prop_assert_eq!(Message::read(0, &out).unwrap(), read);
            prop_assert!(out.len() <= bytes.len());
        }
    }

    #[test]
    fn a_message_of_any_fields_reads_back_as_its_version_carries_it(
        fields in fields(),
        version in prop::sample::select(vec![0x00u8, 0x01, 0x02, 0x03, 0x0F]),
        address in prop::sample::select(vec![
            Address::Channel(0),
            Address::Channel(15),
            Address::Group,
            Address::FunctionBlock,
        ]),
        source in any::<u32>(),
        destination in any::<u32>(),
    ) {
        let ids: Vec<ProfileId> = fields.ids.iter().copied().map(ProfileId).collect();
        let body = body(&fields, &ids);
        let sent = Message {
            group: 3,
            address,
            version,
            source: Muid::from_random(source),
            destination: Muid::new(destination & 0x0FFF_FFFF).unwrap(),
            body,
        };
        let mut out = Vec::new();
        sent.write(&mut out).unwrap();
        prop_assert_eq!(out.len(), sent.wire_len().unwrap());
        let expected = if version >= 2 { body } else { without_v2(body) };
        prop_assert_eq!(Message::read(3, &out).unwrap(), Message { body: expected, ..sent });
    }

    #[test]
    fn a_muid_from_random_bits_is_never_reserved_or_broadcast(bits in any::<u32>()) {
        let muid = Muid::from_random(bits);
        prop_assert!(!muid.is_reserved() && !muid.is_broadcast());
        prop_assert_eq!(Muid::from_bytes(muid.to_bytes()), Some(muid));
    }
}
