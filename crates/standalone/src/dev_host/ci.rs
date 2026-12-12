//! The settings window's MIDI-CI tab: an initiator, on `hapto-ci`, that
//! talks to the plugin that the dev host plays, as a device would.
//!
//! The tab sends each message through the [`Injection`] into the plugin's
//! next block, and reads the plugin's replies from the MIDI that its blocks
//! sent. One exchange runs at a time. It ends once a block has taken the
//! message, the plugin's tick has run after that block, and two more blocks
//! have played, so the replies are in the log. An exchange waits as long as
//! blocks take, because its message stays queued for the next block, and a
//! reply to it may still come. After about two seconds with no block, the
//! tab says so.
//!
//! The conformance suite runs on a thread of its own through the same
//! exchanges, because it waits for each reply, and the replies come from the
//! main thread's ticks. After the same wait it stops, because a plugin that
//! doesn't process can't pass it.
//!
//! Only the C interface replies in-band, so in VST3 the tab says why it
//! sends nothing, as it does for a plugin that names no identity or takes no
//! MIDI.

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::Duration;

use hapto_host::Plugin;
use hapto_host::ci::conformance::{self, Outcome, Port, Results};
use hapto_host::ci::{
    Address, Body, Categories, Discovered, Discovery, Identity, Initiator, Message, ProfileId,
};
use hapto_midi_devices::Direction;
use hapto_ump::{Event, SysEx7, SysExJoin};
use serde_json::{Value as Json, json};

use super::format::Format;
use super::midi::{Injection, Seen};

/// The ticks that an exchange waits for a block before the tab says that no
/// block plays and the suite stops, about two seconds.
const STALL_TICKS: u32 = 120;

/// How long the suite's thread waits for one exchange's replies, longer than
/// [`STALL_TICKS`], so the main thread answers or stops the suite first.
const SUITE_WAIT: Duration = Duration::from_secs(10);

/// The lines of the tab's log that the page shows.
const LOG_KEPT: usize = 200;

/// The largest SysEx that the tab announces in its Discovery.
const MAX_SYSEX: u32 = 4096;

/// What the page asks of the tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CiRequest {
    /// Find the plugin with a Discovery, then list its profiles.
    Discover,
    /// List the plugin's profiles at every address.
    Inquire,
    /// Turn the profile `profile` at `address` of `group` on or off.
    Profile {
        group: u8,
        address: Address,
        profile: ProfileId,
        on: bool,
    },
    /// Ask for the details of the profile `profile` at `address` of `group`
    /// for `target`.
    Details {
        group: u8,
        address: Address,
        profile: ProfileId,
        target: u8,
    },
    /// Run the conformance suite against the plugin.
    Suite,
}

/// A profile as the tab lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    group: u8,
    address: Address,
    profile: ProfileId,
    on: bool,
    /// The channels that it plays on, when a report or a details reply said.
    channels: Option<u16>,
}

impl Row {
    /// Returns whether the row is the profile `profile` at `address` of
    /// `group`. A function block has one place, whatever the group.
    fn is(&self, group: u8, address: Address, profile: ProfileId) -> bool {
        self.profile == profile
            && self.address == address
            && (address == Address::FunctionBlock || self.group == group)
    }
}

/// The last reply to a details inquiry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Details {
    group: u8,
    address: Address,
    profile: ProfileId,
    target: u8,
    data: Vec<u8>,
}

/// One line of the tab's log: a message that the tab sent or received, or
/// a note.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    number: u64,
    /// Whether the tab sent it, `None` for a note.
    sent: Option<bool>,
    text: String,
}

/// Who sent a message: the tab, or the suite on its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Tab,
    Suite,
}

/// A message that waits for its exchange.
#[derive(Clone, Debug)]
struct Request {
    origin: Origin,
    group: u8,
    bytes: Vec<u8>,
}

/// The exchange under way.
#[derive(Debug)]
struct Exchange {
    origin: Origin,
    /// The ticks since it was sent.
    ticks: u32,
    /// The blocks played when its message had left the queue, once it had.
    taken: Option<u64>,
    /// Whether the plugin's tick that runs next reads its message.
    ready: bool,
    /// The blocks played just after the plugin's tick that read it.
    ticked: Option<u64>,
    /// The MIDI-CI that the plugin sent meanwhile, each with its group.
    replies: Vec<(u8, Vec<u8>)>,
}

/// The suite's thread, as the main thread reaches it.
#[derive(Debug)]
struct Suite {
    requests: Receiver<(u8, Vec<u8>)>,
    replies: Sender<Vec<(u8, Vec<u8>)>>,
    done: Receiver<Results>,
    /// The exchanges that it has asked for.
    exchanges: usize,
}

/// The suite's side: each exchange goes to the main thread, which sends the
/// replies back once the exchange ends.
struct SuitePort {
    requests: Sender<(u8, Vec<u8>)>,
    replies: Receiver<Vec<(u8, Vec<u8>)>>,
}

impl Port for SuitePort {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        if self.requests.send((group, sysex.to_vec())).is_ok()
            && let Ok(back) = self.replies.recv_timeout(SUITE_WAIT)
        {
            replies.extend(back);
        }
    }
}

/// The MIDI-CI tab's state, on the main thread.
#[derive(Debug)]
pub(crate) struct MidiCi {
    /// Why the tab sends nothing, or `None` when it talks to the plugin.
    why: Option<&'static str>,
    /// The identity that the plugin names.
    identity: Option<Identity>,
    initiator: Initiator,
    join: SysExJoin,
    waiting: VecDeque<Request>,
    current: Option<Exchange>,
    /// Whether a Profile Inquiry follows the Discovery's reply.
    inquire_after: bool,
    profiles: Vec<Row>,
    details: Option<Details>,
    log: VecDeque<Line>,
    logged: u64,
    suite: Option<Suite>,
    results: Option<Results>,
    /// Changes whenever what the page shows does.
    version: u64,
}

/// Why the tab is idle for a plugin without an identity.
const NO_IDENTITY: &str = "The plugin names no MIDI-CI identity, so it takes no part in MIDI-CI. \
     A midi-ci key in its manifest's [package.metadata.hapto] table names one.";

/// Why the tab is idle for a plugin that takes no MIDI.
const NO_MIDI: &str = "The plugin takes no MIDI, so it takes no part in MIDI-CI.";

/// Why the tab is idle in VST3.
const VST3: &str = "In VST3 the host handles MIDI-CI for the plugin, from what the plugin \
     states through VST3's interfaces, which the dev host doesn't read yet. In the C interface \
     the plugin replies itself, and the tab talks to it.";

impl MidiCi {
    /// Returns the tab of plugin `P` in `format`.
    pub(crate) fn new<P: Plugin>(format: Format) -> MidiCi {
        let why = match (P::MIDI_CI, P::INFO.midi_input, format) {
            (None, _, _) => Some(NO_IDENTITY),
            (_, false, _) => Some(NO_MIDI),
            (_, _, Format::Vst3) => Some(VST3),
            _ => None,
        };
        let me = Discovery {
            identity: Identity::default(),
            categories: Categories::PROFILES,
            max_sysex: MAX_SYSEX,
            output_path: 0,
        };
        // The tab's own Discovery is one that MIDI-CI allows.
        let Ok(initiator) = Initiator::new(me, random()) else {
            unreachable!("an initiator that announces profiles and takes 4,096 bytes");
        };
        MidiCi {
            why,
            identity: P::MIDI_CI,
            initiator,
            join: SysExJoin::with_room(MAX_SYSEX as usize),
            waiting: VecDeque::new(),
            current: None,
            inquire_after: false,
            profiles: Vec::new(),
            details: None,
            log: VecDeque::new(),
            logged: 0,
            suite: None,
            results: None,
            version: 0,
        }
    }

    /// Returns a number that changes whenever what the page shows does.
    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    /// Takes a request from the page. The tab ignores one while it can't
    /// talk to the plugin or the suite runs.
    pub(crate) fn request(&mut self, request: CiRequest) {
        if self.why.is_some() || self.suite.is_some() {
            return;
        }
        let to = self.initiator.discovered().first().map(|found| found.muid);
        let mut sent = Vec::new();
        let mut out = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
        match (request, to) {
            (CiRequest::Discover, _) => {
                self.inquire_after = true;
                self.initiator.discovery(0, &mut out);
            }
            (CiRequest::Inquire, Some(to)) => {
                let body = Body::ProfileInquiry;
                let _ = self
                    .initiator
                    .send(0, Address::FunctionBlock, to, body, &mut out);
            }
            (
                CiRequest::Profile {
                    group,
                    address,
                    profile,
                    on,
                },
                Some(to),
            ) => {
                let body = if on {
                    Body::SetProfileOn {
                        profile,
                        channels: self.channels_to_ask(group, address, profile),
                    }
                } else {
                    Body::SetProfileOff { profile }
                };
                let _ = self.initiator.send(group, address, to, body, &mut out);
            }
            (
                CiRequest::Details {
                    group,
                    address,
                    profile,
                    target,
                },
                Some(to),
            ) => {
                let body = Body::DetailsInquiry { profile, target };
                let _ = self.initiator.send(group, address, to, body, &mut out);
            }
            (CiRequest::Suite, _) => return self.start_suite(),
            (_, None) => return self.note("Discover the plugin first."),
        }
        for (group, bytes) in sent {
            self.waiting.push_back(Request {
                origin: Origin::Tab,
                group,
                bytes,
            });
        }
        self.version += 1;
    }

    /// Returns the channels for a Set Profile On: as many as the profile
    /// plays on now, or 1 at a channel and 0 at a group or a function block,
    /// where MIDI-CI counts none.
    fn channels_to_ask(&self, group: u8, address: Address, profile: ProfileId) -> u16 {
        let known = self
            .profiles
            .iter()
            .find(|row| row.is(group, address, profile))
            .and_then(|row| row.channels)
            .filter(|&channels| channels > 0);
        match address {
            Address::Channel(_) => known.unwrap_or(1),
            Address::Group | Address::FunctionBlock => 0,
        }
    }

    /// Starts the conformance suite on a thread of its own.
    fn start_suite(&mut self) {
        let (requests, asked) = mpsc::channel();
        let (replies, back) = mpsc::channel();
        let (done, results) = mpsc::channel();
        let random = random();
        let spawned = std::thread::Builder::new()
            .name("MIDI-CI conformance".to_owned())
            .spawn(move || {
                let mut port = SuitePort {
                    requests,
                    replies: back,
                };
                let _ = done.send(conformance::run(&mut port, 0, random));
            });
        if let Err(error) = spawned {
            return self.note(&format!("The conformance suite didn't start: {error}."));
        }
        self.results = None;
        self.suite = Some(Suite {
            requests: asked,
            replies,
            done: results,
            exchanges: 0,
        });
        self.note("The conformance suite started.");
    }

    /// Takes the suite's requests and, once it ends, its results. Then sends
    /// the next message, and marks when the current one has left the queue
    /// and whether the plugin's tick about to run reads it.
    ///
    /// Thread: main, before the plugin's tick.
    pub(crate) fn before_tick(&mut self, injection: &Injection) {
        self.take_suite();
        if self.current.is_none() {
            self.start_next(injection);
        }
        let blocks = injection.blocks();
        if let Some(exchange) = &mut self.current {
            exchange.ticks = exchange.ticks.saturating_add(1);
            if exchange.taken.is_none() && !injection.waiting() {
                exchange.taken = Some(blocks);
            }
            // A block that ended after the queue was seen empty took the
            // message whole, so the inbox holds it for this tick.
            exchange.ready =
                exchange.ticked.is_none() && exchange.taken.is_some_and(|taken| blocks > taken);
        }
    }

    /// Marks the plugin's tick that read the current message.
    ///
    /// Thread: main, after the plugin's tick.
    pub(crate) fn after_tick(&mut self, injection: &Injection) {
        if let Some(exchange) = &mut self.current
            && exchange.ready
        {
            exchange.ticked = Some(injection.blocks());
            exchange.ready = false;
        }
    }

    /// Reads the MIDI-CI in `seen`, the MIDI logged since the last tick, and
    /// ends the current exchange once its replies are in. `blocks` is the
    /// count of blocks played, read before the log, so each block that it
    /// counts has logged what it sent.
    ///
    /// Thread: main.
    pub(crate) fn seen(&mut self, blocks: u64, seen: &[Seen]) {
        for packet in seen
            .iter()
            .filter(|packet| packet.direction == Direction::Output)
        {
            let joined = self.join.push(&Event::new(0, packet.words));
            if let Some(message) = joined.whole {
                let (group, data) = (message.group, message.data().to_vec());
                self.received(group, &data);
            }
        }
        let Some(exchange) = &self.current else {
            return;
        };
        // One block may have taken the replies' queue before the tick filled
        // it, and the next one sends them.
        let replied = exchange
            .ticked
            .is_some_and(|ticked| blocks >= ticked.saturating_add(2));
        if replied {
            self.finish();
        } else if exchange.ticks == STALL_TICKS {
            match exchange.origin {
                Origin::Tab => self.note(
                    "Waiting for a block. Blocks play only while the plugin processes, and the                      message goes in with the next one.",
                ),
                Origin::Suite => self.stop_suite(),
            }
        }
    }

    /// Stops the suite, whose thread then finds no one to exchange with and
    /// ends.
    fn stop_suite(&mut self) {
        self.suite = None;
        self.waiting.retain(|request| request.origin == Origin::Tab);
        self.note(
            "The conformance suite stopped, because no block played for two seconds. Blocks              play only while the plugin processes.",
        );
    }

    /// Sends the next message that waits, if the queue has room for it.
    fn start_next(&mut self, injection: &Injection) {
        let Some(request) = self.waiting.front() else {
            return;
        };
        let mut packets = Vec::new();
        SysEx7::packets(request.group, &request.bytes, |words| packets.push(words));
        if !injection.send(&packets) {
            return;
        }
        let Some(request) = self.waiting.pop_front() else {
            return;
        };
        if request.origin == Origin::Tab
            && let Ok(message) = Message::read(request.group, &request.bytes)
        {
            self.push_line(Some(true), describe(&message));
        }
        self.current = Some(Exchange {
            origin: request.origin,
            ticks: 0,
            taken: None,
            ready: false,
            ticked: None,
            replies: Vec::new(),
        });
    }

    /// Ends the current exchange, and hands the suite its replies.
    fn finish(&mut self) {
        let Some(exchange) = self.current.take() else {
            return;
        };
        match exchange.origin {
            Origin::Suite => {
                if let Some(suite) = &self.suite {
                    let _ = suite.replies.send(exchange.replies);
                }
            }
            Origin::Tab if exchange.replies.is_empty() => self.note("No reply."),
            Origin::Tab => {}
        }
        self.version += 1;
    }

    /// Takes a whole SysEx that the plugin sent on `group`.
    fn received(&mut self, group: u8, data: &[u8]) {
        if !matches!(data, [0x7E, _, 0x0D, ..]) {
            return;
        }
        if let Some(exchange) = &mut self.current {
            exchange.replies.push((group, data.to_vec()));
        }
        let mut sent = Vec::new();
        let message = self
            .initiator
            .receive(group, data, &mut |group, bytes: &[u8]| {
                sent.push((group, bytes.to_vec()));
            });
        // The tab reads what the plugin sent to it or to every device.
        let Some(message) = message else {
            return;
        };
        self.push_line(Some(false), describe(&message));
        self.apply(&message);
        for (group, bytes) in sent {
            self.waiting.push_back(Request {
                origin: Origin::Tab,
                group,
                bytes,
            });
        }
        self.version += 1;
    }

    /// Follows what `message` says of the plugin's profiles.
    fn apply(&mut self, message: &Message<'_>) {
        let (group, address) = (message.group, message.address);
        match message.body {
            Body::DiscoveryReply { .. } if self.inquire_after => {
                self.inquire_after = false;
                self.request(CiRequest::Inquire);
            }
            Body::ProfileReply { enabled, disabled } => {
                let place = |row: &Row| {
                    row.address == address
                        && (address == Address::FunctionBlock || row.group == group)
                };
                let before: Vec<Row> = self.profiles.iter().copied().filter(place).collect();
                self.profiles.retain(|row| !place(row));
                let listed = enabled
                    .iter()
                    .map(|profile| (profile, true))
                    .chain(disabled.iter().map(|profile| (profile, false)));
                for (profile, on) in listed {
                    let channels = before
                        .iter()
                        .find(|row| row.profile == profile)
                        .and_then(|row| row.channels);
                    self.profiles.push(Row {
                        group,
                        address,
                        profile,
                        on,
                        channels,
                    });
                }
                self.profiles
                    .sort_by_key(|row| (row.group, place_order(row.address), row.profile.0));
            }
            Body::ProfileEnabled { profile, channels } => {
                self.set_row(group, address, profile, true, Some(channels));
            }
            Body::ProfileDisabled { profile, .. } | Body::ProfileAdded { profile } => {
                self.set_row(group, address, profile, false, None);
            }
            Body::ProfileRemoved { profile } => {
                self.profiles.retain(|row| !row.is(group, address, profile));
            }
            Body::DetailsReply {
                profile,
                target,
                data,
            } => {
                if let (0x00, [in_use_low, in_use_high, ..]) = (target, data)
                    && let Some(row) = self
                        .profiles
                        .iter_mut()
                        .find(|row| row.is(group, address, profile))
                {
                    let in_use = u16::from(*in_use_low) | u16::from(*in_use_high) << 7;
                    row.channels = (in_use > 0).then_some(in_use).or(row.channels);
                }
                self.details = Some(Details {
                    group,
                    address,
                    profile,
                    target,
                    data: data.to_vec(),
                });
            }
            _ => {}
        }
    }

    /// Sets the row of `profile` at `address` of `group` on or off, and its
    /// channels where known, adding it if the tab hasn't listed it.
    fn set_row(
        &mut self,
        group: u8,
        address: Address,
        profile: ProfileId,
        on: bool,
        channels: Option<u16>,
    ) {
        match self
            .profiles
            .iter_mut()
            .find(|row| row.is(group, address, profile))
        {
            Some(row) => {
                row.on = on;
                row.channels = channels.or(row.channels);
            }
            None => self.profiles.push(Row {
                group,
                address,
                profile,
                on,
                channels,
            }),
        }
    }

    /// Takes the suite's requests and, once it has ended, its results.
    fn take_suite(&mut self) {
        let Some(suite) = &mut self.suite else {
            return;
        };
        let mut asked = Vec::new();
        while let Ok(request) = suite.requests.try_recv() {
            asked.push(request);
        }
        suite.exchanges = suite.exchanges.saturating_add(asked.len());
        let ended = match suite.done.try_recv() {
            Ok(results) => Some(Some(results)),
            Err(TryRecvError::Disconnected) => Some(None),
            Err(TryRecvError::Empty) => None,
        };
        for (group, bytes) in asked {
            self.waiting.push_back(Request {
                origin: Origin::Suite,
                group,
                bytes,
            });
        }
        if !self.waiting.is_empty() {
            self.version += 1;
        }
        if let Some(results) = ended {
            self.suite = None;
            let text = match &results {
                Some(results) if results.passed() => "The conformance suite passed the plugin.",
                Some(_) => "The conformance suite failed the plugin on a rule.",
                None => "The conformance suite stopped without results.",
            };
            self.results = results;
            self.note(text);
        }
    }

    /// Adds a note to the log.
    fn note(&mut self, text: &str) {
        self.push_line(None, text.to_owned());
        self.version += 1;
    }

    fn push_line(&mut self, sent: Option<bool>, text: String) {
        self.logged += 1;
        self.log.push_back(Line {
            number: self.logged,
            sent,
            text,
        });
        while self.log.len() > LOG_KEPT {
            self.log.pop_front();
        }
    }

    /// Returns what the page shows, as JSON.
    pub(crate) fn json(&self) -> Json {
        json!({
            "why": self.why,
            "identity": self.identity.as_ref().map(identity_json),
            "busy": self.current.is_some() || !self.waiting.is_empty(),
            "suite": self.suite.as_ref().map(|suite| suite.exchanges),
            "found": self.initiator.discovered().first().map(found_json),
            "profiles": self.profiles.iter().map(row_json).collect::<Vec<_>>(),
            "details": self.details.as_ref().map(details_json),
            "results": self.results.as_ref().map(results_json),
            "log": self.log.iter().map(|line| json!({
                "number": line.number,
                "sent": line.sent,
                "text": line.text,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Returns where an address sorts in the tab's list: channels, then the
/// group, then the function block.
fn place_order(address: Address) -> u8 {
    address.to_byte().unwrap_or(u8::MAX)
}

/// Returns `address` of `group` in words, such as "channel 1 of group 1".
fn place(group: u8, address: Address) -> String {
    let group = u16::from(group) + 1;
    match address {
        Address::Channel(channel) => format!("channel {} of group {group}", u16::from(channel) + 1),
        Address::Group => format!("group {group}"),
        Address::FunctionBlock => "the function block".to_owned(),
    }
}

/// Returns bytes as hex, spaced.
fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn identity_json(identity: &Identity) -> Json {
    json!({
        "manufacturer": hex(&identity.manufacturer),
        "family": identity.family,
        "model": identity.model,
        "revision": identity.revision.map(|part| part.to_string()).join("."),
    })
}

fn found_json(found: &Discovered) -> Json {
    json!({
        "muid": format!("{:07X}", found.muid.value()),
        "identity": identity_json(&found.device.identity),
        "maxSysex": found.device.max_sysex,
        "profiles": found.device.categories.bits() & Categories::PROFILES.bits() != 0,
    })
}

fn row_json(row: &Row) -> Json {
    json!({
        "group": row.group,
        "address": row.address.to_byte(),
        "where": place(row.group, row.address),
        "profile": hex(&row.profile.0),
        "id": row.profile.0,
        "on": row.on,
        "channels": row.channels,
    })
}

fn details_json(details: &Details) -> Json {
    let text = match (details.target, details.data.as_slice()) {
        (0x00, [a, b, c, d, ..]) => {
            let in_use = u16::from(*a) | u16::from(*b) << 7;
            let most = u16::from(*c) | u16::from(*d) << 7;
            format!("{in_use} channels in use, of {most} at most")
        }
        _ => format!("{} bytes", details.data.len()),
    };
    json!({
        "where": place(details.group, details.address),
        "profile": hex(&details.profile.0),
        "target": format!("{:02X}", details.target),
        "bytes": hex(&details.data),
        "text": text,
    })
}

fn results_json(results: &Results) -> Json {
    json!({
        "passed": results.passed(),
        "checks": results.checks.iter().map(|check| {
            let (outcome, reason) = match &check.outcome {
                Outcome::Passed => ("passed", None),
                Outcome::Failed(reason) => ("failed", Some(reason)),
                Outcome::Warned(reason) => ("warned", Some(reason)),
                Outcome::Skipped(reason) => ("skipped", Some(reason)),
            };
            json!({ "rule": check.rule, "source": check.source, "outcome": outcome, "reason": reason })
        }).collect::<Vec<_>>(),
    })
}

/// Returns `message` in words, with where it went.
fn describe(message: &Message<'_>) -> String {
    let what = match &message.body {
        Body::Discovery(_) => "Discovery".to_owned(),
        Body::DiscoveryReply { device, .. } => format!(
            "Reply to Discovery: manufacturer {}, family {}, model {}, largest SysEx {} bytes",
            hex(&device.identity.manufacturer),
            device.identity.family,
            device.identity.model,
            device.max_sysex
        ),
        Body::InvalidateMuid { target } => format!("Invalidate MUID {:07X}", target.value()),
        Body::Ack(ack) => format!("ACK of {:02X}", ack.original),
        Body::Nak(nak) => format!("NAK of {:02X}, status {:02X}", nak.original, nak.status),
        Body::ProfileInquiry => "Profile Inquiry".to_owned(),
        Body::ProfileReply { enabled, disabled } => {
            let list = |ids: &mut dyn Iterator<Item = ProfileId>| {
                let all: Vec<String> = ids.map(|id| hex(&id.0)).collect();
                if all.is_empty() {
                    "none".to_owned()
                } else {
                    all.join(", ")
                }
            };
            format!(
                "Reply to Profile Inquiry: on {}, off {}",
                list(&mut enabled.iter()),
                list(&mut disabled.iter())
            )
        }
        Body::SetProfileOn { profile, channels } => {
            format!("Set Profile On {} for {channels} channels", hex(&profile.0))
        }
        Body::SetProfileOff { profile } => format!("Set Profile Off {}", hex(&profile.0)),
        Body::ProfileEnabled { profile, channels } => format!(
            "Profile Enabled Report: {}, {channels} channels",
            hex(&profile.0)
        ),
        Body::ProfileDisabled { profile, channels } => format!(
            "Profile Disabled Report: {}, {channels} channels",
            hex(&profile.0)
        ),
        Body::ProfileAdded { profile } => format!("Profile Added Report: {}", hex(&profile.0)),
        Body::ProfileRemoved { profile } => {
            format!("Profile Removed Report: {}", hex(&profile.0))
        }
        Body::DetailsInquiry { profile, target } => format!(
            "Profile Details Inquiry: {}, target {target:02X}",
            hex(&profile.0)
        ),
        Body::DetailsReply {
            profile,
            target,
            data,
        } => format!(
            "Reply to Profile Details Inquiry: {}, target {target:02X}, {}",
            hex(&profile.0),
            hex(data)
        ),
        Body::ProfileData { profile, data } => {
            format!("Profile Specific Data: {}, {}", hex(&profile.0), hex(data))
        }
        other => format!("{other:?}"),
    };
    format!("{what}, at {}", place(message.group, message.address))
}

/// Returns 32 random bits for a MUID, hashed with the standard library's
/// hashing keys, which the system's randomness seeds once for each thread
/// and which change with each call.
fn random() -> u32 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(0x4D49_4449);
    let bits = hasher.finish();
    (bits ^ bits >> 32) as u32
}
