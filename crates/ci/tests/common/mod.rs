//! What the tests share: two devices, a message of every kind, and a
//! responder with a device to reply for.

#![allow(dead_code, reason = "each test binary uses only some of it")]

#[cfg(feature = "pe")]
pub(crate) mod pe;
#[cfg(feature = "alloc")]
pub(crate) mod rig;

use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Discovery, Identity, Message, Muid, ProfileId,
    ProfileIds, PropertyCapabilities, PropertyChunk, ReportKinds, ack, nak, report,
};

/// The Piano Profile at level 0x01.
pub(crate) const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// The Default Control Change Mapping Profile at level 0x01.
pub(crate) const DEFAULT_CC: ProfileId = ProfileId::standard(0x21, 0x00, 0x01, 0x01);
/// The MPE Profile.
pub(crate) const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);

/// The 31 bytes of a piano's reply to details target 0x40, as the Piano
/// Profile's Table 23 lays them out. They say that the piano is a tone
/// generator and no sender, which receiver features it supports, that it plays
/// A0 to C8, and that it has no rendering delay.
pub(crate) const PIANO_DETAILS: [u8; 31] = [
    0x02, // a tone generator
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // nothing as a sender
    0x7E, 0x3F, 0x3C, 0x08, 0x18, 0x38, 0x04, 0x00, 0x00, // as a receiver
    0x00, 0x00, // no fixed size
    0x00, // the highest damper moves with RC 41 0A
    0x15, 0x6C, // A0 to C8
    0x00, 0x00, 0x00, 0x00, // as fast as possible
];

static ENABLED: [ProfileId; 1] = [PIANO];
static DISABLED: [ProfileId; 2] = [DEFAULT_CC, MPE];

/// Returns the initiator's MUID, 0x0A1B2C3.
pub(crate) fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// Returns the responder's MUID, 0x0654321.
pub(crate) fn piano() -> Muid {
    Muid::new(0x0654321).expect("28 bits")
}

/// Returns what a research device announces.
pub(crate) fn device(output_path: u8) -> Discovery {
    Discovery {
        identity: Identity {
            manufacturer: [0x7D, 0, 0],
            family: 1,
            model: 1,
            revision: [0, 1, 0, 0],
        },
        categories: Categories::PROFILES
            | Categories::PROPERTY_EXCHANGE
            | Categories::PROCESS_INQUIRY,
        max_sysex: 8192,
        output_path,
    }
}

/// Returns a Property Exchange chunk with this header and data.
pub(crate) fn chunk(header: &'static [u8], data: &'static [u8]) -> PropertyChunk<'static> {
    PropertyChunk {
        request: 3,
        header,
        chunks: 1,
        chunk: 1,
        data,
    }
}

/// Returns a body of every kind that MIDI-CI v1.2 defines, and one that it
/// doesn't.
pub(crate) fn bodies() -> Vec<Body<'static>> {
    let mut all = management();
    all.extend(profiles());
    all.extend(properties());
    all.extend(processes());
    all.push(Body::Unknown {
        sub_id: 0x10,
        data: &[1, 2, 3],
    });
    all
}

/// Returns a body of each management message.
fn management() -> Vec<Body<'static>> {
    vec![
        Body::Discovery(device(1)),
        Body::DiscoveryReply {
            device: device(1),
            function_block: Some(0),
        },
        Body::DiscoveryReply {
            device: device(0),
            function_block: None,
        },
        Body::EndpointInquiry { status: 0 },
        Body::EndpointReply {
            status: 0,
            data: b"UNIT-0001",
        },
        Body::Ack(Acknowledgement {
            original: 0x34,
            status: ack::TIMEOUT_WAIT,
            status_data: 20,
            details: [3, 1, 0, 0, 0],
            text: b"",
        }),
        Body::InvalidateMuid { target: piano() },
        Body::Nak(Acknowledgement {
            original: 0x28,
            status: nak::PROFILE_NOT_SUPPORTED,
            status_data: 0,
            details: DEFAULT_CC.0,
            text: b"No default CC mapping here",
        }),
    ]
}

/// Returns a body of each Profile Configuration message.
fn profiles() -> Vec<Body<'static>> {
    vec![
        Body::ProfileInquiry,
        Body::ProfileReply {
            enabled: ProfileIds::new(&ENABLED),
            disabled: ProfileIds::new(&DISABLED),
        },
        Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::NONE,
        },
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        },
        Body::SetProfileOff { profile: PIANO },
        Body::ProfileEnabled {
            profile: PIANO,
            channels: 1,
        },
        Body::ProfileDisabled {
            profile: MPE,
            channels: 16,
        },
        Body::ProfileAdded { profile: PIANO },
        Body::ProfileRemoved { profile: PIANO },
        Body::DetailsInquiry {
            profile: PIANO,
            target: 0x40,
        },
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &PIANO_DETAILS,
        },
        Body::DetailsReply {
            profile: MPE,
            target: 0x00,
            data: &[1, 0, 16, 0],
        },
        Body::ProfileData {
            profile: MPE,
            data: &[0x00],
        },
    ]
}

/// Returns a body of each Property Exchange message.
fn properties() -> Vec<Body<'static>> {
    vec![
        Body::PropertyCapabilities(PropertyCapabilities {
            requests: 4,
            major: 0,
            minor: 0,
        }),
        Body::PropertyCapabilitiesReply(PropertyCapabilities {
            requests: 1,
            major: 0,
            minor: 2,
        }),
        Body::PropertyGet(chunk(br#"{"resource":"DeviceInfo"}"#, b"")),
        Body::PropertyGetReply(chunk(br#"{"status":200}"#, br#"{"model":"Test Piano"}"#)),
        Body::PropertySet(chunk(br#"{"resource":"X-Lid"}"#, b"3")),
        Body::PropertySetReply(chunk(br#"{"status":200}"#, b"")),
        Body::Subscription(chunk(
            br#"{"command":"start","resource":"ChannelList"}"#,
            b"",
        )),
        Body::SubscriptionReply(chunk(br#"{"status":200,"subscribeId":"a1"}"#, b"")),
        Body::Notify(chunk(br#"{"status":144}"#, b"")),
    ]
}

/// Returns a body of each Process Inquiry message.
fn processes() -> Vec<Body<'static>> {
    let kinds = ReportKinds {
        system: 0,
        channel: 0b0000_0110,
        note: 0b0000_1001,
    };
    vec![
        Body::ProcessCapabilities,
        Body::ProcessCapabilitiesReply { features: 1 },
        Body::ReportInquiry {
            control: report::FULL,
            kinds,
        },
        Body::ReportReply(kinds),
        Body::ReportEnd,
    ]
}

/// Returns a message from the initiator, at an address and to a destination
/// that MIDI-CI allows for its body.
pub(crate) fn message(body: Body<'static>) -> Message<'static> {
    let address = match body.sub_id() {
        0x20..=0x2F | 0x42..=0x44 => Address::Channel(0),
        _ => Address::FunctionBlock,
    };
    let destination = match body {
        Body::Discovery(_)
        | Body::InvalidateMuid { .. }
        | Body::ProfileEnabled { .. }
        | Body::ProfileDisabled { .. }
        | Body::ProfileAdded { .. }
        | Body::ProfileRemoved { .. } => Muid::BROADCAST,
        _ => piano(),
    };
    Message::new(0, address, daw(), destination, body)
}

/// Returns `body` as a version 1 message reads it, with the fields that
/// version 2 added set to 0 or `None`.
pub(crate) fn without_v2(body: Body<'_>) -> Body<'_> {
    match body {
        Body::Discovery(device) => Body::Discovery(Discovery {
            output_path: 0,
            ..device
        }),
        Body::DiscoveryReply { device, .. } => Body::DiscoveryReply {
            device: Discovery {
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
            Body::PropertyCapabilities(PropertyCapabilities {
                major: 0,
                minor: 0,
                ..capabilities
            })
        }
        Body::PropertyCapabilitiesReply(capabilities) => {
            Body::PropertyCapabilitiesReply(PropertyCapabilities {
                major: 0,
                minor: 0,
                ..capabilities
            })
        }
        other => other,
    }
}

/// Returns the message's bytes.
pub(crate) fn bytes(message: &Message<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    message
        .write(&mut out)
        .expect("every shared message can be written");
    out
}
