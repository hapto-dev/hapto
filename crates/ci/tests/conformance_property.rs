//! Tests of the conformance suite's checks of Property Exchange:
//! - The responder passes each of them, and its profiles end as they were.
//! - A device that breaks one rule fails or warns on the check for that rule,
//!   for the reason that it broke it: a missing reply to the capabilities
//!   inquiry, a `ResourceList` that lists itself or no `ChannelList`,
//!   `DeviceInfo` without a model or with another family, a `ChannelList` entry
//!   at channel 0, replies too large for 512 bytes, a found resource that no
//!   device serves or another error status for it, a Set of `DeviceInfo` that
//!   succeeds or gets no reply, a subscription id too long, headers with
//!   spaces, the status last or a status that isn't defined, another request
//!   id, and a header in a later chunk.
//! - A device that doesn't announce Property Exchange gets none of the
//!   checks.

#![cfg(feature = "pe")]

mod common;

use common::pe::{pe_config, pe_rig};
use common::rig::{Rig, TestDevice};
use hapto_ci::conformance::{self, Loopback, Outcome, Port, Results};
use hapto_ci::property::{Chunks, Header};
use hapto_ci::{Body, Message, PropertyChunk};
use serde_json::{Value, json};

/// A rule that a [`Faulty`] port breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// None, so the port's joining and cutting again is checked alone.
    Nothing,
    NoCapabilities,
    ListsItself,
    NoChannelList,
    NoModel,
    OtherFamily,
    ChannelZero,
    IgnoresSmallSysEx,
    FindsAnything,
    NotFoundAs400,
    NotFoundAs418,
    SetsDeviceInfo,
    NoSetReply,
    LongSubscribeId,
    Spaces,
    StatusLast,
    OtherRequestId,
    HeaderTwice,
    ExtraProperty,
    OtherAtSmall,
}

/// A port to a responder that breaks one rule of Property Exchange.
struct Faulty {
    rig: Rig,
    fault: Fault,
    /// The largest SysEx that the suite last announced.
    max_sysex: u32,
    /// The suite's request under way, as its first chunk named it.
    asked: Asked,
}

/// The suite's request that a reply answers.
#[derive(Debug, Default)]
struct Asked {
    resource: String,
    set: bool,
}

impl Faulty {
    fn new(fault: Fault) -> Faulty {
        // A long model name makes `DeviceInfo` longer than 512 bytes, so the
        // check at 512 bytes reads it in chunks.
        let mut config = pe_config();
        if let Some(pe) = &mut config.property_exchange {
            pe.model = "Upright ".repeat(60);
        }
        Faulty {
            rig: Rig::with(config, TestDevice::piano()),
            fault,
            max_sysex: 4096,
            asked: Asked::default(),
        }
    }

    /// Changes a reply's header and data as a responder that breaks the
    /// fault's rule would send them.
    fn rewrite(&self, asked: &Asked, header: &mut Header, data: &mut Value) {
        match (self.fault, asked.resource.as_str()) {
            (Fault::ListsItself, "ResourceList") => {
                data.as_array_mut()
                    .expect("a list")
                    .push(json!({"resource": "ResourceList"}));
            }
            (Fault::NoChannelList, "ResourceList") => {
                data.as_array_mut()
                    .expect("a list")
                    .retain(|entry| entry["resource"] != "ChannelList");
            }
            (Fault::NoModel, "DeviceInfo") if !asked.set => {
                data.as_object_mut().expect("an object").remove("model");
            }
            (Fault::OtherFamily, "DeviceInfo") if !asked.set => data["familyId"] = json!([2, 0]),
            (Fault::ChannelZero, "ChannelList") if data.is_array() => data[0]["channel"] = json!(0),
            (Fault::FindsAnything, "X-NoSuchResource") => {
                *header = Header::reply(200);
                *data = json!({});
            }
            (Fault::NotFoundAs400, "X-NoSuchResource") => header.status = Some(400),
            (Fault::NotFoundAs418, "X-NoSuchResource") => header.status = Some(418),
            (Fault::SetsDeviceInfo, "DeviceInfo") if asked.set => *header = Header::reply(200),
            (Fault::ExtraProperty, "DeviceInfo") if !asked.set => data["colour"] = json!(1),
            (Fault::OtherAtSmall, "DeviceInfo") if !asked.set && self.max_sysex == 512 => {
                data["model"] = json!("Another");
            }
            (Fault::LongSubscribeId, _) if header.subscribe_id.is_some() => {
                header.subscribe_id = Some("subscription1".into());
            }
            _ => {}
        }
    }
}

/// Returns the bytes of `message`, with its group.
fn written(message: &Message<'_>) -> (u8, Vec<u8>) {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    (message.group, bytes)
}

/// Returns a header line with a space after each colon.
fn spaced(line: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(line)
        .replace("\":", "\": ")
        .into_bytes()
}

impl Faulty {
    /// Returns the header line and the data of a reply, broken as the
    /// fault says.
    fn break_reply(&self, asked: &Asked, header: &[u8], data: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut header = Header::read(header).expect("the responder's header");
        let mut json: Value = if data.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(data).expect("JSON")
        };
        self.rewrite(asked, &mut header, &mut json);
        let data = if json.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(&json).expect("JSON")
        };
        let mut line = Vec::new();
        header.write(&mut line);
        let line = match self.fault {
            Fault::Spaces => spaced(&line),
            Fault::StatusLast => {
                let mut fields: Vec<String> = String::from_utf8_lossy(&line)
                    .trim_matches(|c| c == '{' || c == '}')
                    .split(',')
                    .map(String::from)
                    .collect();
                fields.rotate_left(1);
                format!("{{{}}}", fields.join(",")).into_bytes()
            }
            _ => line,
        };
        (line, data)
    }

    /// Sends a reply to `replies` in chunks again, broken as the fault says.
    fn send_again(
        &self,
        reply: &Joined<'_>,
        line: &[u8],
        data: &[u8],
        replies: &mut Vec<(u8, Vec<u8>)>,
    ) {
        let max_sysex = if self.fault == Fault::IgnoresSmallSysEx {
            4096
        } else {
            self.max_sysex
        };
        let request = if self.fault == Fault::OtherRequestId {
            reply.request + 1
        } else {
            reply.request
        };
        let chunks = Chunks::new(request, line, data, max_sysex).expect("a reply that fits");
        for chunk in chunks {
            let chunk = match (self.fault, chunk.chunk) {
                (Fault::HeaderTwice, 2) => PropertyChunk {
                    header: line,
                    ..chunk
                },
                _ => chunk,
            };
            let body = match reply.message.body {
                Body::PropertyGetReply(_) => Body::PropertyGetReply(chunk),
                Body::PropertySetReply(_) => Body::PropertySetReply(chunk),
                _ => Body::SubscriptionReply(chunk),
            };
            replies.push(written(&Message {
                body,
                ..reply.message
            }));
        }
    }
}

/// A reply of the responder's, its chunks joined.
struct Joined<'a> {
    /// Its first chunk's message.
    message: Message<'a>,
    request: u8,
    header: Vec<u8>,
    data: Vec<u8>,
}

/// Follows what the suite sent in `sysex`: notes the largest SysEx that a
/// Discovery announces, and keeps what a request's first chunk asks for in
/// `asked`.
fn follow(sysex: &[u8], group: u8, max_sysex: &mut u32, asked: &mut Asked) {
    // Some of the suite's messages break a rule on purpose, so they may not
    // read.
    match Message::read(group, sysex).map(|sent| sent.body) {
        Ok(Body::Discovery(discovery)) => *max_sysex = discovery.max_sysex,
        // A request's later chunks carry no header.
        Ok(
            body
            @ (Body::PropertyGet(chunk) | Body::PropertySet(chunk) | Body::Subscription(chunk)),
        ) if !chunk.header.is_empty() => {
            let header = Header::read(chunk.header).expect("the suite's header");
            asked.resource = header.resource.unwrap_or_default();
            asked.set = matches!(body, Body::PropertySet(_));
        }
        _ => {}
    }
}

impl Port for Faulty {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        follow(sysex, group, &mut self.max_sysex, &mut self.asked);
        let mut out = Vec::new();
        let mut keep = |group: u8, bytes: &[u8]| out.push((group, bytes.to_vec()));
        self.rig
            .responder
            .receive(group, sysex, &mut self.rig.device, &mut keep);
        self.rig.responder.tick(&self.rig.device, &mut keep);
        let mut reply: Option<Joined<'_>> = None;
        for (group, bytes) in &out {
            let message = Message::read(*group, bytes).expect("the responder's message");
            let chunk = match message.body {
                Body::PropertyCapabilitiesReply(_) if self.fault == Fault::NoCapabilities => {
                    continue;
                }
                Body::PropertySetReply(_) if self.fault == Fault::NoSetReply => continue,
                Body::PropertyGetReply(chunk)
                | Body::PropertySetReply(chunk)
                | Body::SubscriptionReply(chunk) => chunk,
                _ => {
                    replies.push((*group, bytes.clone()));
                    continue;
                }
            };
            match &mut reply {
                Some(joined) => joined.data.extend_from_slice(chunk.data),
                None => {
                    reply = Some(Joined {
                        message,
                        request: chunk.request,
                        header: chunk.header.to_vec(),
                        data: chunk.data.to_vec(),
                    });
                }
            }
        }
        if let Some(reply) = reply {
            let (line, data) = self.break_reply(&self.asked, &reply.header, &reply.data);
            self.send_again(&reply, &line, &data, replies);
        }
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

#[test]
fn the_responder_passes_every_check_of_property_exchange() {
    let mut rig = pe_rig(TestDevice::piano());
    let before = rig.device.offers.clone();
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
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
    // Fifteen checks of management and profiles, and ten of Property
    // Exchange.
    assert_eq!(results.checks.len(), 25, "{results}");
    assert!(
        results
            .checks
            .iter()
            .any(|check| check.rule.starts_with("The device serves ChannelList"))
    );
    assert_eq!(rig.device.offers, before);
}

#[test]
fn a_faulty_port_that_breaks_no_rule_passes() {
    // The port joins every reply and cuts it again, so it must not change
    // one that follows the rules.
    let results = conformance::run(&mut Faulty::new(Fault::Nothing), 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
}

/// Each fault, and the checks that it fails or warns on, by the start of
/// their rule, with a word of the reason.
/// The checks that a fault fails or warns on.
type Expected = &'static [(&'static str, &'static str, &'static str)];

const FAULTS: &[(Fault, Expected)] = &[
    (
        Fault::NoCapabilities,
        &[("A device replies to the Proper", "failed", "no reply")],
    ),
    (
        Fault::ListsItself,
        &[(
            "A Get of ResourceList gets sta",
            "failed",
            "lists ResourceList",
        )],
    ),
    (
        Fault::NoChannelList,
        &[
            (
                "The device serves ChannelList,",
                "warned",
                "doesn't list it",
            ),
            ("A subscription to a resource t", "skipped", "no resource"),
        ],
    ),
    (
        Fault::NoModel,
        &[(
            "The device serves DeviceInfo, ",
            "failed",
            "model is missing",
        )],
    ),
    (
        Fault::OtherFamily,
        &[("The device serves DeviceInfo, ", "failed", "familyId")],
    ),
    (
        Fault::ChannelZero,
        &[("The device serves ChannelList,", "failed", "channel")],
    ),
    (
        Fault::IgnoresSmallSysEx,
        &[
            ("A device cuts each reply to fi", "failed", "a chunk of"),
            (
                "Each reply carries its request",
                "failed",
                "an initiator that takes 512",
            ),
        ],
    ),
    (
        Fault::FindsAnything,
        &[("A Get of a resource that the d", "failed", "status 200")],
    ),
    (
        Fault::NotFoundAs400,
        &[("A Get of a resource that the d", "warned", "status 400")],
    ),
    (
        Fault::NotFoundAs418,
        &[
            ("A Get of a resource that the d", "warned", "status 418"),
            ("Each reply's header is one lin", "failed", "418"),
        ],
    ),
    (
        Fault::SetsDeviceInfo,
        &[("A Set of DeviceInfo, which can", "warned", "status 200")],
    ),
    (
        Fault::NoSetReply,
        &[("A Set of DeviceInfo, which can", "failed", "no reply")],
    ),
    (
        Fault::LongSubscribeId,
        &[("A subscription to a resource t", "failed", "up to 8")],
    ),
    (
        Fault::Spaces,
        &[("Each reply's header is one lin", "failed", "whitespace")],
    ),
    (
        Fault::StatusLast,
        &[("Each reply's header is one lin", "failed", "first property")],
    ),
    (
        Fault::OtherRequestId,
        &[("Each reply carries its request", "failed", "request id")],
    ),
    (
        Fault::ExtraProperty,
        &[(
            "The device serves DeviceInfo, ",
            "failed",
            "colour isn't a property",
        )],
    ),
    (
        Fault::OtherAtSmall,
        &[(
            "A device cuts each reply to fi",
            "failed",
            "differs at 512 bytes",
        )],
    ),
    (
        Fault::HeaderTwice,
        &[(
            "Each reply carries its request",
            "failed",
            "a header in chunk 2",
        )],
    ),
];

#[test]
fn a_device_that_breaks_one_rule_of_property_exchange_fails_or_warns_on_that_rule() {
    for (fault, expected) in FAULTS {
        let mut port = Faulty::new(*fault);
        let results = conformance::run(&mut port, 0, 0xC0FFEE);
        let found = not_passed(&results);
        assert_eq!(found.len(), expected.len(), "{fault:?}:\n{results}");
        for ((rule, kind, reason), (start, outcome, because)) in found.iter().zip(*expected) {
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
fn a_device_without_property_exchange_gets_none_of_its_checks() {
    let mut rig = Rig::new(TestDevice::piano());
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        7,
    );
    assert_eq!(results.checks.len(), 15, "{results}");
    assert!(results.passed());
}
