//! Tests of the conformance suite:
//! - The responder passes every check, for a device whose profiles are fixed,
//!   replace each other or play on several channels, and the suite leaves
//!   each device's profiles as it found them.
//! - The responder still passes on a port that echoes, on a port shared with
//!   another device or with one that misbehaves, and with profiles on a group
//!   other than the suite's.
//! - A device that doesn't reply fails the first check, and the suite stops.
//! - A device that breaks one rule fails or warns on the check for that rule,
//!   for the reason that it broke it, and passes the rest.
//! - A device that sends no Discovery from its new MUID after an Invalidate
//!   MUID warns, and one whose Discovery comes during the suite's next
//!   Discovery passes. A Discovery from the old MUID, from a MUID that the
//!   device kept, from another device or from the suite itself doesn't
//!   count. One from a device that no longer replies to a Discovery counts,
//!   and the suite checks it against MIDI-CI's rules.
//! - A device that doesn't announce Profile Configuration skips its five
//!   checks, and one that doesn't announce Process Inquiry its two.
//! - A device that announces Process Inquiry gets a reply to its
//!   capabilities and the framing of a report of no data checked, and fails
//!   for a capabilities reply from a channel or with a reserved feature, a
//!   report with no end, and a report's reply that announces a reserved kind
//!   or a kind that the inquiry didn't ask for, or sets its reserved byte.

#![cfg(feature = "alloc")]

mod common;

use common::rig::{Rig, TestDevice, identity};
use common::{DEFAULT_CC, MPE, PIANO, PIANO_DETAILS, piano};
use hapto_ci::conformance::{self, Loopback, Outcome, Port, Results};
use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Config, Discovery, Identity, Message, Muid, Offer,
    ProfileId, ProfileIds, ReportKinds,
};
use hapto_ci::{ReadError, Responder};

/// A rule that a [`Faulty`] port breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// Its Reply to Discovery names output path 0.
    OutputPath,
    /// Its Reply to Discovery comes on the next group.
    WrongGroup,
    /// It sends no NAK.
    NoNaks,
    /// It replies to a message for any MUID.
    RepliesToAnyone,
    /// It ignores an Invalidate MUID.
    KeepsMuid,
    /// It sends no Profile Enabled or Disabled Report.
    NoReports,
    /// Its function block's Reply to Profile Inquiry comes first.
    BlockFirst,
    /// Its groups' Replies to Profile Inquiry come before its channels'.
    GroupsFirst,
    /// Its function block sends two Replies to Profile Inquiry.
    TwoBlockReplies,
    /// It says that no channel is in use, whether a profile is on or off.
    NoChannels,
    /// It sends an ACK for an Invalidate MUID.
    AcksInvalidate,
    /// It sends its reports to one device.
    ReportsToOne,
    /// Its product instance id has a control character.
    BadEndpoint,
    /// It reports a profile that it doesn't offer on.
    ReportsUnoffered,
    /// It sends every message at MIDI-CI version 1.
    Version1,
    /// It also sends a SysEx that isn't MIDI-CI, an Identity Reply.
    NotCi,
    /// It sends its reports on the next group.
    ReportsOnNextGroup,
    /// Its Reply to Profile Inquiry lists each enabled profile as disabled
    /// too, as JUCE 8.0.12's does.
    EnabledAlsoDisabled,
    /// It refuses a Profile Details Inquiry with a NAK, as a device that
    /// doesn't support the optional message does.
    NoDetails,
    /// Every NAK that it sends has status 0x00.
    BareNaks,
    /// Its reply to details target 0x00 has a fifth byte.
    LongChannels,
    /// Its reply to details target 0x00 has three bytes.
    ShortChannels,
    /// Its reply to Process Inquiry Capabilities comes from channel 1.
    CapabilitiesFromChannel,
    /// It sends no End of MIDI Message Report.
    NoReportEnd,
    /// Its Reply to MIDI Message Report announces a kind that MIDI-CI
    /// reserves.
    ReportsReserved,
    /// Its Reply to MIDI Message Report announces every kind, whatever the
    /// inquiry asked for.
    ReportsAll,
    /// Its Reply to MIDI Message Report sets the reserved byte between the
    /// system and the channel bitmaps.
    ReservedByte,
    /// Its reply to Process Inquiry Capabilities sets a reserved feature.
    ReservedFeature,
    /// It sends no Discovery after an Invalidate MUID for its MUID.
    NoDiscovery,
    /// Its Discovery after an Invalidate MUID for its MUID comes back with
    /// the replies to the suite's next message.
    LateDiscovery,
    /// Its Discovery after an Invalidate MUID for its MUID comes from the old
    /// MUID.
    DiscoveryFromOldMuid,
    /// It ignores an Invalidate MUID, but sends a Discovery from the MUID
    /// that it keeps.
    KeepsMuidAndAnnounces,
    /// It ignores an Invalidate MUID, and another device on the port sends a
    /// Discovery meanwhile.
    KeepsMuidBesideAnnouncer,
    /// It sends no Reply to Discovery after an Invalidate MUID, but still
    /// sends its Discovery.
    NoReplyAfterInvalidate,
    /// The same, with its Discovery to one device.
    NoReplyAndDiscoveryToOne,
}

/// The profile that the suite's Set Profile On names, which no device
/// offers.
const NOBODY_S: ProfileId = ProfileId([0x7D, 0x00, 0x00, 0x7F, 0x7F]);

/// A port to a responder that breaks one rule.
struct Faulty {
    rig: Rig,
    fault: Fault,
    /// What a [`Fault::LateDiscovery`] holds back for the next exchange.
    held: Vec<(u8, Vec<u8>)>,
    /// The responder's MUID before the exchange under way.
    before: Muid,
    /// Whether an Invalidate MUID has come.
    invalidated: bool,
}

/// Returns the bytes of `message`, with its group.
fn written(message: Message<'_>) -> (u8, Vec<u8>) {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    (message.group, bytes)
}

impl Faulty {
    /// Returns a port to `rig` that breaks the rule that `fault` names.
    fn new(rig: Rig, fault: Fault) -> Faulty {
        Faulty {
            before: rig.responder.muid(),
            rig,
            fault,
            held: Vec::new(),
            invalidated: false,
        }
    }

    /// Returns a reply to details target 0x00, broken as the fault says.
    fn channels(&self, message: Message<'_>, profile: ProfileId, data: &[u8]) -> (u8, Vec<u8>) {
        let none = [0, 0, data[2], data[3]];
        let long = [data[0], data[1], data[2], data[3], 0];
        let data = match self.fault {
            Fault::NoChannels => &none[..],
            Fault::LongChannels => &long[..],
            _ => &data[..3],
        };
        let body = Body::DetailsReply {
            profile,
            target: 0,
            data,
        };
        written(Message { body, ..message })
    }

    /// Returns what the responder sent of Process Inquiry, broken as the
    /// fault says, or `None` for a message that the fault leaves alone.
    fn break_process(&self, message: Message<'_>) -> Option<Vec<(u8, Vec<u8>)>> {
        Some(match (self.fault, message.body) {
            (Fault::CapabilitiesFromChannel, Body::ProcessCapabilitiesReply { .. }) => {
                vec![written(Message {
                    address: Address::Channel(0),
                    ..message
                })]
            }
            (Fault::NoReportEnd, Body::ReportEnd) => vec![],
            (Fault::ReportsReserved, Body::ReportReply(kinds)) => {
                let body = Body::ReportReply(ReportKinds {
                    note: kinds.note | 0x40,
                    ..kinds
                });
                vec![written(Message { body, ..message })]
            }
            (Fault::ReportsAll, Body::ReportReply(_)) => {
                let body = Body::ReportReply(ReportKinds::ALL);
                vec![written(Message { body, ..message })]
            }
            (Fault::ReservedByte, Body::ReportReply(_)) => {
                let (group, mut bytes) = written(message);
                bytes[14] = 0x01;
                vec![(group, bytes)]
            }
            (Fault::ReservedFeature, Body::ProcessCapabilitiesReply { features }) => {
                let body = Body::ProcessCapabilitiesReply {
                    features: features | 0x02,
                };
                vec![written(Message { body, ..message })]
            }
            _ => return None,
        })
    }

    /// Returns what the responder sent, broken as the fault says.
    fn break_rule(&self, message: Message<'_>, bytes: Vec<u8>) -> Vec<(u8, Vec<u8>)> {
        let is_report = matches!(
            message.body,
            Body::ProfileEnabled { .. } | Body::ProfileDisabled { .. }
        );
        match (self.fault, message.body) {
            (
                Fault::OutputPath,
                Body::DiscoveryReply {
                    mut device,
                    function_block,
                },
            ) => {
                device.output_path = 0;
                let body = Body::DiscoveryReply {
                    device,
                    function_block,
                };
                vec![written(Message { body, ..message })]
            }
            (Fault::WrongGroup, Body::DiscoveryReply { .. }) => vec![written(Message {
                group: message.group + 1,
                ..message
            })],
            (Fault::NoNaks, Body::Nak(_)) => vec![],
            (Fault::EnabledAlsoDisabled, Body::ProfileReply { enabled, disabled }) => {
                let both: Vec<ProfileId> = enabled.iter().chain(disabled.iter()).collect();
                let on: Vec<ProfileId> = enabled.iter().collect();
                let body = Body::ProfileReply {
                    enabled: ProfileIds::new(&on),
                    disabled: ProfileIds::new(&both),
                };
                vec![written(Message { body, ..message })]
            }
            (Fault::ReportsOnNextGroup, _) if is_report => vec![written(Message {
                group: message.group + 1,
                ..message
            })],
            (Fault::NoReports, _) if is_report => vec![],
            (Fault::ReportsToOne, _) if is_report => vec![written(Message {
                destination: piano(),
                ..message
            })],
            (
                Fault::NoChannels | Fault::LongChannels | Fault::ShortChannels,
                Body::DetailsReply {
                    profile,
                    target: 0,
                    data,
                },
            ) => vec![self.channels(message, profile, data)],
            (Fault::TwoBlockReplies, Body::ProfileReply { .. })
                if message.address == Address::FunctionBlock =>
            {
                vec![(message.group, bytes.clone()), (message.group, bytes)]
            }
            (Fault::BadEndpoint, Body::EndpointReply { status, .. }) => {
                let body = Body::EndpointReply {
                    status,
                    data: b"UNIT\x1F",
                };
                vec![written(Message { body, ..message })]
            }
            (Fault::NoDetails, Body::DetailsReply { profile, .. }) => {
                let refusal = Acknowledgement {
                    original: 0x28,
                    status: 0x01,
                    details: profile.0,
                    ..Acknowledgement::default()
                };
                vec![written(Message {
                    body: Body::Nak(refusal),
                    ..message
                })]
            }
            (Fault::BareNaks, Body::Nak(refusal)) => {
                let bare = Acknowledgement {
                    status: 0x00,
                    ..refusal
                };
                vec![written(Message {
                    body: Body::Nak(bare),
                    ..message
                })]
            }
            (Fault::Version1, _) => vec![written(Message {
                version: 0x01,
                ..message
            })],
            _ => vec![(message.group, bytes)],
        }
    }

    /// Returns what the responder sent of Discovery, broken as the fault
    /// says, or `None` for a message that the fault leaves alone.
    fn break_discovery(&self, message: Message<'_>) -> Option<Vec<(u8, Vec<u8>)>> {
        Some(match (self.fault, message.body) {
            (Fault::NoDiscovery, Body::Discovery(_)) => vec![],
            (Fault::DiscoveryFromOldMuid, Body::Discovery(_)) => vec![written(Message {
                source: self.before,
                ..message
            })],
            (
                Fault::NoReplyAfterInvalidate | Fault::NoReplyAndDiscoveryToOne,
                Body::DiscoveryReply { .. },
            ) if self.invalidated => vec![],
            (Fault::NoReplyAndDiscoveryToOne, Body::Discovery(_)) => vec![written(Message {
                destination: piano(),
                ..message
            })],
            _ => return None,
        })
    }

    /// Returns the Discovery that comes back on `group` in place of the
    /// device's reaction to an Invalidate MUID: one from the MUID that the
    /// device keeps, or one from another device on the port.
    fn discovery_instead(&self, group: u8) -> (u8, Vec<u8>) {
        let (from, model) = if self.fault == Fault::KeepsMuidAndAnnounces {
            (self.before, identity().model)
        } else {
            (Muid::new(NEIGHBOUR).expect("28 bits"), 9)
        };
        let device = Discovery {
            identity: Identity {
                model,
                ..identity()
            },
            categories: Categories::PROFILES,
            max_sysex: 512,
            output_path: 0,
        };
        let body = Body::Discovery(device);
        written(Message::new(
            group,
            Address::FunctionBlock,
            from,
            Muid::BROADCAST,
            body,
        ))
    }
}

impl Port for Faulty {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let mut incoming = sysex.to_vec();
        self.before = self.rig.responder.muid();
        if let Ok(message) = Message::read(group, sysex) {
            let source = self.before;
            self.invalidated |= matches!(message.body, Body::InvalidateMuid { .. });
            match (self.fault, message.body) {
                (Fault::KeepsMuid, Body::InvalidateMuid { .. }) => return,
                (
                    Fault::KeepsMuidAndAnnounces | Fault::KeepsMuidBesideAnnouncer,
                    Body::InvalidateMuid { .. },
                ) => {
                    replies.push(self.discovery_instead(group));
                    return;
                }
                (Fault::AcksInvalidate, Body::InvalidateMuid { .. }) => {
                    let ack = Message::new(
                        group,
                        Address::FunctionBlock,
                        source,
                        message.source,
                        Body::Ack(Acknowledgement::default()),
                    );
                    replies.push(written(ack));
                }
                (Fault::ReportsUnoffered, Body::SetProfileOn { profile, .. })
                    if profile == NOBODY_S =>
                {
                    let report = Message::new(
                        group,
                        message.address,
                        source,
                        Muid::BROADCAST,
                        Body::ProfileEnabled {
                            profile,
                            channels: 1,
                        },
                    );
                    replies.push(written(report));
                }
                (Fault::RepliesToAnyone, _) if !message.destination.is_broadcast() => {
                    incoming = written(Message {
                        destination: source,
                        ..message
                    })
                    .1;
                }
                _ => {}
            }
        }
        let mut sent = self.rig.send_bytes(group, &incoming);
        sent.extend(self.rig.tick());
        let mut broken: Vec<(u8, Vec<u8>)> = Vec::new();
        for (group, bytes) in sent {
            let message = Message::read(group, &bytes).expect("a message");
            let special = self
                .break_process(message)
                .or_else(|| self.break_discovery(message));
            match special {
                Some(special) => broken.extend(special),
                None => broken.extend(self.break_rule(message, bytes.clone())),
            }
        }
        // A reply moves to the front: the function block's, or each group's.
        let first = match self.fault {
            Fault::BlockFirst => Some(Address::FunctionBlock),
            Fault::GroupsFirst => Some(Address::Group),
            _ => None,
        };
        if let Some(first) = first {
            broken.sort_by_key(|(group, bytes)| {
                Message::read(*group, bytes).is_ok_and(|message| {
                    !(matches!(message.body, Body::ProfileReply { .. }) && message.address == first)
                })
            });
        }
        if self.fault == Fault::LateDiscovery {
            let (late, now) = broken.into_iter().partition(|(group, bytes)| {
                Message::read(*group, bytes)
                    .is_ok_and(|message| matches!(message.body, Body::Discovery(_)))
            });
            broken = now;
            broken.extend(std::mem::replace(&mut self.held, late));
        }
        if self.fault == Fault::NotCi {
            broken.push((
                group,
                vec![0x7E, 0x7F, 0x06, 0x02, 0x7D, 0, 0, 0, 0, 1, 0, 0, 0],
            ));
        }
        replies.extend(broken);
    }
}

/// A port that echoes what it sends, ahead of the device's replies.
struct Echoing<P>(P);

impl<P: Port> Port for Echoing<P> {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        replies.push((group, sysex.to_vec()));
        self.0.exchange(group, sysex, replies);
    }
}

/// A port shared by two devices, the first of which replies first.
struct Shared(Rig, Rig);

impl Port for Shared {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        for rig in [&mut self.0, &mut self.1] {
            replies.extend(rig.send_bytes(group, sysex));
            replies.extend(rig.tick());
        }
    }
}

/// The checks that a fault breaks: the start of each rule, its outcome, and
/// part of its reason.
type Expected = &'static [(&'static str, &'static str, &'static str)];

/// A port shared with a device that misbehaves. On every exchange it sends the
/// suite a function block's Reply to Profile Inquiry and a report to the suite
/// alone, and from the second Discovery on it replies to each before the
/// device does, with another identity.
struct Noisy {
    rig: Rig,
    exchanges: usize,
}

/// The misbehaving device's MUID.
const NEIGHBOUR: u32 = 0x0777_7777;

impl Port for Noisy {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let read = Message::read(group, sysex);
        let suite = match read {
            Ok(message) => message.source,
            Err(ReadError::Version(header) | ReadError::Malformed(header)) => header.source,
            Err(_) => Muid::BROADCAST,
        };
        let neighbour = Muid::new(NEIGHBOUR).expect("28 bits");
        let discovery = read.is_ok_and(|message| matches!(message.body, Body::Discovery(_)));
        if discovery && self.exchanges > 0 {
            let device = Discovery {
                identity: Identity {
                    model: 9,
                    ..identity()
                },
                categories: Categories::PROFILES,
                max_sysex: 512,
                output_path: 5,
            };
            let body = Body::DiscoveryReply {
                device,
                function_block: None,
            };
            let reply = Message::new(group, Address::FunctionBlock, neighbour, suite, body);
            replies.push(written(reply));
        }
        replies.extend(self.rig.send_bytes(group, sysex));
        replies.extend(self.rig.tick());
        let empty = Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::NONE,
        };
        let block = Message::new(group, Address::FunctionBlock, neighbour, suite, empty);
        replies.push(written(block));
        let to_one = Body::ProfileEnabled {
            profile: PIANO,
            channels: 1,
        };
        let report = Message::new(group, Address::Channel(0), neighbour, suite, to_one);
        replies.push(written(report));
        self.exchanges += 1;
    }
}

/// Returns the device that the suite runs against, with details for the
/// Piano Profile.
fn piano_device() -> TestDevice {
    TestDevice {
        details: Some(PIANO_DETAILS.to_vec()),
        ..TestDevice::piano()
    }
}

/// Returns the checks that didn't pass, as the start of their rule, their
/// outcome without its reason, and the reason.
fn not_passed(results: &Results) -> Vec<(String, &'static str, String)> {
    results
        .checks
        .iter()
        .filter_map(|check| {
            let (kind, reason) = match &check.outcome {
                Outcome::Passed => return None,
                Outcome::Failed(reason) => ("failed", reason),
                Outcome::Warned(reason) => ("warned", reason),
                Outcome::Skipped(reason) => ("skipped", reason),
            };
            let start: String = check.rule.chars().take(30).collect();
            Some((start, kind, reason.clone()))
        })
        .collect()
}

/// Runs the suite against `device` in the same process, and checks that it
/// passes everything and leaves the device's profiles as they were.
fn passes_and_restores(device: TestDevice) -> TestDevice {
    let mut device = device;
    let before = device.offers.clone();
    let mut rig = Rig::reporting(TestDevice::default());
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut device),
        0,
        0xC0FFEE,
    );
    assert!(
        results
            .checks
            .iter()
            .all(|check| check.outcome == Outcome::Passed),
        "{results}"
    );
    assert_eq!(results.checks.len(), 18);
    assert_eq!(device.offers, before);
    device
}

#[test]
fn the_responder_passes_every_check_and_its_profiles_end_as_they_were() {
    let device = passes_and_restores(piano_device());
    // Each profile was turned off and on again, or on and off.
    assert_eq!(device.changes.len(), 10);
}

#[test]
fn a_device_with_fixed_replacing_or_multichannel_profiles_ends_as_it_was() {
    passes_and_restores(TestDevice {
        fixed: true,
        ..piano_device()
    });
    passes_and_restores(TestDevice {
        exclusive: vec![(PIANO, DEFAULT_CC)],
        ..piano_device()
    });
    let mut mpe = piano_device();
    mpe.offers[2].on = true;
    mpe.offers[2].channels = 8;
    passes_and_restores(mpe);
}

#[test]
fn the_responder_passes_on_a_port_that_echoes() {
    let mut device = piano_device();
    let mut rig = Rig::reporting(TestDevice::default());
    let mut port = Echoing(Loopback::new(&mut rig.responder, &mut device));
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
}

#[test]
fn the_responder_passes_on_a_port_shared_with_another_device() {
    let mut other = Config::new(Identity {
        model: 9,
        ..identity()
    });
    other.function_block = Some(0);
    // Its own random bits, so that the two devices take different MUIDs.
    let second = Rig {
        responder: Responder::new(other, 0xB0B).expect("a valid configuration"),
        device: TestDevice::piano(),
    };
    let port = &mut Shared(Rig::reporting(piano_device()), second);
    let results = conformance::run(port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(
        results.device.map(|device| device.device.identity),
        Some(identity())
    );
    // The other device was left alone.
    assert!(port.1.device.changes.is_empty());
}

#[test]
fn the_responder_passes_beside_a_device_that_misbehaves() {
    let mut port = Noisy {
        rig: Rig::reporting(piano_device()),
        exchanges: 0,
    };
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
}

#[test]
fn the_responder_passes_with_profiles_on_another_group() {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.groups = 2;
    config.report = ReportKinds::NOTES;
    let device = TestDevice {
        offers: vec![
            Offer::channel(PIANO, 1, 0, true),
            Offer::group(MPE, 1, false),
        ],
        ..TestDevice::default()
    };
    let mut rig = Rig::with(config, device);
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        0xC0FFEE,
    );
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(rig.device.changes.len(), 4);
}

#[test]
fn a_device_that_does_not_reply_fails_the_first_check_and_the_suite_stops() {
    struct Silent;
    impl Port for Silent {
        fn exchange(&mut self, _: u8, _: &[u8], _: &mut Vec<(u8, Vec<u8>)>) {}
    }
    let results = conformance::run(&mut Silent, 0, 1);
    assert_eq!(results.device, None);
    assert_eq!(results.checks.len(), 1);
    assert!(results.checks[0].outcome.is_failure());
    assert!(!results.passed());
}

/// Each fault, with the checks that it breaks.
const FAULTS: [(Fault, Expected); 35] = [
    (
        Fault::OutputPath,
        &[("A Reply to Discovery repeats t", "failed", "output path 0")],
    ),
    (
        Fault::WrongGroup,
        &[("A device replies to a Discover", "failed", "on group 1")],
    ),
    (
        Fault::NoNaks,
        &[
            ("A message that the device does", "warned", "no NAK"),
            ("A message whose version sets a", "failed", "no NAK"),
            ("A malformed message gets NAK 0", "warned", "no NAK"),
            ("Set Profile On for a profile t", "warned", "no NAK"),
        ],
    ),
    (
        Fault::RepliesToAnyone,
        &[("A device ignores a message for", "failed", "another MUID")],
    ),
    (
        Fault::KeepsMuid,
        &[
            ("An Invalidate MUID for the dev", "failed", "kept its MUID"),
            ("A device whose MUID is invalid", "warned", "no Discovery"),
        ],
    ),
    (
        Fault::NoReports,
        &[("Set Profile On and Off each ge", "failed", "no report")],
    ),
    (
        Fault::BlockFirst,
        &[("A Profile Inquiry at the funct", "failed", "last reply")],
    ),
    (
        Fault::GroupsFirst,
        &[("A Profile Inquiry at the funct", "failed", "channels first")],
    ),
    (
        Fault::TwoBlockReplies,
        &[
            ("A Profile Inquiry at the funct", "failed", "more than one"),
            ("A Reply to Profile Inquiry lis", "failed", "listed twice"),
        ],
    ),
    (
        Fault::NoChannels,
        &[("A Profile Details Inquiry for ", "failed", "on with 0")],
    ),
    (
        Fault::AcksInvalidate,
        &[("An Invalidate MUID for the dev", "failed", "replied to the")],
    ),
    (
        Fault::ReportsToOne,
        &[("Every message that the device ", "failed", "destination")],
    ),
    (
        Fault::BadEndpoint,
        &[
            ("An Inquiry: Endpoint Informati", "failed", "breaks a rule"),
            (
                "Every message that the device ",
                "failed",
                "product instance id",
            ),
        ],
    ),
    (
        Fault::ReportsUnoffered,
        &[(
            "Set Profile On for a profile t",
            "failed",
            "reported the profile",
        )],
    ),
    (
        Fault::Version1,
        &[
            ("A Reply to Discovery repeats t", "skipped", "version 1"),
            ("A Profile Details Inquiry for ", "skipped", "version 1"),
        ],
    ),
    (
        Fault::ReportsOnNextGroup,
        &[("Set Profile On and Off each ge", "failed", "no report")],
    ),
    (
        Fault::EnabledAlsoDisabled,
        &[(
            "A Reply to Profile Inquiry lis",
            "failed",
            "listed both enabled and disabled",
        )],
    ),
    (Fault::NotCi, &[]),
    (Fault::NoDetails, &[]),
    // Any NAK refuses an unoffered profile, but the other two must say
    // why.
    (
        Fault::BareNaks,
        &[
            ("A message that the device does", "warned", "status 0x00"),
            ("A message whose version sets a", "failed", "status 0x00"),
            ("A malformed message gets NAK 0", "warned", "status 0x00"),
        ],
    ),
    (
        Fault::LongChannels,
        &[(
            "A Profile Details Inquiry for ",
            "failed",
            "5 bytes instead of 4",
        )],
    ),
    (
        Fault::ShortChannels,
        &[(
            "A Profile Details Inquiry for ",
            "failed",
            "3 bytes instead of 4",
        )],
    ),
    (
        Fault::CapabilitiesFromChannel,
        &[
            ("An Inquiry: Process Inquiry Ca", "failed", "Channel(0)"),
            (
                "Every message that the device ",
                "failed",
                "an address that MIDI-CI doesn't allow",
            ),
        ],
    ),
    (
        Fault::NoReportEnd,
        &[(
            "A MIDI Message Report of no da",
            "failed",
            "0x43 from FunctionBlock",
        )],
    ),
    (
        Fault::ReportsReserved,
        &[("A MIDI Message Report of no da", "failed", "announces")],
    ),
    (
        Fault::ReportsAll,
        &[("A MIDI Message Report of no da", "failed", "announces")],
    ),
    (
        Fault::ReservedByte,
        &[("A MIDI Message Report of no da", "failed", "reserved byte")],
    ),
    (
        Fault::ReservedFeature,
        &[(
            "An Inquiry: Process Inquiry Ca",
            "failed",
            "reserved features",
        )],
    ),
    (
        Fault::NoDiscovery,
        &[("A device whose MUID is invalid", "warned", "no Discovery")],
    ),
    // The suite waits for the Discovery through its own Discovery after the
    // Invalidate MUID.
    (Fault::LateDiscovery, &[]),
    (
        Fault::DiscoveryFromOldMuid,
        &[("A device whose MUID is invalid", "warned", "no Discovery")],
    ),
    (
        Fault::KeepsMuidAndAnnounces,
        &[
            ("An Invalidate MUID for the dev", "failed", "kept its MUID"),
            ("A device whose MUID is invalid", "warned", "no Discovery"),
        ],
    ),
    (
        Fault::KeepsMuidBesideAnnouncer,
        &[
            ("An Invalidate MUID for the dev", "failed", "kept its MUID"),
            ("A device whose MUID is invalid", "warned", "no Discovery"),
        ],
    ),
    // Its Discovery still counts, through the device's identity.
    (
        Fault::NoReplyAfterInvalidate,
        &[(
            "An Invalidate MUID for the dev",
            "failed",
            "no Reply to Discovery came back afterwards",
        )],
    ),
    // And the suite checks it against the rules.
    (
        Fault::NoReplyAndDiscoveryToOne,
        &[
            (
                "An Invalidate MUID for the dev",
                "failed",
                "no Reply to Discovery came back afterwards",
            ),
            ("Every message that the device ", "failed", "destination"),
        ],
    ),
];

#[test]
fn a_device_that_breaks_one_rule_fails_or_warns_on_that_rule_alone() {
    for (fault, expected) in FAULTS {
        let mut port = Faulty::new(Rig::reporting(piano_device()), fault);
        let results = conformance::run(&mut port, 0, 0xC0FFEE);
        let found = not_passed(&results);
        assert_eq!(found.len(), expected.len(), "{fault:?}:\n{results}");
        for ((rule, kind, reason), (start, outcome, because)) in found.iter().zip(expected) {
            assert_eq!(
                (rule.as_str(), *kind),
                (*start, *outcome),
                "{fault:?}:\n{results}"
            );
            assert!(reason.contains(because), "{fault:?}: {reason}");
        }
    }
}

#[test]
fn the_suite_s_own_discovery_never_counts_as_the_device_s() {
    // A device that announces the suite's own identity and keeps its MUID,
    // on a port that echoes. So the suite knows no new MUID, and its own
    // Discovery comes back with the device's identity.
    let mut config = Config::new(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 0x7F,
        model: 0x7F,
        revision: [0, 1, 0, 0],
    });
    config.function_block = Some(0);
    config.product_instance_id = Some("UNIT-0001".into());
    config.report = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    let rig = Rig::with(config, piano_device());
    let mut port = Echoing(Faulty::new(rig, Fault::KeepsMuid));
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    let found = not_passed(&results);
    let found: Vec<(&str, &str)> = found
        .iter()
        .map(|(start, kind, _)| (start.as_str(), *kind))
        .collect();
    assert_eq!(
        found,
        [
            ("An Invalidate MUID for the dev", "failed"),
            ("A device whose MUID is invalid", "warned"),
        ],
        "{results}"
    );
}

#[test]
fn a_device_without_profile_configuration_or_process_inquiry_skips_their_checks() {
    let mut config = Config::new(identity());
    config.profiles = false;
    let mut rig = Rig::with(config, TestDevice::piano());
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        7,
    );
    let skipped = not_passed(&results);
    let starts: Vec<&str> = skipped.iter().map(|(start, _, _)| start.as_str()).collect();
    assert_eq!(
        starts,
        [
            "A Profile Inquiry at the funct",
            "A Reply to Profile Inquiry lis",
            "A Profile Details Inquiry for ",
            "Set Profile On for a profile t",
            "Set Profile On and Off each ge",
            "An Inquiry: Process Inquiry Ca",
            "A MIDI Message Report of no da",
        ]
    );
    assert!(skipped.iter().all(|(_, kind, _)| *kind == "skipped"));
    assert!(results.passed());
}
