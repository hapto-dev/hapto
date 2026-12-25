//! The settings window's MIDI-CI tab: an initiator, built on `hapto-ci`,
//! that sends MIDI-CI to the plugin that the dev host plays, as a device
//! would, and reads the replies.
//!
//! Through the C interface the plugin replies itself. In VST3 the host
//! handles MIDI-CI for its plugins, so the dev host plays the DAW ([`daw`]).
//! It reads what the plugin lists through VST3's interfaces, shows it, and
//! replies to the tab from it, without a block. It reads the lists again when
//! the plugin restarts its component for them, and reports each profile that
//! they turned on or off. A switch lets the plugin reply itself in VST3 too,
//! for experiments, because no other VST3 host lets it. The switch is off in
//! each run until the author turns it on, and it starts the tab over, with
//! its log kept.
//!
//! Where the plugin replies itself, the tab sends each message through the
//! [`Injection`] into the plugin's next block, and reads the replies from the
//! SysEx that the plugin sent on its first group, which the blocks put in a
//! ring of the tab's own. One exchange runs at a time. It ends once a block
//! has taken the message, the plugin's tick has run after that block, and two
//! more blocks have played, so its end depends on blocks, not on a timeout.
//! An exchange waits as long as blocks take, because its message stays queued
//! for the next block. If no block plays for about two seconds, the tab notes
//! in its log that it waits for one.
//!
//! The tab also replies to the Discovery that the plugin sends when it starts
//! and after an Invalidate MUID. It doesn't list the plugin from that
//! Discovery, so it finds the plugin at the next Discover.
//!
//! The conformance suite runs on a thread of its own through the same
//! exchanges, because it waits for each reply, and the replies come from the
//! main thread's ticks. Each exchange carries a number, so a reply never
//! reaches the wrong one. The suite stops when no block plays for about two
//! seconds, because a plugin that doesn't process can't pass it.
//!
//! Report asks for a MIDI Message Report of everything, and the log shows
//! each message of the report between its beginning and its end, which
//! reach the tab through the same ring as the plugin's SysEx.
//!
//! The tab sends nothing to a plugin that takes no MIDI, or through the C
//! interface to one that names no identity, and shows why. In VST3 the DAW
//! replies for a plugin without an identity too, because it can read the
//! plugin's lists. The suite doesn't run while the DAW replies, because it
//! would check the dev host.
//!
//! The tab browses the plugin's Property Exchange resources
//! ([`property`]). An exchange whose reply comes in chunks lasts until its
//! last chunk has come. The plugin sends a chunk of 4,096 bytes at each of
//! its ticks, so the exchange waits for each next chunk for a few ticks in
//! which blocks played, however many blocks play between ticks.

mod daw;
mod property;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::VecDeque;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use daw::Daw;
pub(crate) use daw::Lists;
use property::Properties;

use hapto_host::Plugin;
use hapto_host::ci::conformance::{self, Outcome, Port, Results};
use hapto_host::ci::{
    Address, Body, Categories, Discovered, Discovery, Identity, Initiator, Message, Muid,
    ProfileId, ReportKinds, nak, report,
};
use hapto_host::midi::Decoder;
use hapto_ump::{ChannelMessage, Event, EventList, SysEx7, SysExJoin, Upgrade};
use serde_json::{Value as Json, json};

use super::format::Format;
use super::hosted::Hosted;
use super::midi::{INJECT_ROOM, Injection};

/// The ticks with no block after which the tab notes that it waits for one,
/// and the suite stops, about two seconds.
const STALL_TICKS: u32 = 120;

/// How long the suite's thread waits for one exchange's replies. It's longer
/// than the two seconds of [`STALL_TICKS`], so the main thread sends the
/// replies or stops the suite first.
const SUITE_WAIT: Duration = Duration::from_secs(10);

/// The ticks in which blocks played that an exchange waits for the next
/// chunk of a reply.
const CHUNK_TICKS: u32 = 4;

/// The lines of the tab's log that the page shows.
const LOG_KEPT: usize = 200;

/// The largest SysEx that the tab announces in its Discovery.
const MAX_SYSEX: u32 = 4096;

/// The tab's own identity in its Discovery: MIDI-CI's special ID `0x7C`,
/// which a product that earns nothing may use for Discovery and what it
/// enables.
const TAB_IDENTITY: Identity = Identity {
    manufacturer: [0x7C, 0, 0],
    family: 0,
    model: 0,
    revision: [0, 0, 0, 0],
};

/// A request that the page posts to the tab.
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
    /// Get the plugin's `ResourceList` again.
    Resources,
    /// Get the plugin's resource `resource`.
    Get { resource: String },
    /// Start a subscription to `resource`, or end the one under way.
    Subscribe { resource: String },
    /// Ask for a MIDI Message Report of everything that the plugin reports.
    Report,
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
    /// The most channels that it can play on, when a details reply said.
    most: Option<u16>,
}

impl Row {
    /// Returns whether the row is the profile `profile` at `address` of
    /// `group`. A function block has one place, whatever the group.
    fn is(&self, group: u8, address: Address, profile: ProfileId) -> bool {
        self.profile == profile && same_place((self.group, self.address), (group, address))
    }
}

/// Returns whether two addresses, each with its group, are one place. A
/// function block has one place, whatever the group.
fn same_place(a: (u8, Address), b: (u8, Address)) -> bool {
    a.1 == b.1 && (a.1 == Address::FunctionBlock || a.0 == b.0)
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

/// Who sent a message: the tab, or the suite on its thread, with the
/// number of the suite's exchange.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Tab,
    Suite(u64),
}

/// The whole SysEx messages that came back in an exchange, each with its
/// group.
type Replies = Vec<(u8, Vec<u8>)>;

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
    /// The MUID that sent it, whose replies are the exchange's, or `None`
    /// for a message too short to name one, whose exchange takes every
    /// reply.
    asker: Option<Muid>,
    /// The blocks played when its message had left the queue, once it had.
    taken: Option<u64>,
    /// Whether the plugin's tick that runs next reads its message.
    ready: bool,
    /// The blocks played just after the plugin's tick that read it.
    ticked: Option<u64>,
    /// The MIDI-CI that the plugin sent to the asker or to every device
    /// meanwhile.
    replies: Replies,
    /// Whether the last chunk of Property Exchange that came to the asker
    /// has more after it.
    chunks_follow: bool,
    /// The ticks in which blocks played since that chunk came.
    quiet_ticks: u32,
    /// The blocks played at the last read.
    read_blocks: u64,
    /// Whether its message asks for a reply, as [`asks`] says.
    asks: bool,
}

/// What the suite's thread sends the main thread.
#[derive(Debug)]
enum FromSuite {
    /// A message to exchange, with its number.
    Exchange { id: u64, group: u8, bytes: Vec<u8> },
    /// The suite's results, once it has run.
    Done(Results),
}

/// The suite's thread, as the main thread reaches it.
#[derive(Debug)]
struct Suite {
    from: Receiver<FromSuite>,
    replies: Sender<(u64, Replies)>,
    /// The exchanges that it has asked for.
    exchanges: usize,
}

/// The suite's side of the exchanges. It sends each message to the main
/// thread, which sends the replies back with the exchange's number once the
/// exchange ends.
struct SuitePort {
    to: Sender<FromSuite>,
    replies: Receiver<(u64, Replies)>,
    next: u64,
}

impl Port for SuitePort {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Replies) {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        let bytes = sysex.to_vec();
        if self
            .to
            .send(FromSuite::Exchange { id, group, bytes })
            .is_err()
        {
            return;
        }
        let until = Instant::now() + SUITE_WAIT;
        // Replies to an earlier exchange, which ran out of time here, are
        // dropped.
        while let Ok((number, back)) = self
            .replies
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            if number == id {
                replies.extend(back);
                return;
            }
        }
    }
}

/// The MIDI-CI tab's state, on the main thread.
#[derive(Debug)]
pub(crate) struct MidiCi {
    /// Why the tab sends nothing, or `None` when it can reach the plugin or
    /// the DAW.
    why: Option<&'static str>,
    /// The DAW that the dev host plays, in VST3 for a plugin that takes MIDI.
    /// It replies to the tab unless `in_band` is set.
    daw: Option<Daw>,
    /// Whether the switch has the plugin reply itself in VST3.
    in_band: bool,
    /// The identity that the plugin names.
    identity: Option<Identity>,
    initiator: Initiator,
    join: SysExJoin,
    waiting: VecDeque<Request>,
    current: Option<Exchange>,
    /// The places that replied to the Profile Inquiry under way, until the
    /// function block's reply, which comes last.
    listing: Option<Vec<(u8, Address)>>,
    profiles: Vec<Row>,
    details: Option<Details>,
    log: VecDeque<Line>,
    logged: u64,
    suite: Option<Suite>,
    results: Option<Results>,
    /// Whether a Discover follows the suite, which takes the plugin's MUID.
    rediscover: bool,
    /// The packets of the MIDI Message Report under way so far, from its
    /// beginning, or `None` while none is.
    reported: Option<Vec<Event>>,
    /// The blocks played at the last tick, and the ticks since that count
    /// last moved.
    blocks: u64,
    idle_ticks: u32,
    /// The reply packets that the ring had no room for, as last read.
    missed: u64,
    properties: Properties,
    /// When the tab started, which its initiator's timeouts count from.
    started: Instant,
    /// Changes whenever what the page shows does.
    version: u64,
}

/// Why the tab is idle for a plugin without an identity.
const NO_IDENTITY: &str = "The plugin names no MIDI-CI identity, so it takes no part in MIDI-CI. \
                           A midi-ci key in its manifest's [package.metadata.hapto] table names \
                           one.";

/// Why the tab is idle for a plugin that takes no MIDI.
const NO_MIDI: &str = "The plugin takes no MIDI, so it takes no part in MIDI-CI.";

/// What the log says after the DAW reported a profile that the tab asked it to
/// turn on or off.
const NO_CALL: &str = "VST3 gives a host no call that turns a plugin's profile on or off, so the \
                       plugin's lists stay as they were.";

/// Returns an initiator for the tab, under a new MUID.
fn initiator() -> Initiator {
    let me = Discovery {
        identity: TAB_IDENTITY,
        categories: Categories::PROFILES | Categories::PROPERTY_EXCHANGE,
        max_sysex: MAX_SYSEX,
        output_path: 0,
    };
    // The tab's own Discovery is one that MIDI-CI allows.
    let Ok(initiator) = Initiator::new(me, random()) else {
        unreachable!("an initiator that announces profiles and takes 4,096 bytes");
    };
    initiator
}

/// Returns whether a message, without its `F0`, asks for a reply. The tab's
/// Reply to Discovery, its reply to a device's Subscription message and its
/// NAK ask for none.
fn asks(bytes: &[u8]) -> bool {
    !matches!(bytes.get(3), Some(0x39 | 0x71 | 0x7D | 0x7F))
}

/// Returns whether an upgraded message of a report is MIDI 1.0's bank select,
/// which a report holds only ahead of its program change.
fn is_bank_of_a_program(event: &Event) -> bool {
    event.origin == hapto_ump::Origin::Midi1
        && matches!(
            event.channel_voice().map(|voice| voice.message),
            Some(ChannelMessage::ControlChange {
                controller: 0 | 32,
                ..
            })
        )
}

impl MidiCi {
    /// Returns the tab of `hosted`, which hosts plugin `P`, with the
    /// plugin's lists read in VST3.
    pub(crate) fn new<P: Plugin>(hosted: &dyn Hosted) -> MidiCi {
        let why = match hosted.format() {
            Format::Cabi if P::MIDI_CI.is_none() => Some(NO_IDENTITY),
            _ if !P::INFO.midi_input => Some(NO_MIDI),
            _ => None,
        };
        let lists = why.is_none().then(|| hosted.lists()).flatten();
        MidiCi {
            why,
            daw: lists.map(Daw::new),
            in_band: false,
            identity: P::MIDI_CI,
            initiator: initiator(),
            join: SysExJoin::with_room(MAX_SYSEX as usize),
            waiting: VecDeque::new(),
            current: None,
            listing: None,
            profiles: Vec::new(),
            details: None,
            log: VecDeque::new(),
            logged: 0,
            suite: None,
            results: None,
            rediscover: false,
            reported: None,
            blocks: 0,
            idle_ticks: 0,
            missed: 0,
            properties: Properties::default(),
            started: Instant::now(),
            version: 0,
        }
    }

    /// Returns a number that changes whenever what the page shows does.
    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    /// Returns whether the tab has an exchange under way or waiting.
    fn busy(&self) -> bool {
        self.current.is_some() || !self.waiting.is_empty()
    }

    /// Returns the plugin as the tab found it last.
    fn found(&self) -> Option<&Discovered> {
        self.initiator.discovered().last()
    }

    /// Returns whether the DAW replies to the tab, rather than the plugin.
    fn daw_replies(&self) -> bool {
        self.daw.is_some() && !self.in_band
    }

    /// Lets the plugin that `hosted` holds reply to MIDI-CI itself in VST3,
    /// or the DAW again, as the page's switch asks, and returns whether that
    /// changed anything. The plugin takes it at its next start, so the caller
    /// starts one that processes again.
    ///
    /// The tab starts over, because it now talks to another device, and keeps
    /// its log. It ignores the switch in the C interface, for a plugin that
    /// names no identity, and whenever it would ignore a request.
    pub(crate) fn reply_in_band(&mut self, on: bool, hosted: &dyn Hosted) -> bool {
        let can = self.daw.is_some() && self.identity.is_some();
        if !can || on == self.in_band || self.suite.is_some() || self.busy() {
            return false;
        }
        self.in_band = on;
        hosted.set_in_band(on);
        self.initiator = initiator();
        self.join = SysExJoin::with_room(MAX_SYSEX as usize);
        self.listing = None;
        self.profiles.clear();
        self.details = None;
        self.results = None;
        self.rediscover = false;
        self.reported = None;
        self.properties = Properties::default();
        self.note(if on {
            "The plugin replies to MIDI-CI itself now, which no other VST3 host lets it do."
        } else {
            "The dev host replies for the plugin again, from what the plugin lists."
        });
        true
    }

    /// Takes a request from the page. It ignores one while the tab can't
    /// reach the plugin, has an exchange under way or waiting, or runs the
    /// suite, so a second click before the page catches up does nothing. It
    /// ignores the suite while the DAW replies.
    pub(crate) fn request(&mut self, request: CiRequest) {
        if self.why.is_some() || self.suite.is_some() || self.busy() {
            return;
        }
        if self.daw_replies() && request == CiRequest::Suite {
            return;
        }
        // The stall is counted from the request, so one that comes after
        // the blocks stopped is still noted.
        self.idle_ticks = 0;
        self.ask(request);
    }

    /// Queues the messages of `request`, whatever is under way.
    fn ask(&mut self, request: CiRequest) {
        let to = self.found().map(|found| found.muid);
        let mut sent = Vec::new();
        let mut out = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
        match (request, to) {
            (CiRequest::Discover, _) => self.initiator.discovery(0, &mut out),
            (CiRequest::Inquire, Some(to)) => {
                self.listing = Some(Vec::new());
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
            (CiRequest::Report, Some(to)) => {
                let body = Body::ReportInquiry {
                    control: report::FULL,
                    kinds: ReportKinds::ALL,
                };
                let _ = self
                    .initiator
                    .send(0, Address::FunctionBlock, to, body, &mut out);
            }
            (CiRequest::Suite, _) => return self.start_suite(),
            (CiRequest::Resources, Some(to)) => {
                let initiator = &mut self.initiator;
                if let Some(text) = self.properties.get(initiator, to, "ResourceList", &mut out) {
                    return self.note(&text);
                }
            }
            (CiRequest::Get { resource }, Some(to)) => {
                let initiator = &mut self.initiator;
                if let Some(text) = self.properties.get(initiator, to, &resource, &mut out) {
                    return self.note(&text);
                }
            }
            (CiRequest::Subscribe { resource }, Some(to)) => {
                let initiator = &mut self.initiator;
                if let Some(text) = self
                    .properties
                    .subscribe(initiator, to, &resource, &mut out)
                {
                    return self.note(&text);
                }
            }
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

    /// Returns the channels to ask for in a Set Profile On. At a channel it's
    /// as many as the profile plays on now, else the most that a details
    /// reply gave, else 1, and never more than that most. At a group or a
    /// function block it's 0, because MIDI-CI counts the whole group or
    /// block there.
    fn channels_to_ask(&self, group: u8, address: Address, profile: ProfileId) -> u16 {
        let row = self
            .profiles
            .iter()
            .find(|row| row.is(group, address, profile));
        let most = row.and_then(|row| row.most).filter(|&most| most > 0);
        let now = row
            .and_then(|row| row.channels)
            .filter(|&channels| channels > 0);
        match address {
            Address::Channel(_) => now.or(most).unwrap_or(1).min(most.unwrap_or(u16::MAX)),
            Address::Group | Address::FunctionBlock => 0,
        }
    }

    /// Starts the conformance suite on a thread of its own.
    fn start_suite(&mut self) {
        let (to, from) = mpsc::channel();
        let (replies, back) = mpsc::channel();
        let random = random();
        let spawned = std::thread::Builder::new()
            .name("MIDI-CI conformance".to_owned())
            .spawn(move || {
                let mut port = SuitePort {
                    to: to.clone(),
                    replies: back,
                    next: 0,
                };
                let _ = to.send(FromSuite::Done(conformance::run(&mut port, 0, random)));
            });
        if let Err(error) = spawned {
            return self.note(&format!("The conformance suite didn't start: {error}."));
        }
        self.results = None;
        self.rediscover = self.found().is_some();
        self.suite = Some(Suite {
            from,
            replies,
            exchanges: 0,
        });
        self.note("The conformance suite started.");
    }

    /// Runs the plugin's tick between the tab's marks before and after it,
    /// then reads what the plugin sent, as the dev host's tick does. While
    /// the DAW replies, it hands the DAW the tab's messages instead.
    ///
    /// Thread: main.
    pub(crate) fn tick(&mut self, hosted: &dyn Hosted, injection: &Injection) {
        if self.daw_replies() {
            hosted.tick();
            // The plugin's own SysEx, which the DAW doesn't read.
            self.missed = injection.read(|_| {});
            self.follow_lists(hosted);
            self.ask_daw();
        } else {
            self.before_tick(injection);
            hosted.tick();
            self.after_tick(injection);
            self.read(injection);
            self.follow_lists(hosted);
        }
        self.time_out();
    }

    /// Hands the DAW the plugin's lists if the plugin asked for them to be
    /// read again and they changed. The tab gets the DAW's reports of the
    /// profiles that they turned on or off, unless the plugin replies itself.
    fn follow_lists(&mut self, hosted: &dyn Hosted) {
        let Some(daw) = &mut self.daw else {
            return;
        };
        let Some(lists) = hosted.lists().filter(|lists| lists != daw.lists()) else {
            return;
        };
        let mut reports = Vec::new();
        daw.read_again(lists, &mut |group, bytes| {
            reports.push((group, bytes.to_vec()));
        });
        self.version += 1;
        if self.in_band {
            return;
        }
        self.note("The plugin restarted its component, so the dev host read its lists again.");
        for (group, bytes) in reports {
            self.received(group, &bytes);
        }
    }

    /// Hands the DAW each message that waits, and takes its replies. The
    /// messages that the replies lead to wait for the next tick.
    fn ask_daw(&mut self) {
        for request in std::mem::take(&mut self.waiting) {
            let Some(daw) = &mut self.daw else {
                return;
            };
            let mut replies = Vec::new();
            daw.receive(request.group, &request.bytes, &mut |group, bytes| {
                replies.push((group, bytes.to_vec()));
            });
            let mut turned = false;
            if let Ok(message) = Message::read(request.group, &request.bytes) {
                self.push_line(Some(true), describe(&message));
                turned = matches!(
                    message.body,
                    Body::SetProfileOn { .. } | Body::SetProfileOff { .. }
                );
            }
            if replies.is_empty() && asks(&request.bytes) {
                self.note("No reply.");
            }
            for (group, bytes) in replies {
                let reply = Message::read(group, &bytes).map(|reply| reply.body);
                turned &= !matches!(reply, Ok(Body::Nak(_)));
                self.received(group, &bytes);
            }
            if turned {
                self.note(NO_CALL);
            }
            self.version += 1;
        }
    }

    /// Ends each request of Property Exchange whose reply hasn't come in
    /// time, and sends the NAK that says so.
    fn time_out(&mut self) {
        self.initiator.set_time(self.started.elapsed());
        let mut sent = Vec::new();
        self.initiator
            .tick(&mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
        for (group, bytes) in sent {
            self.waiting.push_back(Request {
                origin: Origin::Tab,
                group,
                bytes,
            });
        }
        self.follow_properties();
    }

    /// Takes what the suite's thread sent, then sends the next message, and
    /// marks when the current one has left the queue and whether the
    /// plugin's tick about to run reads it.
    fn before_tick(&mut self, injection: &Injection) {
        self.take_suite();
        if self.current.is_none() {
            self.start_next(injection);
        }
        // The queue after the send, and before the count: a block counted
        // after the queue was seen empty ended after the block that took the
        // message.
        let empty = !injection.waiting();
        let blocks = injection.blocks();
        self.idle_ticks = if blocks == self.blocks {
            self.idle_ticks.saturating_add(1)
        } else {
            0
        };
        self.blocks = blocks;
        if self.idle_ticks == STALL_TICKS {
            self.stalled();
        }
        if let Some(exchange) = &mut self.current {
            if exchange.taken.is_none() && empty {
                exchange.taken = Some(blocks);
            }
            exchange.ready =
                exchange.ticked.is_none() && exchange.taken.is_some_and(|taken| blocks > taken);
        }
    }

    /// Marks the plugin's tick that read the current message.
    fn after_tick(&mut self, injection: &Injection) {
        if let Some(exchange) = &mut self.current
            && exchange.ready
        {
            exchange.ticked = Some(injection.blocks());
            exchange.ready = false;
        }
    }

    /// Reads the SysEx that the plugin sent since the last tick, and ends
    /// the current exchange once its replies are in.
    fn read(&mut self, injection: &Injection) {
        // Before the ring, so each block that it counts has put its packets
        // there.
        let blocks = injection.blocks();
        let mut packets = Vec::new();
        let missed = injection.read(|words| packets.push(words));
        if missed > self.missed {
            self.missed = missed;
            self.note("The plugin sent more SysEx than the tab could read, and some was lost.");
        }
        for words in packets {
            let event = Event::new(0, words);
            if event.sysex7().is_none() {
                // The plugin sends no other packet to the tab.
                if let Some(reported) = &mut self.reported {
                    reported.push(event);
                }
                continue;
            }
            let joined = self.join.push(&event);
            if let Some(message) = joined.whole {
                let (group, data) = (message.group, message.data().to_vec());
                self.received(group, &data);
            }
        }
        if let Some(exchange) = &mut self.current {
            if exchange.chunks_follow && blocks > exchange.read_blocks {
                exchange.quiet_ticks = exchange.quiet_ticks.saturating_add(1);
            }
            exchange.read_blocks = blocks;
        }
        // A block that ran during the tick may have read the replies' queue
        // before the tick filled it, so the replies may go out only in the
        // block after it.
        let replied = self.current.as_ref().is_some_and(|exchange| {
            let read = exchange
                .ticked
                .is_some_and(|ticked| blocks >= ticked.saturating_add(2));
            read && (!exchange.chunks_follow || exchange.quiet_ticks > CHUNK_TICKS)
        });
        if replied {
            self.finish();
        }
    }

    /// Logs each message of the MIDI Message Report that just ended, and
    /// returns how many it held. The packets are the plugin's own, which are
    /// MIDI 1.0 for a controller in VST3, where a registered controller takes
    /// several. So they are upgraded together, as a receiver reads them.
    fn log_report(&mut self, packets: &[Event]) -> usize {
        // An upgrade makes at most one message of a packet.
        let mut messages = EventList::with_capacity(packets.len());
        Upgrade::new().block(packets, &mut messages);
        let mut decoder = Decoder::new();
        let mut count = 0;
        for event in messages.as_slice() {
            // The bank of the program change after it, which carries it here.
            if is_bank_of_a_program(event) {
                continue;
            }
            count += 1;
            let lines: Vec<String> = decoder
                .decode(event)
                .map(|message| message.to_string())
                .collect();
            let text = if lines.is_empty() {
                format!("packet {:08X}", event.words[0])
            } else {
                lines.join(", ")
            };
            self.push_line(Some(false), format!("In the report: {text}"));
        }
        count
    }

    /// Follows a stall of about two seconds with no block: the suite stops,
    /// and the tab notes that it waits.
    fn stalled(&mut self) {
        if self.suite.is_some() {
            self.end_suite(None);
            self.note(
                "The conformance suite stopped, because no block played for two seconds. Blocks \
                 play only while the plugin processes.",
            );
        } else if self.busy() {
            self.note(
                "Waiting for a block. Blocks play only while the plugin processes, and the \
                 message goes in with the next one.",
            );
        }
    }

    /// Sends the next message that waits, if the queue has room for it.
    fn start_next(&mut self, injection: &Injection) {
        let Some(request) = self.waiting.front() else {
            return;
        };
        let mut packets = Vec::new();
        SysEx7::packets(request.group, &request.bytes, |words| packets.push(words));
        if packets.len() > INJECT_ROOM {
            // Too long ever to fit, so it goes nowhere.
            if let Some(request) = self.waiting.pop_front() {
                self.give_back(request.origin, Vec::new());
            }
            return self.note("A message was too long for the tab's queue, and was dropped.");
        }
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
        // From the bytes, so a message that the suite breaks on purpose still
        // names the MUID that its replies go to.
        let asker = request
            .bytes
            .get(5..9)
            .and_then(|bytes| Muid::from_bytes(bytes.try_into().ok()?));
        self.current = Some(Exchange {
            origin: request.origin,
            asker,
            taken: None,
            ready: false,
            ticked: None,
            replies: Vec::new(),
            chunks_follow: false,
            quiet_ticks: 0,
            read_blocks: injection.blocks(),
            asks: asks(&request.bytes),
        });
        self.version += 1;
    }

    /// Ends the current exchange, and hands the suite its replies. A suite
    /// that has stopped gets none, and no new suite starts while its
    /// exchange is under way.
    fn finish(&mut self) {
        let Some(exchange) = self.current.take() else {
            return;
        };
        match exchange.origin {
            Origin::Tab if exchange.replies.is_empty() && exchange.asks => self.note("No reply."),
            origin => self.give_back(origin, exchange.replies),
        }
        self.version += 1;
    }

    /// Sends the suite the replies to its exchange of `origin`.
    fn give_back(&self, origin: Origin, replies: Replies) {
        if let (Origin::Suite(id), Some(suite)) = (origin, &self.suite) {
            let _ = suite.replies.send((id, replies));
        }
    }

    /// Takes a whole SysEx that the plugin sent on `group`.
    fn received(&mut self, group: u8, data: &[u8]) {
        let Ok(message) = Message::read(group, data) else {
            return;
        };
        if let Some(exchange) = &mut self.current
            && exchange.asker.is_none_or(|asker| {
                message.destination == asker || message.destination.is_broadcast()
            })
        {
            exchange.replies.push((group, data.to_vec()));
            if let Some(more) = property::more_follow(&message.body) {
                exchange.chunks_follow = more;
                exchange.quiet_ticks = 0;
            }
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
        let ends = matches!(message.body, Body::ReportEnd | Body::Nak(_));
        let reported = if ends { self.reported.take() } else { None };
        let count = reported.map(|packets| self.log_report(&packets));
        self.push_line(Some(false), describe(&message));
        if let Some(count) = count {
            let s = if count == 1 { "" } else { "s" };
            self.note(&format!("The report held {count} message{s}."));
        }
        self.apply(&message);
        for (group, bytes) in sent {
            self.waiting.push_back(Request {
                origin: Origin::Tab,
                group,
                bytes,
            });
        }
        // After the initiator's own replies, so a reply to a notify goes out
        // before the Get that the notify asks for.
        self.follow_properties();
        self.version += 1;
    }

    /// Follows what the initiator's Property Exchange handed out: notes for
    /// the log, and a Get of each resource that a notify names.
    fn follow_properties(&mut self) {
        let events: Vec<_> = self.initiator.property_events().collect();
        for event in events {
            let (text, again) = self.properties.follow(event);
            if let Some(text) = text {
                self.note(&text);
            }
            if let Some(resource) = again {
                self.ask(CiRequest::Get { resource });
            }
            self.version += 1;
        }
    }

    /// Follows what `message` says of the plugin's profiles.
    fn apply(&mut self, message: &Message<'_>) {
        let (group, address) = (message.group, message.address);
        match message.body {
            // The tab discovers only to list the profiles and the resources
            // next.
            Body::DiscoveryReply { device, .. } => {
                self.ask(CiRequest::Inquire);
                if device.categories.contains(Categories::PROPERTY_EXCHANGE) {
                    let mut sent = Vec::new();
                    let mut out = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
                    self.properties
                        .found(&mut self.initiator, message.source, &mut out);
                    for (group, bytes) in sent {
                        self.waiting.push_back(Request {
                            origin: Origin::Tab,
                            group,
                            bytes,
                        });
                    }
                }
            }
            Body::ProfileReply { enabled, disabled } => {
                let place = (group, address);
                let before: Vec<Row> = self
                    .profiles
                    .iter()
                    .copied()
                    .filter(|row| same_place((row.group, row.address), place))
                    .collect();
                self.profiles
                    .retain(|row| !same_place((row.group, row.address), place));
                let listed = enabled
                    .iter()
                    .map(|profile| (profile, true))
                    .chain(disabled.iter().map(|profile| (profile, false)));
                for (profile, on) in listed {
                    let known = before.iter().find(|row| row.profile == profile);
                    self.profiles.push(Row {
                        group,
                        address,
                        profile,
                        on,
                        channels: known.and_then(|row| row.channels),
                        most: known.and_then(|row| row.most),
                    });
                }
                if let Some(listing) = &mut self.listing {
                    listing.push(place);
                }
                // The function block's reply comes last, so a place that
                // didn't reply lists no profile now.
                if address == Address::FunctionBlock
                    && let Some(listing) = self.listing.take()
                {
                    self.profiles.retain(|row| {
                        listing
                            .iter()
                            .any(|&place| same_place((row.group, row.address), place))
                    });
                    self.ask_counts();
                }
                self.sort();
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
            Body::ReportReply(_) => self.reported = Some(Vec::new()),
            Body::DetailsReply {
                profile,
                target,
                data,
            } => {
                if let (0x00, &[a, b, c, d]) = (target, data)
                    && let Some(row) = self
                        .profiles
                        .iter_mut()
                        .find(|row| row.is(group, address, profile))
                {
                    let (in_use, most) = (seven_bits(a, b), seven_bits(c, d));
                    row.channels = (in_use > 0).then_some(in_use).or(row.channels);
                    row.most = Some(most);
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

    /// Asks for the details at target 0x00 of each profile at a channel
    /// whose most channels the tab doesn't know yet, so Turn on can ask for
    /// as many as a multi-channel profile plays on.
    ///
    /// The DAW gets no such inquiry, because it lists each profile at each of
    /// its channels by itself, up to 256 of them for each profile.
    fn ask_counts(&mut self) {
        if self.daw_replies() {
            for row in &mut self.profiles {
                (row.channels, row.most) = (Some(1), Some(1));
            }
            return;
        }
        let unknown: Vec<Row> = self
            .profiles
            .iter()
            .copied()
            .filter(|row| matches!(row.address, Address::Channel(_)) && row.most.is_none())
            .collect();
        for row in unknown {
            self.ask(CiRequest::Details {
                group: row.group,
                address: row.address,
                profile: row.profile,
                target: 0x00,
            });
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
            None => {
                self.profiles.push(Row {
                    group,
                    address,
                    profile,
                    on,
                    channels,
                    most: None,
                });
                self.sort();
            }
        }
    }

    /// Sorts the rows: by group, then channels, the group and the function
    /// block, then profile.
    fn sort(&mut self) {
        self.profiles.sort_by_key(|row| {
            let place = row.address.to_byte().unwrap_or(u8::MAX);
            (row.group, place, row.profile.0)
        });
    }

    /// Takes what the suite's thread sent: its messages to exchange and,
    /// once it has run, its results.
    fn take_suite(&mut self) {
        loop {
            let Some(suite) = &self.suite else {
                return;
            };
            match suite.from.try_recv() {
                Ok(message) => self.take_suite_message(message),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.end_suite(None);
                    return self.note("The conformance suite stopped without results.");
                }
            }
        }
    }

    /// Takes one thing that the suite's thread sent.
    fn take_suite_message(&mut self, message: FromSuite) {
        match message {
            FromSuite::Exchange { id, group, bytes } => {
                // The tab forgets a MUID that the suite invalidates, as a
                // device that saw the message would.
                if let Ok(message) = Message::read(group, &bytes)
                    && matches!(message.body, Body::InvalidateMuid { .. })
                {
                    let _ = self.initiator.receive(group, &bytes, &mut |_, _: &[u8]| {});
                }
                if let Some(suite) = &mut self.suite {
                    suite.exchanges = suite.exchanges.saturating_add(1);
                }
                self.waiting.push_back(Request {
                    origin: Origin::Suite(id),
                    group,
                    bytes,
                });
                self.version += 1;
            }
            FromSuite::Done(results) => {
                let text = if results.passed() {
                    "The conformance suite passed the plugin."
                } else {
                    "The conformance suite failed the plugin on at least one rule."
                };
                self.end_suite(Some(results));
                self.note(text);
            }
        }
    }

    /// Ends the suite with `results`, if it has any: its exchanges that wait
    /// are dropped, the one under way goes nowhere, and a Discover finds the
    /// plugin again under the MUID that the suite left it.
    fn end_suite(&mut self, results: Option<Results>) {
        self.suite = None;
        self.results = results;
        self.waiting.retain(|request| request.origin == Origin::Tab);
        if std::mem::take(&mut self.rediscover) {
            self.ask(CiRequest::Discover);
        }
        self.version += 1;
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
            "daw": self.daw_replies(),
            "inBand": self.daw.as_ref().map(|_| json!({
                "on": self.in_band,
                "can": self.identity.is_some(),
            })),
            "lists": self.daw.as_ref().map(|daw| daw.lists().json()),
            "identity": self.identity.as_ref().map(identity_json),
            "busy": self.busy(),
            "suite": self.suite.as_ref().map(|suite| suite.exchanges),
            "found": self.found().map(found_json),
            "profiles": self.profiles.iter().map(row_json).collect::<Vec<_>>(),
            "details": self.details.as_ref().map(details_json),
            "results": self.results.as_ref().map(results_json),
            "properties": self.properties.json(),
            "log": self.log.iter().map(|line| json!({
                "number": line.number,
                "sent": line.sent,
                "text": line.text,
            })).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
impl MidiCi {
    /// Waits up to `wait` for the suite's thread to send its next message or
    /// its results, when nothing else is under way, so a test's ticks never
    /// get ahead of the thread.
    fn wait_for_suite(&mut self, wait: Duration) {
        if self.busy() {
            return;
        }
        let Some(suite) = &self.suite else {
            return;
        };
        if let Ok(message) = suite.from.recv_timeout(wait) {
            self.take_suite_message(message);
        }
    }
}

/// Returns a count that MIDI-CI sends in two 7-bit bytes, low first.
fn seven_bits(low: u8, high: u8) -> u16 {
    u16::from(low) | u16::from(high) << 7
}

/// Returns `count` channels in words.
fn channels(count: u16) -> String {
    if count == 1 {
        "1 channel".to_owned()
    } else {
        format!("{count} channels")
    }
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

/// Returns the channels of a Set Profile On or a report at `address` in
/// words: the whole group or block where MIDI-CI counts none.
fn reach(address: Address, count: u16) -> String {
    match (address, count) {
        (Address::Group, 0) => "the whole group".to_owned(),
        (Address::FunctionBlock, 0) => "the whole function block".to_owned(),
        _ => channels(count),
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

/// Returns what a NAK's status code means.
fn nak_meaning(status: u8) -> &'static str {
    match status {
        nak::NAK => "refused",
        nak::MESSAGE_NOT_SUPPORTED => "message not supported",
        nak::VERSION_NOT_SUPPORTED => "version not supported",
        nak::ADDRESS_NOT_IN_USE => "address not in use",
        nak::PROFILE_NOT_SUPPORTED => "profile not supported",
        nak::MALFORMED => "malformed",
        nak::BUSY => "busy",
        _ => "another reason",
    }
}

/// Returns a family or model number in hex, as a manifest's `midi-ci` key
/// writes it.
fn hex_number(number: u16) -> String {
    format!("{number:#04X}")
}

fn identity_json(identity: &Identity) -> Json {
    json!({
        "manufacturer": hex(&identity.manufacturer),
        "family": hex_number(identity.family),
        "model": hex_number(identity.model),
        "revision": identity.revision.map(|part| part.to_string()).join("."),
    })
}

fn found_json(found: &Discovered) -> Json {
    json!({
        "muid": format!("{:07X}", found.muid.value()),
        "identity": identity_json(&found.device.identity),
        "maxSysex": found.device.max_sysex,
        "profiles": found.device.categories.contains(Categories::PROFILES),
        "report": found.device.categories.contains(Categories::PROCESS_INQUIRY),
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
        "most": row.most,
    })
}

fn details_json(details: &Details) -> Json {
    let text = match (details.target, details.data.as_slice()) {
        (0x00, &[a, b, c, d]) => format!(
            "{} in use, of {} at most",
            channels(seven_bits(a, b)),
            channels(seven_bits(c, d))
        ),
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
    let at = message.address;
    let what = match &message.body {
        Body::Discovery(_) => "Discovery".to_owned(),
        Body::DiscoveryReply { device, .. } => format!(
            "Reply to Discovery: manufacturer {}, family {}, model {}, largest SysEx {} bytes",
            hex(&device.identity.manufacturer),
            hex_number(device.identity.family),
            hex_number(device.identity.model),
            device.max_sysex
        ),
        Body::InvalidateMuid { target } => format!("Invalidate MUID {:07X}", target.value()),
        Body::Ack(ack) => format!("ACK of {:02X}", ack.original),
        Body::Nak(nak) => format!(
            "NAK of {:02X}: {} (status {:02X}), details {}",
            nak.original,
            nak_meaning(nak.status),
            nak.status,
            hex(&nak.details)
        ),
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
            format!(
                "Set Profile On {} for {}",
                hex(&profile.0),
                reach(at, *channels)
            )
        }
        Body::SetProfileOff { profile } => format!("Set Profile Off {}", hex(&profile.0)),
        Body::ProfileEnabled { profile, channels } => format!(
            "Profile Enabled Report: {}, {}",
            hex(&profile.0),
            reach(at, *channels)
        ),
        Body::ProfileDisabled { profile, channels } => format!(
            "Profile Disabled Report: {}, {}",
            hex(&profile.0),
            reach(at, *channels)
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
        Body::ProcessCapabilities => "Inquiry: Process Inquiry Capabilities".to_owned(),
        Body::ProcessCapabilitiesReply { features } => {
            format!("Reply to Process Inquiry Capabilities: features {features:02X}")
        }
        Body::ReportInquiry { control, kinds } => format!(
            "Inquiry: MIDI Message Report, control {control:02X}, {}",
            kinds_text(*kinds)
        ),
        Body::ReportReply(kinds) => {
            format!("Reply to MIDI Message Report: {}", kinds_text(*kinds))
        }
        Body::ReportEnd => "End of MIDI Message Report".to_owned(),
        other => property::describe_message(other).unwrap_or_else(|| format!("{other:?}")),
    };
    let to = if message.destination.is_broadcast() {
        ", to every device"
    } else {
        ""
    };
    format!("{what}, at {}{to}", place(message.group, at))
}

/// Returns a report's kinds as its three bitmaps.
fn kinds_text(kinds: ReportKinds) -> String {
    format!(
        "system {:02X}, channel {:02X}, note {:02X}",
        kinds.system, kinds.channel, kinds.note
    )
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
