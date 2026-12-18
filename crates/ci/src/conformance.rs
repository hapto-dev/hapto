//! A conformance suite, which checks a MIDI-CI device's management, Profile
//! Configuration, Process Inquiry and, with the `pe` feature, Property
//! Exchange against MIDI-CI's rules, from an initiator's side.
//!
//! [`run`] sends a device the messages that MIDI-CI's rules cover through a
//! [`Port`], and returns [`Results`] with a [`Check`] for each rule. A rule
//! that MIDI-CI states with "shall" fails when the device breaks it, and one
//! that it states with "should" warns. The suite turns each profile that the
//! device offers off and on again, or on and off, so that it ends as it was,
//! and invalidates the device's MUID last.
//!
//! [`Loopback`] runs the suite against a [`Responder`] and its [`Device`] in
//! the same process, so that a device's author can test it without a MIDI
//! port.
//!
//! Open: the suite has run against this crate's responder and against JUCE
//! 8.0.12's `juce_midi_ci` in the same process, but not yet over a MIDI port.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::{
    Acknowledgement, Address, Body, Categories, Device, Discovered, Discovery, Identity, Message,
    Muid, Offer, ProfileChange, ProfileId, ReadError, ReportRequest, Responder,
};

mod management;
mod process;
mod profiles;
#[cfg(feature = "pe")]
mod property;

/// A connection to the device under test.
///
/// # Examples
///
/// A port to a device that is switched off, which sends nothing back:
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
/// let results = conformance::run(&mut port, 0, 1);
/// assert!(!results.passed());
/// assert_eq!(port.0.len(), 1);
/// ```
pub trait Port {
    /// Sends a SysEx on `group`, without its `F0` and `F7`, and adds to
    /// `replies` each SysEx that the device sends back within the time that
    /// the port allows, with its group and without its `F0` and `F7`.
    ///
    /// A port to a device across MIDI waits at least 3 seconds after a
    /// Discovery, whose Sub-ID#2 is the SysEx's fourth byte, `0x70`, because
    /// MIDI-CI section 5.5.5 asks an initiator to. After any other message it
    /// waits for a time of its choosing, such as until nothing has arrived
    /// for 100 ms.
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>);
}

/// A [`Port`] to a [`Responder`] and its [`Device`], in the same process.
///
/// Each exchange passes the SysEx to [`Responder::receive`] and then calls
/// [`Responder::tick`], and keeps what both send. A MIDI Message Report of no
/// data, which the responder passes to the device, gets its beginning and its
/// end from the port, because a port carries SysEx alone. A report of data
/// goes to the device's [`Device::report`].
///
/// # Examples
///
/// A device that offers no profile passes. The checks that need a profile
/// are skipped, and so are those of Process Inquiry, which it doesn't
/// announce:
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
/// let results = conformance::run(&mut Loopback::new(&mut responder, &mut Plain), 0, 2);
/// assert!(results.passed(), "{results}");
/// let skipped = results.checks.iter().filter(|check| matches!(check.outcome, Outcome::Skipped(_)));
/// assert_eq!(skipped.count(), 4);
/// # Ok::<(), hapto_ci::ConfigError>(())
/// ```
#[derive(Debug)]
pub struct Loopback<'a, D: ?Sized> {
    responder: &'a mut Responder,
    device: &'a mut D,
}

impl<'a, D: Device + ?Sized> Loopback<'a, D> {
    /// Returns a port to `responder`, which replies for `device`.
    pub const fn new(responder: &'a mut Responder, device: &'a mut D) -> Loopback<'a, D> {
        Loopback { responder, device }
    }
}

impl<D: Device + ?Sized> Port for Loopback<'_, D> {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let mut keep = |group: u8, bytes: &[u8]| replies.push((group, bytes.to_vec()));
        let mut framing = Framing {
            device: &mut *self.device,
            empty: Vec::new(),
        };
        self.responder
            .receive(group, sysex, &mut framing, &mut keep);
        for request in &framing.empty {
            for message in [request.begin(), request.end()] {
                let mut bytes = Vec::new();
                // A report's beginning and end fit the wire.
                if message.write(&mut bytes).is_ok() {
                    keep(message.group, &bytes);
                }
            }
        }
        self.responder.tick(&*self.device, &mut keep);
    }
}

/// A device as a [`Loopback`] passes it to its responder: it takes each
/// report of no data, whose beginning and end the port sends, and passes the
/// rest to the device.
struct Framing<'d, D: ?Sized> {
    device: &'d mut D,
    /// The reports of no data that the responder accepted.
    empty: Vec<ReportRequest>,
}

impl<D: Device + ?Sized> Device for Framing<'_, D> {
    fn offers(&self, offers: &mut Vec<Offer>) {
        self.device.offers(offers);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.device.set_profile(change);
    }

    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        self.device.details(offer, target, reply)
    }

    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        self.device.profile_data(offer, data, from, reply);
    }

    fn report(&mut self, request: &ReportRequest) -> bool {
        if request.is_empty() {
            self.empty.push(*request);
            true
        } else {
            self.device.report(request)
        }
    }

    #[cfg(feature = "pe")]
    fn programs(&self, programs: &mut crate::Programs) {
        self.device.programs(programs);
    }

    #[cfg(feature = "pe")]
    fn controllers(&self, controllers: &mut crate::Controllers) {
        self.device.controllers(controllers);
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

/// What the suite found about a device, which [`run`] returns.
///
/// # Examples
///
/// A device that sends nothing back fails the first check, and the suite
/// stops there:
///
/// ```
/// use hapto_ci::conformance::{self, Port};
///
/// struct Silent;
///
/// impl Port for Silent {
///     fn exchange(&mut self, _: u8, _: &[u8], _: &mut Vec<(u8, Vec<u8>)>) {}
/// }
///
/// let results = conformance::run(&mut Silent, 0, 1);
/// assert_eq!(results.device, None);
/// assert_eq!(results.checks.len(), 1);
/// assert!(!results.passed());
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Results {
    /// The device that replied to the suite's first Discovery, or `None` if
    /// none did.
    pub device: Option<Discovered>,
    /// The checks, in the order that they ran.
    pub checks: Vec<Check>,
}

impl Results {
    /// Returns whether the device broke no rule that MIDI-CI states with
    /// "shall".
    #[must_use]
    pub fn passed(&self) -> bool {
        !self.checks.iter().any(|check| check.outcome.is_failure())
    }
}

impl fmt::Display for Results {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for check in &self.checks {
            writeln!(f, "{check}")?;
        }
        Ok(())
    }
}

/// A SysEx that the device sent, with its group.
type Received = (u8, Vec<u8>);

/// The output path that the suite's Discovery names. It isn't 0, so a reply
/// that repeats it differs from one that doesn't.
const OUTPUT_PATH: u8 = 0x05;

/// A Sub-ID#2 that MIDI-CI v1.2 doesn't define.
const UNDEFINED: u8 = 0x50;

/// A profile that no device offers, under the research and development ID,
/// which no product may ship.
const NOBODY_S: ProfileId = ProfileId([0x7D, 0x00, 0x00, 0x7F, 0x7F]);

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
///    at the function block and the lists in its replies, the number of
///    channels of each profile at a channel, Set Profile On for a profile that
///    no device offers, and each profile turned off and on again, or on and
///    off. Afterwards the suite restores any profile that the device changed
///    on its own.
/// 4. Property Exchange, with the `pe` feature, when the device announces
///    it: the capabilities inquiry, Gets of `ResourceList`, `DeviceInfo` and
///    `ChannelList` checked against their schemas, `ProgramList` got by
///    each link of `ChannelList` and checked against its schema, in pages
///    too, `ResourceList` and `DeviceInfo` again from another MUID that takes
///    512 bytes, a Get of a resource that no device serves, a Set of
///    `DeviceInfo`, a subscription started and ended, and the header and the
///    chunks of every reply.
/// 5. Process Inquiry, when the device announces it: the capabilities, and
///    the reply and the end of a MIDI Message Report that asks for no data.
/// 6. An Invalidate MUID for the device's MUID, a Discovery after it, and the
///    Discovery that the device should send from its new MUID.
/// 7. Every message that the device sent, against [`Message::check_rules`].
///
/// The suite ignores what it sent itself, which a port that echoes brings
/// back, and what other devices on the port send.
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
/// let results = conformance::run(&mut Loopback::new(&mut responder, &mut piano), 0, 0xC0FFEE);
/// assert!(results.passed(), "{results}");
/// assert!(piano.on);
/// # Ok::<(), hapto_ci::ConfigError>(())
/// ```
pub fn run<P: Port + ?Sized>(port: &mut P, group: u8, random: u32) -> Results {
    let mut suite = Suite {
        port,
        group,
        me: Muid::from_random(random),
        them: Muid::BROADCAST,
        theirs: Vec::new(),
        seen: Vec::new(),
        results: Results::default(),
    };
    let Some(found) = suite.discovery() else {
        return suite.results;
    };
    suite.results.device = Some(found);
    suite.discovery_of_version_1();
    suite.endpoint();
    suite.undefined_message();
    suite.reserved_version();
    suite.malformed();
    suite.another_device_s();
    suite.profiles(found.device.categories.contains(Categories::PROFILES));
    #[cfg(feature = "pe")]
    suite.properties(
        found
            .device
            .categories
            .contains(Categories::PROPERTY_EXCHANGE),
    );
    suite.process_inquiry(
        found
            .device
            .categories
            .contains(Categories::PROCESS_INQUIRY),
    );
    suite.invalidate();
    suite.rules();
    suite.results
}

/// The suite's state while it runs.
struct Suite<'p, P: ?Sized> {
    port: &'p mut P,
    group: u8,
    me: Muid,
    /// The device's MUID.
    them: Muid,
    /// Every MUID that the device has had, which an Invalidate MUID adds to.
    theirs: Vec<Muid>,
    /// Every SysEx that came back, for the last check.
    seen: Vec<Received>,
    results: Results,
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Sends a message from the suite on its group, and returns what came
    /// back.
    fn exchange(&mut self, address: Address, to: Muid, body: Body<'_>) -> Vec<Received> {
        self.exchange_message(Message::new(self.group, address, self.me, to, body))
    }

    /// Sends a message to the device at `address` on `group`, and returns
    /// what came back.
    fn exchange_at(&mut self, group: u8, address: Address, body: Body<'_>) -> Vec<Received> {
        self.exchange_message(Message::new(group, address, self.me, self.them, body))
    }

    /// Sends `message` on its group, and returns what came back.
    fn exchange_message(&mut self, message: Message<'_>) -> Vec<Received> {
        let mut bytes = Vec::new();
        // The suite's messages fit the wire, so this writes them all.
        let _ = message.write(&mut bytes);
        self.exchange_bytes(message.group, &bytes)
    }

    /// Sends `bytes` on `group`, and returns what came back. Each check reads
    /// only the device's messages, so the suite's own echo and other devices'
    /// messages change nothing.
    fn exchange_bytes(&mut self, group: u8, bytes: &[u8]) -> Vec<Received> {
        let mut replies = Vec::new();
        self.port.exchange(group, bytes, &mut replies);
        self.seen.extend(replies.iter().cloned());
        replies
    }

    /// Returns the messages in `replies` from the device to the suite.
    fn to_me<'r>(&self, replies: &'r [Received]) -> impl Iterator<Item = Message<'r>> {
        let (me, them) = (self.me, self.them);
        replies
            .iter()
            .filter_map(read)
            .filter(move |message| message.source == them && message.destination == me)
    }

    /// Returns the MIDI-CI version that the device sends.
    fn version(&self) -> u8 {
        self.results.device.map_or(0, |device| device.version)
    }

    /// Records a check.
    fn record(&mut self, rule: &'static str, source: &'static str, outcome: Outcome) {
        self.results.checks.push(Check {
            rule,
            source,
            outcome,
        });
    }

    /// Returns what the suite announces.
    fn discovery_body(&self) -> Discovery {
        Discovery {
            identity: Identity {
                manufacturer: [0x7D, 0, 0],
                family: 0x7F,
                model: 0x7F,
                revision: [0, 1, 0, 0],
            },
            categories: suite_categories(),
            max_sysex: 4096,
            output_path: OUTPUT_PATH,
        }
    }

    /// Returns whether `replies` hold a NAK from the device for `original`
    /// with `status`, as an outcome. A NAK of MIDI-CI version 1 has no fields,
    /// so any NAK passes from a device of that version, and so does any NAK
    /// if `status` is `None`. A missing NAK fails if `shall` is set and warns
    /// otherwise.
    fn expect_nak(
        &self,
        replies: &[Received],
        original: u8,
        status: Option<u8>,
        shall: bool,
    ) -> Outcome {
        let mut other = None;
        for message in self.to_me(replies) {
            let Body::Nak(Acknowledgement {
                original: theirs,
                status: code,
                ..
            }) = message.body
            else {
                continue;
            };
            let right = status.is_none_or(|status| theirs == original && code == status);
            if message.version < 2 || right {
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

/// Returns the categories that the suite announces: those whose checks it
/// has.
fn suite_categories() -> Categories {
    #[cfg(feature = "pe")]
    return Categories::PROFILES | Categories::PROPERTY_EXCHANGE;
    #[cfg(not(feature = "pe"))]
    return Categories::PROFILES;
}

/// Reads a SysEx that came back, or returns `None` if it isn't a MIDI-CI
/// message that can be read.
fn read(received: &Received) -> Option<Message<'_>> {
    Message::read(received.0, &received.1).ok()
}

/// Returns the source MUID of a SysEx that came back, if it has a MIDI-CI
/// header.
fn source_of(received: &Received) -> Option<Muid> {
    match Message::read(received.0, &received.1) {
        Ok(message) => Some(message.source),
        Err(ReadError::Version(header) | ReadError::Malformed(header)) => Some(header.source),
        Err(_) => None,
    }
}
