//! Tests of the conformance suite:
//! - The responder passes every check, and the suite leaves the device's
//!   profiles as it found them.
//! - A device that doesn't answer fails the first check, and the suite stops.
//! - A device that breaks one rule fails or warns on the check for that rule
//!   and passes the rest, for each rule that a port can break.

mod common;

use common::rig::{Rig, TestDevice};
use common::{PIANO_DETAILS, piano};
use hapto_ci::conformance::{self, Loopback, Outcome, Port, Report};
use hapto_ci::{Acknowledgement, Address, Body, Message};

/// A rule that a [`Faulty`] port breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// Its Reply to Discovery names output path 0.
    OutputPath,
    /// Its Reply to Discovery comes on the next group.
    WrongGroup,
    /// It sends no NAK.
    NoNaks,
    /// It answers a message for any MUID.
    AnswersAnyone,
    /// It ignores an Invalidate MUID.
    KeepsMuid,
    /// It sends no Profile Enabled or Disabled Report.
    NoReports,
    /// Its function block's Reply to Profile Inquiry comes first.
    BlockFirst,
    /// Its groups' Replies to Profile Inquiry come before its channels'.
    GroupsFirst,
    /// It says that no channel is in use, whether a profile is on or off.
    NoChannels,
    /// It sends an ACK for an Invalidate MUID.
    AcksInvalidate,
    /// It sends its reports to one device.
    ReportsToOne,
}

/// A port to a responder that breaks one rule.
struct Faulty {
    rig: Rig,
    fault: Fault,
}

impl Faulty {
    /// Returns what the responder sends, broken as the fault says.
    fn break_rule(&self, message: Message<'_>, bytes: Vec<u8>) -> Option<(u8, Vec<u8>)> {
        let rewrite = |message: Message<'_>| {
            let mut bytes = Vec::new();
            message.write(&mut bytes).expect("a message");
            Some((message.group, bytes))
        };
        match (self.fault, message.body) {
            (
                Fault::OutputPath,
                Body::DiscoveryReply {
                    mut device,
                    function_block,
                },
            ) => {
                device.output_path = 0;
                rewrite(Message {
                    body: Body::DiscoveryReply {
                        device,
                        function_block,
                    },
                    ..message
                })
            }
            (Fault::WrongGroup, Body::DiscoveryReply { .. }) => rewrite(Message {
                group: message.group + 1,
                ..message
            }),
            (Fault::NoNaks, Body::Nak(_))
            | (Fault::NoReports, Body::ProfileEnabled { .. } | Body::ProfileDisabled { .. }) => {
                None
            }
            (
                Fault::NoChannels,
                Body::DetailsReply {
                    profile,
                    target: 0,
                    data,
                },
            ) => {
                let none = [0, 0, data[2], data[3]];
                rewrite(Message {
                    body: Body::DetailsReply {
                        profile,
                        target: 0,
                        data: &none,
                    },
                    ..message
                })
            }
            (Fault::ReportsToOne, Body::ProfileEnabled { .. } | Body::ProfileDisabled { .. }) => {
                rewrite(Message {
                    destination: piano(),
                    ..message
                })
            }
            _ => Some((message.group, bytes)),
        }
    }
}

impl Port for Faulty {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let mut incoming = sysex.to_vec();
        if let Ok(message) = Message::read(group, sysex) {
            match (self.fault, message.body) {
                (Fault::KeepsMuid, Body::InvalidateMuid { .. }) => return,
                (Fault::AcksInvalidate, Body::InvalidateMuid { .. }) => {
                    let ack = Message::new(
                        group,
                        Address::FunctionBlock,
                        self.rig.responder.muid(),
                        message.source,
                        Body::Ack(Acknowledgement::default()),
                    );
                    let mut bytes = Vec::new();
                    ack.write(&mut bytes).expect("an ACK");
                    replies.push((group, bytes));
                }
                (Fault::AnswersAnyone, _) if !message.destination.is_broadcast() => {
                    incoming.clear();
                    let mine = Message {
                        destination: self.rig.responder.muid(),
                        ..message
                    };
                    mine.write(&mut incoming).expect("a message");
                }
                _ => {}
            }
        }
        let mut sent = self.rig.send_bytes(group, &incoming);
        sent.extend(self.rig.tick());
        let mut broken: Vec<(u8, Vec<u8>)> = Vec::new();
        for (group, bytes) in sent {
            let message = Message::read(group, &bytes).expect("a message");
            if let Some(kept) = self.break_rule(message, bytes.clone()) {
                broken.push(kept);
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
        replies.extend(broken);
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

/// Returns the checks that didn't pass, as the start of their rule and their
/// outcome without its reason.
fn not_passed(report: &Report) -> Vec<(String, &'static str)> {
    report
        .checks
        .iter()
        .filter_map(|check| {
            let kind = match check.outcome {
                Outcome::Passed => return None,
                Outcome::Failed(_) => "failed",
                Outcome::Warned(_) => "warned",
                Outcome::Skipped(_) => "skipped",
            };
            let start: String = check.rule.chars().take(30).collect();
            Some((start, kind))
        })
        .collect()
}

#[test]
fn the_responder_passes_every_check_and_its_profiles_end_as_they_were() {
    let mut device = piano_device();
    let before = device.offers.clone();
    let mut rig = Rig::new(TestDevice::default());
    let report = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut device),
        0,
        0xC0FFEE,
    );
    assert!(
        report
            .checks
            .iter()
            .all(|check| check.outcome == Outcome::Passed),
        "{report}"
    );
    assert_eq!(report.checks.len(), 14);
    assert_eq!(device.offers, before);
    // Each profile was turned off and on again, or on and off.
    assert_eq!(device.changes.len(), 10);
    let found = report.device.expect("a device");
    assert_eq!(found.function_block, Some(0));
}

#[test]
fn a_device_that_does_not_answer_fails_the_first_check_and_the_suite_stops() {
    struct Silent;
    impl Port for Silent {
        fn exchange(&mut self, _: u8, _: &[u8], _: &mut Vec<(u8, Vec<u8>)>) {}
    }
    let report = conformance::run(&mut Silent, 0, 1);
    assert_eq!(report.device, None);
    assert_eq!(report.checks.len(), 1);
    assert!(report.checks[0].outcome.is_failure());
    assert!(!report.passed());
}

#[test]
fn a_device_that_breaks_one_rule_fails_or_warns_on_that_rule_alone() {
    let cases: [(Fault, &[(&str, &str)]); 11] = [
        (
            Fault::OutputPath,
            &[("A Reply to Discovery repeats t", "failed")],
        ),
        (
            Fault::WrongGroup,
            &[("A device replies to a Discover", "failed")],
        ),
        (
            Fault::NoNaks,
            &[
                ("A message that the device does", "warned"),
                ("A message whose version sets a", "failed"),
                ("A malformed message gets NAK 0", "warned"),
                ("Set Profile On for a profile t", "warned"),
            ],
        ),
        (
            Fault::AnswersAnyone,
            &[("A device ignores a message for", "failed")],
        ),
        (
            Fault::KeepsMuid,
            &[("An Invalidate MUID for the dev", "failed")],
        ),
        (
            Fault::NoReports,
            &[("Set Profile On and Off each ge", "failed")],
        ),
        (
            Fault::BlockFirst,
            &[("A Profile Inquiry at the funct", "failed")],
        ),
        (
            Fault::GroupsFirst,
            &[("A Profile Inquiry at the funct", "failed")],
        ),
        (
            Fault::NoChannels,
            &[("A Profile Details Inquiry for ", "failed")],
        ),
        (
            Fault::AcksInvalidate,
            &[("An Invalidate MUID for the dev", "failed")],
        ),
        (
            Fault::ReportsToOne,
            &[("Every message that the device ", "failed")],
        ),
    ];
    for (fault, expected) in cases {
        let mut port = Faulty {
            rig: Rig::new(piano_device()),
            fault,
        };
        let report = conformance::run(&mut port, 0, 0xC0FFEE);
        let found = not_passed(&report);
        let expected: Vec<(String, &str)> = expected
            .iter()
            .map(|&(rule, kind)| (rule.to_string(), kind))
            .collect();
        assert_eq!(found, expected, "{fault:?}:\n{report}");
    }
}

#[test]
fn a_device_without_profile_configuration_skips_its_checks() {
    struct NoProfiles(Rig);
    impl Port for NoProfiles {
        fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
            for (group, bytes) in self.0.send_bytes(group, sysex) {
                let message = Message::read(group, &bytes).expect("a message");
                let Body::DiscoveryReply {
                    mut device,
                    function_block,
                } = message.body
                else {
                    replies.push((group, bytes));
                    continue;
                };
                device.categories = hapto_ci::Categories::NONE;
                let mut quiet = Vec::new();
                Message {
                    body: Body::DiscoveryReply {
                        device,
                        function_block,
                    },
                    ..message
                }
                .write(&mut quiet)
                .expect("a reply");
                replies.push((group, quiet));
            }
        }
    }
    let report = conformance::run(&mut NoProfiles(Rig::new(TestDevice::piano())), 0, 7);
    let skipped = not_passed(&report);
    assert_eq!(
        skipped,
        [
            ("A Profile Inquiry at the funct".to_string(), "skipped"),
            ("Set Profile On and Off each ge".to_string(), "skipped"),
        ]
    );
    assert!(report.passed());
}
