//! A conformance suite, which checks a MIDI-CI device against MIDI-CI's rules
//! from an initiator's side.
//!
//! [`run`] sends a device the messages that MIDI-CI's rules cover through a
//! [`Port`], and returns a [`Report`] with a [`Check`] for each rule. A rule
//! that MIDI-CI states with "shall" fails when the device breaks it, and one
//! that it states with "should" warns. The suite turns each profile that the
//! device offers off and on again, and leaves it as it was, then invalidates
//! the device's MUID last.
//!
//! [`Loopback`] runs it against a [`Responder`] and its [`Device`] in the same
//! process, so that a device's author can test it without a MIDI port.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::{
    Acknowledgement, Address, Body, Categories, Device, Discovered, Discovery, Identity, Message,
    Muid, ProfileId, Responder,
};

mod management;
mod profiles;

/// A connection to the device under test.
///
/// # Examples
///
/// A port that records what the suite sends and gets no replies, as a device
/// that is switched off would give:
///
/// ```
/// use hapto_ci::conformance::{self, Port};
///
/// struct Silent(Vec<Vec<u8>>);
///
/// impl Port for Silent {
///     fn exchange(&mut self, _: u8, sysex: &[u8], _: &mut Vec<(u8, Vec<u8>)>) {
///         self.0.push(sysex.to_vec());
///     }
/// }
///
/// let mut port = Silent(Vec::new());
/// let report = conformance::run(&mut port, 0, 1);
/// assert!(!report.passed());
/// assert_eq!(port.0.len(), 1);
/// ```
pub trait Port {
    /// Sends a SysEx on `group`, without its `F0` and `F7`, and adds each
    /// SysEx that the device sends before it has had time to answer to
    /// `replies`, with its group and without its `F0` and `F7`.
    ///
    /// A port to a device across MIDI waits for a time of its choosing, such
    /// as until nothing has arrived for 100 ms.
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>);
}

/// A [`Port`] to a [`Responder`] and its [`Device`], in the same process.
///
/// Each exchange passes the SysEx to [`Responder::receive`] and then calls
/// [`Responder::tick`], and keeps what both send.
///
/// # Examples
///
/// A device that offers no profile passes, and the checks that need a profile
/// are skipped:
///
/// ```
/// use hapto_ci::conformance::{self, Loopback, Outcome};
/// use hapto_ci::{Config, Device, Identity, Offer, ProfileChange, Responder};
///
/// struct Plain;
///
/// impl Device for Plain {
///     fn offers(&self, _: &mut Vec<Offer>) {}
///     fn set_profile(&mut self, _: &ProfileChange) {}
/// }
///
/// let mut responder = Responder::new(Config::new(Identity::default()), 1)?;
/// let report = conformance::run(&mut Loopback::new(&mut responder, &mut Plain), 0, 2);
/// assert!(report.passed(), "{report}");
/// let skipped = report.checks.iter().filter(|check| matches!(check.outcome, Outcome::Skipped(_)));
/// assert_eq!(skipped.count(), 2);
/// # Ok::<(), hapto_ci::RuleError>(())
/// ```
#[derive(Debug)]
pub struct Loopback<'a, D: ?Sized> {
    responder: &'a mut Responder,
    device: &'a mut D,
}

impl<'a, D: Device + ?Sized> Loopback<'a, D> {
    /// Returns a port to `responder`, which answers for `device`.
    pub const fn new(responder: &'a mut Responder, device: &'a mut D) -> Loopback<'a, D> {
        Loopback { responder, device }
    }
}

impl<D: Device + ?Sized> Port for Loopback<'_, D> {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let mut keep = |group: u8, bytes: &[u8]| replies.push((group, bytes.to_vec()));
        self.responder
            .receive(group, sysex, &mut *self.device, &mut keep);
        self.responder.tick(&*self.device, &mut keep);
    }
}

/// What a check found.
///
/// # Examples
///
/// ```
/// use hapto_ci::conformance::Outcome;
///
/// let outcome = Outcome::Warned("no NAK for a malformed message".into());
/// assert!(!outcome.is_failure());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The device follows the rule.
    Passed,
    /// The device breaks a rule that MIDI-CI states with "shall", for the
    /// reason given.
    Failed(String),
    /// The device breaks a rule that MIDI-CI states with "should", for the
    /// reason given.
    Warned(String),
    /// The check didn't run, for the reason given, such as a device that
    /// offers no profile.
    Skipped(String),
}

impl Outcome {
    /// Returns whether the device broke a rule that MIDI-CI states with
    /// "shall".
    #[must_use]
    pub const fn is_failure(&self) -> bool {
        matches!(self, Outcome::Failed(_))
    }
}

/// One rule that the suite checked, and what it found.
///
/// # Examples
///
/// ```
/// use hapto_ci::conformance::{Check, Outcome};
///
/// let check = Check { rule: "A device replies to a Discovery", source: "MIDI-CI section 5.6", outcome: Outcome::Passed };
/// assert_eq!(check.to_string(), "passed   A device replies to a Discovery (MIDI-CI section 5.6)");
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Check {
    /// The rule, as a sentence.
    pub rule: &'static str,
    /// Where the specifications state it.
    pub source: &'static str,
    /// What the suite found.
    pub outcome: Outcome,
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (word, reason) = match &self.outcome {
            Outcome::Passed => ("passed", None),
            Outcome::Failed(reason) => ("FAILED", Some(reason)),
            Outcome::Warned(reason) => ("warned", Some(reason)),
            Outcome::Skipped(reason) => ("skipped", Some(reason)),
        };
        write!(f, "{word:<8} {} ({})", self.rule, self.source)?;
        match reason {
            Some(reason) => write!(f, ": {reason}"),
            None => Ok(()),
        }
    }
}

/// What the suite found about a device.
///
/// # Examples
///
/// ```
/// use hapto_ci::conformance::{Check, Outcome, Report};
///
/// let report = Report {
///     device: None,
///     checks: vec![Check { rule: "A device replies to a Discovery", source: "MIDI-CI section 5.6", outcome: Outcome::Failed("no reply".into()) }],
/// };
/// assert!(!report.passed());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Report {
    /// The device that replied to the suite's first Discovery, or `None` if
    /// none did.
    pub device: Option<Discovered>,
    /// The checks, in the order that they ran.
    pub checks: Vec<Check>,
}

impl Report {
    /// Returns whether the device broke no rule that MIDI-CI states with
    /// "shall".
    #[must_use]
    pub fn passed(&self) -> bool {
        !self.checks.iter().any(|check| check.outcome.is_failure())
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for check in &self.checks {
            writeln!(f, "{check}")?;
        }
        Ok(())
    }
}

/// A SysEx that the device sent, with its group.
type Received = (u8, Vec<u8>);

/// The output path that the suite's Discovery names, which isn't 0 so that a
/// reply that repeats it shows.
const OUTPUT_PATH: u8 = 0x05;

/// A Sub-ID#2 that MIDI-CI v1.2 doesn't define.
const UNDEFINED: u8 = 0x50;

/// A profile that no device offers: one of the research ID's, which no
/// product may ship.
const NOBODY_S: ProfileId = ProfileId([0x7D, 0x7F, 0x7F, 0x7F, 0x7F]);

/// Checks the device behind `port` against MIDI-CI's rules, on `group`, with
/// a MUID made from `random`.
///
/// The checks run in this order, each with the rule that it reports:
///
/// 1. A Discovery, at versions 2 and 1, which finds the device. The rest is
///    skipped when none replies.
/// 2. An Inquiry: Endpoint Information, a message that MIDI-CI doesn't
///    define, a reserved version, a malformed message, and a message for
///    another device.
/// 3. Profile Configuration, when the device announces it: a Profile Inquiry
///    at the function block, the number of channels of each profile at a
///    channel, Set Profile On for a profile that no device offers, and each
///    profile turned off and on again, or on and off, so that it ends as it
///    was.
/// 4. An Invalidate MUID for the device's MUID, and a Discovery after it.
/// 5. Every message that the device sent, against [`Message::check_rules`].
///
/// # Examples
///
/// A piano's profile, checked in the same process:
///
/// ```
/// use hapto_ci::conformance::{self, Loopback};
/// use hapto_ci::{Config, Device, Identity, Offer, ProfileChange, ProfileId, Responder};
///
/// struct Piano {
///     on: bool,
/// }
///
/// impl Device for Piano {
///     fn offers(&self, offers: &mut Vec<Offer>) {
///         offers.push(Offer::channel(ProfileId::standard(0x20, 0x00, 0x01, 0x01), 0, 0, self.on));
///     }
///     fn set_profile(&mut self, change: &ProfileChange) {
///         self.on = change.on;
///     }
/// }
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0] };
/// let mut responder = Responder::new(Config::new(identity), 0x5EED)?;
/// let mut piano = Piano { on: true };
/// let report = conformance::run(&mut Loopback::new(&mut responder, &mut piano), 0, 0xC0FFEE);
/// assert!(report.passed(), "{report}");
/// assert!(piano.on);
/// # Ok::<(), hapto_ci::RuleError>(())
/// ```
pub fn run<P: Port + ?Sized>(port: &mut P, group: u8, random: u32) -> Report {
    let mut suite = Suite {
        port,
        group,
        me: Muid::from_random(random),
        them: Muid::BROADCAST,
        seen: Vec::new(),
        report: Report::default(),
    };
    let Some(found) = suite.discovery() else {
        return suite.report;
    };
    suite.report.device = Some(found);
    suite.discovery_of_version_1();
    suite.endpoint();
    suite.undefined_message();
    suite.reserved_version();
    suite.malformed();
    suite.another_device_s();
    suite.profiles(found.device.categories.contains(Categories::PROFILES));
    suite.invalidate();
    suite.rules();
    suite.report
}

/// The suite's state while it runs.
struct Suite<'p, P: ?Sized> {
    port: &'p mut P,
    group: u8,
    me: Muid,
    /// The device's MUID.
    them: Muid,
    /// Every SysEx that the device sent, for the last check.
    seen: Vec<Received>,
    report: Report,
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Sends a message from the suite to the device and returns what came
    /// back.
    fn exchange(&mut self, address: Address, to: Muid, body: Body<'_>) -> Vec<Received> {
        self.exchange_message(Message::new(self.group, address, self.me, to, body))
    }

    /// Sends `message` and returns what came back.
    fn exchange_message(&mut self, message: Message<'_>) -> Vec<Received> {
        let mut bytes = Vec::new();
        // The suite's messages fit the wire, so this writes them all.
        let _ = message.write(&mut bytes);
        self.exchange_bytes(&bytes)
    }

    /// Sends `bytes` and returns what came back.
    fn exchange_bytes(&mut self, bytes: &[u8]) -> Vec<Received> {
        let mut replies = Vec::new();
        self.port.exchange(self.group, bytes, &mut replies);
        self.seen.extend(replies.iter().cloned());
        replies
    }

    /// Records a check.
    fn record(&mut self, rule: &'static str, source: &'static str, outcome: Outcome) {
        self.report.checks.push(Check {
            rule,
            source,
            outcome,
        });
    }

    /// Returns what the suite announces.
    const fn discovery_body(&self) -> Discovery {
        Discovery {
            identity: Identity {
                manufacturer: [0x7D, 0, 0],
                family: 0x7F,
                model: 0x7F,
                revision: [0, 1, 0, 0],
            },
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: OUTPUT_PATH,
        }
    }

    /// Sends a message to the device at `address` on `group`.
    fn exchange_at(&mut self, group: u8, address: Address, body: Body<'_>) -> Vec<Received> {
        self.exchange_message(Message::new(group, address, self.me, self.them, body))
    }

    /// Returns the source of the first reply to the suite whose body `wanted`
    /// accepts.
    fn reply(&self, replies: &[Received], wanted: impl Fn(&Body<'_>) -> bool) -> Option<Muid> {
        replies
            .iter()
            .filter_map(read)
            .find(|message| message.destination == self.me && wanted(&message.body))
            .map(|message| message.source)
    }

    /// Returns whether `replies` hold a NAK for `original` with `status`. A
    /// NAK of MIDI-CI version 1 has no fields, so any NAK passes from a
    /// device of that version. A missing NAK fails if `shall` is set and warns
    /// otherwise.
    fn expect_nak(&self, replies: &[Received], original: u8, status: u8, shall: bool) -> Outcome {
        let naks = replies
            .iter()
            .filter_map(read)
            .filter_map(|message| match message.body {
                Body::Nak(refusal) if message.destination == self.me => {
                    Some((message.version, refusal))
                }
                _ => None,
            });
        let mut other = None;
        for (version, refusal) in naks {
            let Acknowledgement {
                original: theirs,
                status: code,
                ..
            } = refusal;
            if version < 2 || (theirs == original && code == status) {
                return Outcome::Passed;
            }
            other = Some(code);
        }
        let reason = match other {
            Some(code) => format!("a NAK with status {code:#04X} instead"),
            None => "no NAK came back".into(),
        };
        if shall {
            Outcome::Failed(reason)
        } else {
            Outcome::Warned(reason)
        }
    }
}

/// Reads a SysEx that the device sent, or returns `None` if it isn't a
/// MIDI-CI message that can be read.
fn read(received: &Received) -> Option<Message<'_>> {
    Message::read(received.0, &received.1).ok()
}
