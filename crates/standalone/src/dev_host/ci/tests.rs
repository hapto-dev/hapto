//! The MIDI-CI tab against a plugin hosted through the C interface, driven
//! as the dev host drives it: a block, then the tab's tick around the
//! plugin's. A test's tick waits for the suite's thread whenever nothing
//! else is under way, so its ticks never get ahead of the thread.
//! - Discover finds the plugin under its identity, lists its profiles and
//!   reads each one's channels. A second request while one is under way is
//!   ignored, and a request before Discover gets a note to discover first.
//! - The tab logs the Discovery that the plugin sends when it starts, and
//!   sends one Reply to Discovery, which expects no reply. It finds the plugin
//!   at the next Discover.
//! - A profile turned on and off, and one that the plugin turns on itself,
//!   show as the plugin reports them. Turn on asks a multi-channel profile
//!   for the most channels that its details gave.
//! - A full Profile Inquiry drops a profile at a place that no longer
//!   replies.
//! - Details at target 0x00 show the channels in use and the most, and
//!   details there that aren't four bytes long leave the counts as they were.
//! - The conformance suite passes the plugin from its own thread, the
//!   plugin's Discovery after the suite's Invalidate MUID included, and the
//!   tab finds the plugin again afterwards under its new MUID. The tab takes
//!   no request while the suite runs, but it replies to the plugin's
//!   Discovery. It also replies to the one that the plugin sends after another
//!   initiator invalidates its MUID, and reaches the plugin under the MUID
//!   that it found last.
//! - An exchange with no block waits for one and notes it, the suite stops,
//!   and a suite run after a stall reads only its own replies. Both hold for
//!   a request made long after the blocks stopped.
//! - An exchange counts only the replies to the MUID that sent it, waits for
//!   the block that took its message to end, and ends two blocks after the
//!   tick that read it.
//! - An exchange with no reply says so, a message waits while the queue has
//!   no room, and one exchange runs at a time. A suite whose thread ends
//!   without results says so, a suite's message that waits when the suite
//!   ends is not sent, and one too long for the queue is dropped and gets no
//!   reply. Quiet ticks leave the page's version as it was.
//! - A plugin that fills its MIDI out still gets its replies to the tab, and
//!   every note to the devices.
//! - Report shows each message of the plugin's MIDI Message Report between
//!   its beginning and its end, and how many it held.
//! - The page's fixture has the tab's shape, and posts what the tab reads.
//! - For a plugin without an identity or MIDI, the tab shows why it sends
//!   nothing, and sends nothing.

mod property;
mod vst3;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use hapto_host::ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
    ReportKinds,
};
use hapto_host::layout::{AnyLayout, Width};
use hapto_host::midi::{Channel, Group, Message as MidiMessage, Program};
use hapto_host::standalone::StandaloneBlock;
use hapto_host::{
    AuCodes, Block, Category, Event, MidiReport, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status,
};
use hapto_params::{Declarer, Params};
use hapto_ump::SysEx7;

use super::{
    CiRequest, FromSuite, MidiCi, Origin, Port, Replies, Request, STALL_TICKS, Suite, SuitePort,
};
use crate::block::Render;
use crate::dev_host::format::Format;
use crate::dev_host::hosted::{Hosted, host};
use crate::dev_host::midi::DevMidi;
use crate::dev_host::midi::INJECT_ROOM;

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);

const IDENTITY: Identity = Identity {
    manufacturer: [0x7D, 0, 0],
    family: 3,
    model: 4,
    revision: [0, 1, 0, 0],
};

const INFO: PluginInfo = PluginInfo {
    name: "Profiled",
    vendor: "Test",
    url: "",
    email: "",
    description: "",
    version: "0.1.0",
    id: "dev.test.profiled",
    vst3_class_id: [0; 16],
    au_codes: AuCodes {
        subtype: *b"prof",
        manufacturer: *b"Test",
    },
    category: Category::Instrument,
    features: &[],
    layouts: &[Width::STEREO],
    midi_input: true,
    midi_output: false,
    midi_groups: 1,
    note_controllers: &[],
    registered_controllers: &[],
};

#[derive(Clone)]
struct NoParams;

impl Params for NoParams {
    fn declare(_: &mut Declarer) -> Self {
        NoParams
    }
}

/// One slot for each test that changes a [`Profiled`] plugin from outside.
const SLOTS: usize = 4;
/// Set to have a [`Profiled`] plugin turn MPE on for 4 channels in its next
/// idle.
static MPE_ON: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have a [`Profiled`] plugin stop offering MPE in its next idle.
static DROP_MPE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];

/// A plugin that offers the Piano Profile on channel 1, on, and MPE on
/// channel 2 for up to 16 channels, off, that slot `K` changes, and whose
/// processor reports its control changes.
struct Profiled<const K: usize> {
    piano: bool,
    mpe: Option<Offer>,
}

impl<const K: usize> Plugin for Profiled<K> {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    const MIDI_REPORT: ReportKinds = ReportKinds::CONTROL_CHANGE;
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Profiled {
            piano: true,
            mpe: Some(Offer {
                max_channels: 16,
                ..Offer::channel(MPE, 0, 1, false)
            }),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn idle(&mut self) {
        if MPE_ON[K].swap(false, Ordering::Relaxed)
            && let Some(mpe) = &mut self.mpe
        {
            mpe.on = true;
            mpe.channels = 4;
        }
        if DROP_MPE[K].swap(false, Ordering::Relaxed) {
            self.mpe = None;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.piano));
        offers.extend(self.mpe);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if change.offer.profile == PIANO {
            self.piano = change.on;
        } else if let Some(mpe) = &mut self.mpe {
            mpe.on = change.on;
            mpe.channels = change.channels.clamp(1, 16);
        }
    }
}

/// Sends nothing, and reports the volume, the azimuth and the program of
/// channel 1 where its plugin declares their kinds.
struct Quiet;

impl Processor for Quiet {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }

    fn report(&self, report: &mut MidiReport<'_>) {
        report.send(MidiMessage::Control {
            group: Group::FIRST,
            channel: Channel::FIRST,
            controller: 7,
            value: 0.5,
        });
        report.send(MidiMessage::Registered {
            group: Group::FIRST,
            channel: Channel::FIRST,
            bank: 0x3D,
            index: 0x01,
            value: 0.5,
        });
        report.send(MidiMessage::Program {
            group: Group::FIRST,
            channel: Channel::FIRST,
            program: Program::number(3),
            bank: Some(129),
        });
    }
}

/// A plugin without an identity.
struct Unnamed;

impl Plugin for Unnamed {
    const INFO: PluginInfo = INFO;
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Unnamed
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

/// A plugin with an identity that takes no MIDI.
struct Deaf;

impl Plugin for Deaf {
    const INFO: PluginInfo = PluginInfo {
        midi_input: false,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Deaf
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

const FRAMES: usize = 64;

/// How the tab logs a Discovery from the plugin.
const DISCOVERY: &str = "Discovery, at the function block, to every device";

/// How the tab logs its own Reply to Discovery, which announces the tab's
/// identity.
const TAB_S_REPLY: &str = "Reply to Discovery: manufacturer 7C 00 00, family 0x00, model 0x00, \
                           largest SysEx 4096 bytes, at the function block";

/// Returns the tab of plugin `P`, hosted through the C interface.
fn tab<P: Plugin>() -> MidiCi {
    MidiCi::new::<P>(&*host::<P>(Format::Cabi))
}

/// The dev host's parts that the tab works with: the hosted plugin, its
/// logged render, the MIDI's log and the tab.
struct Rig {
    hosted: Box<dyn Hosted>,
    midi: DevMidi,
    render: Box<dyn Render>,
    ci: MidiCi,
    /// Whether a tick starts with the exporter's own timer. It does unless a
    /// test turns it off, as when the timer comes between two of the dev
    /// host's ticks.
    timer: bool,
}

impl Rig {
    /// Returns a rig of plugin `P` through the C interface.
    fn new<P: Plugin>() -> Rig {
        Rig::through::<P>(Format::Cabi)
    }

    fn through<P: Plugin>(format: Format) -> Rig {
        let hosted = host::<P>(format);
        let midi = DevMidi::none();
        let render = midi
            .render(&*hosted, 48_000.0, FRAMES, Width::STEREO)
            .expect("the plugin activates");
        Rig {
            ci: MidiCi::new::<P>(&*hosted),
            hosted,
            midi,
            render,
            timer: true,
        }
    }

    /// Plays a block, then ticks as the dev host does.
    fn step(&mut self) {
        self.block();
        self.tick();
    }

    /// Plays a block and returns what goes to the devices.
    fn block(&mut self) -> Vec<Event> {
        let input = [0.0_f32; FRAMES];
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        let outputs = &mut [&mut left[..], &mut right[..]];
        let mut sent = Vec::new();
        self.render.render(
            StandaloneBlock::new(&[&input, &input], outputs),
            &mut |events| sent.extend_from_slice(events),
        );
        sent
    }

    /// Ticks as the dev host does, with no block, once the suite's thread
    /// has sent what it will send next.
    fn tick(&mut self) {
        self.ci.wait_for_suite(Duration::from_secs(10));
        let injection = self.midi.injection().clone();
        if self.timer {
            self.hosted.timer();
        }
        self.ci.tick(&*self.hosted, &injection);
        let _ = self.midi.tick(std::time::Instant::now(), 1000);
        let _ = self.hosted.calls();
    }

    /// Steps until the tab has nothing under way and runs no suite.
    fn settle(&mut self) {
        for _ in 0..5000 {
            self.step();
            if !self.ci.busy() && self.ci.suite.is_none() {
                return;
            }
        }
        panic!("the tab never settled: {:?}", self.ci.log);
    }

    /// Returns each row of the tab's list as its address, profile, state and
    /// channels.
    fn rows(&self) -> Vec<(Address, ProfileId, bool, Option<u16>)> {
        self.ci
            .profiles
            .iter()
            .map(|row| (row.address, row.profile, row.on, row.channels))
            .collect()
    }

    fn discovered(&mut self) {
        self.ci.request(CiRequest::Discover);
        self.settle();
    }

    /// Returns the texts of the tab's log.
    fn texts(&self) -> Vec<&str> {
        self.ci.log.iter().map(|line| line.text.as_str()).collect()
    }

    /// Returns the Discoveries that the tab received from the plugin and the
    /// Replies to Discovery that the tab sent, in the order of its log.
    fn announcements(&self) -> Vec<&str> {
        self.ci
            .log
            .iter()
            .filter(|line| {
                (line.sent == Some(false) && line.text == DISCOVERY)
                    || (line.sent == Some(true) && line.text == TAB_S_REPLY)
            })
            .map(|line| line.text.as_str())
            .collect()
    }
}

/// Returns the bytes of `body` from `source` to `destination`, on the first
/// group.
fn bytes(address: Address, source: Muid, destination: Muid, body: Body<'_>) -> Vec<u8> {
    let mut bytes = Vec::new();
    Message::new(0, address, source, destination, body)
        .write(&mut bytes)
        .expect("a message");
    bytes
}

/// Gives `ci` a suite whose thread the test plays, and returns the thread's
/// ends: where it sends the tab its messages, and where it gets the
/// replies.
fn played_suite(ci: &mut MidiCi) -> (mpsc::Sender<FromSuite>, mpsc::Receiver<(u64, Replies)>) {
    let (to, from) = mpsc::channel();
    let (replies, back) = mpsc::channel();
    ci.suite = Some(Suite {
        from,
        replies,
        exchanges: 0,
    });
    (to, back)
}

#[test]
fn discover_finds_the_plugin_lists_its_profiles_and_reads_their_channels() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let found = rig.ci.found().expect("the plugin");
    assert_eq!(found.device.identity, IDENTITY);
    assert_eq!(found.device.max_sysex, 4096);
    assert_eq!(
        rig.rows(),
        [
            (Address::Channel(0), PIANO, true, Some(1)),
            (Address::Channel(1), MPE, false, None),
        ]
    );
    let most: Vec<Option<u16>> = rig.ci.profiles.iter().map(|row| row.most).collect();
    assert_eq!(most, [Some(1), Some(16)]);
    let json = rig.ci.json();
    assert_eq!(json["found"]["identity"]["manufacturer"], "7D 00 00");
    // The family and the model in hex, as the manifest's key writes them.
    assert_eq!(json["found"]["identity"]["family"], "0x03");
    assert_eq!(json["found"]["identity"]["model"], "0x04");
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.contains("family 0x03, model 0x04")),
        "{:?}",
        rig.texts()
    );
    assert_eq!(json["profiles"][0]["where"], "channel 1 of group 1");
    assert_eq!(json["profiles"][0]["profile"], "7E 20 00 01 01");
    assert_eq!(rig.hosted.faults(), 0);
}

#[test]
fn a_second_request_while_one_is_under_way_is_ignored() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.ci.request(CiRequest::Discover);
    rig.ci.request(CiRequest::Discover);
    rig.settle();
    let discoveries = rig
        .ci
        .log
        .iter()
        .filter(|line| line.sent == Some(true) && line.text.starts_with("Discovery"))
        .count();
    assert_eq!(discoveries, 1, "{:?}", rig.texts());
    assert!(
        !rig.texts()
            .iter()
            .any(|text| text.starts_with("Invalidate MUID"))
    );
    assert_eq!(rig.ci.initiator.discovered().len(), 1);
}

#[test]
fn the_tab_replies_to_the_discovery_that_the_plugin_sends_when_it_starts() {
    let mut rig = Rig::new::<Profiled<0>>();
    // Enough blocks for the plugin's Discovery and for the exchange that
    // carries the tab's reply.
    for _ in 0..16 {
        rig.step();
    }
    assert!(!rig.ci.busy(), "the plugin took the reply");
    let lines: Vec<(Option<bool>, &str)> = rig
        .ci
        .log
        .iter()
        .map(|line| (line.sent, line.text.as_str()))
        .collect();
    // One reply, and no note that nothing came back to it.
    assert_eq!(lines, [(Some(false), DISCOVERY), (Some(true), TAB_S_REPLY)]);
    // The tab lists nothing from the plugin's Discovery, so it finds the
    // plugin at the next Discover.
    assert!(rig.ci.found().is_none());
    assert!(rig.ci.initiator.discovered().is_empty());
    rig.discovered();
    assert!(rig.ci.found().is_some(), "{:?}", rig.texts());
    assert_eq!(rig.hosted.faults(), 0);
}

#[test]
fn a_request_before_discover_gets_a_note_to_discover_first() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.ci.request(CiRequest::Inquire);
    assert!(rig.ci.waiting.is_empty());
    assert_eq!(rig.texts().last(), Some(&"Discover the plugin first."));
}

#[test]
fn a_profile_turned_on_and_off_shows_as_the_plugin_reports_it() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let turn = |on| CiRequest::Profile {
        group: 0,
        address: Address::Channel(1),
        profile: MPE,
        on,
    };
    rig.ci.request(turn(true));
    rig.settle();
    // The plugin grants the most that its details gave, 16.
    assert!(
        rig.rows()
            .contains(&(Address::Channel(1), MPE, true, Some(16)))
    );
    assert!(
        rig.texts()
            .contains(&"Set Profile On 7E 31 00 01 01 for 16 channels, at channel 2 of group 1"),
        "{:?}",
        rig.texts()
    );
    rig.ci.request(turn(false));
    rig.settle();
    assert!(
        rig.rows()
            .contains(&(Address::Channel(1), MPE, false, Some(16)))
    );
}

#[test]
fn a_profile_that_the_plugin_turns_on_itself_shows_from_its_report() {
    let mut rig = Rig::new::<Profiled<1>>();
    rig.discovered();
    MPE_ON[1].store(true, Ordering::Relaxed);
    for _ in 0..4 {
        rig.step();
    }
    assert!(
        rig.rows()
            .contains(&(Address::Channel(1), MPE, true, Some(4)))
    );
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.ends_with("to every device"))
    );
}

#[test]
fn a_full_inquiry_drops_a_profile_at_a_place_that_no_longer_replies() {
    let mut rig = Rig::new::<Profiled<2>>();
    rig.discovered();
    DROP_MPE[2].store(true, Ordering::Relaxed);
    rig.step();
    rig.ci.request(CiRequest::Inquire);
    rig.settle();
    assert_eq!(
        rig.rows(),
        [(Address::Channel(0), PIANO, true, Some(1))],
        "{:?}",
        rig.texts()
    );
}

#[test]
fn details_at_target_0_show_the_channels_in_use_and_the_most() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    rig.ci.request(CiRequest::Details {
        group: 0,
        address: Address::Channel(0),
        profile: PIANO,
        target: 0,
    });
    rig.settle();
    let details = &rig.ci.json()["details"];
    assert_eq!(details["text"], "1 channel in use, of 1 channel at most");
    assert_eq!(details["bytes"], "01 00 01 00");
}

#[test]
fn details_at_target_0_that_are_not_four_bytes_long_leave_the_counts_as_they_were() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let plugin = rig.ci.found().expect("the plugin").muid;
    // MIDI-CI gives the counts at target 0x00 in four bytes, so a fifth
    // makes the reply one that the tab can't read them from.
    let body = Body::DetailsReply {
        profile: MPE,
        target: 0x00,
        data: &[2, 0, 8, 0, 0],
    };
    let reply = bytes(Address::Channel(1), plugin, rig.ci.initiator.muid(), body);
    let message = Message::read(0, &reply).expect("a message");
    rig.ci.apply(&message);
    let row = rig.ci.profiles.iter().find(|row| row.profile == MPE);
    assert_eq!(
        row.map(|row| (row.channels, row.most)),
        Some((None, Some(16)))
    );
    assert_eq!(rig.ci.json()["details"]["bytes"], "02 00 08 00 00");
}

#[test]
fn the_suite_passes_the_plugin_and_the_tab_finds_it_again_afterwards() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let before = rig.ci.found().expect("the plugin").muid;
    rig.ci.request(CiRequest::Suite);
    assert!(rig.ci.suite.is_some());
    rig.settle();
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
    assert!(!results.checks.is_empty());
    // The plugin's Discovery from its new MUID reached the suite.
    let announced = results
        .checks
        .iter()
        .find(|check| check.rule.starts_with("A device whose MUID is invalidated"))
        .expect("the check of the Discovery after an Invalidate MUID");
    assert_eq!(
        announced.outcome,
        hapto_host::ci::conformance::Outcome::Passed,
        "{results}"
    );
    // The suite invalidated the MUID that the tab knew, and the tab found the
    // plugin again under its new one.
    let after = rig.ci.found().expect("the plugin again").muid;
    assert_ne!(before, after);
    assert_eq!(
        rig.ci.initiator.discovered().len(),
        1,
        "the invalidated MUID is forgotten"
    );
    // The tab replied to the plugin's Discovery at its start and, while the
    // suite ran, to the one from its new MUID.
    assert_eq!(
        rig.announcements(),
        [DISCOVERY, TAB_S_REPLY, DISCOVERY, TAB_S_REPLY],
        "{:?}",
        rig.texts()
    );
    rig.ci.request(CiRequest::Inquire);
    rig.settle();
    assert_ne!(rig.texts().last(), Some(&"No reply."), "{:?}", rig.texts());
    // The suite left the profiles as it found them.
    let states: Vec<bool> = rig.ci.profiles.iter().map(|row| row.on).collect();
    assert_eq!(states, [true, false]);
}

#[test]
fn report_shows_each_message_of_the_report_between_its_beginning_and_its_end() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    assert_eq!(rig.ci.json()["found"]["report"], true);
    rig.ci.request(CiRequest::Report);
    rig.settle();
    let texts = rig.texts();
    let from = texts
        .iter()
        .position(|text| text.starts_with("Inquiry: MIDI Message Report"))
        .expect("the inquiry");
    assert_eq!(
        texts[from..],
        [
            "Inquiry: MIDI Message Report, control 7F, system 07, channel 3F, note 1F, at the \
             function block",
            "Reply to MIDI Message Report: system 00, channel 02, note 00, at the function block",
            "In the report: controller 7 (Channel Volume) 0.500, channel 1, group 1",
            "End of MIDI Message Report, at the function block",
            "The report held 1 message.",
        ]
    );
}

#[test]
fn the_tab_reaches_the_plugin_under_the_muid_that_it_found_last() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let before = rig.ci.found().expect("the plugin").muid;
    // An Invalidate MUID that reaches the plugin and not the tab, so the tab
    // still lists the MUID that the plugin gave up.
    let other = Muid::new(0x0345_6789).expect("28 bits");
    let body = Body::InvalidateMuid { target: before };
    let invalidate = bytes(Address::FunctionBlock, other, Muid::BROADCAST, body);
    let mut packets = Vec::new();
    SysEx7::packets(0, &invalidate, |words| packets.push(words));
    assert!(rig.midi.injection().send(&packets));
    rig.step();
    rig.step();
    rig.settle();
    // The plugin announced its new MUID with a Discovery, as it did at its
    // start, and the tab replied to each and listed nothing from it.
    assert_eq!(
        rig.announcements(),
        [DISCOVERY, TAB_S_REPLY, DISCOVERY, TAB_S_REPLY],
        "{:?}",
        rig.texts()
    );
    assert_eq!(rig.ci.initiator.discovered().len(), 1);
    rig.discovered();
    let after = rig.ci.found().expect("the plugin again").muid;
    assert_eq!(rig.ci.initiator.discovered().len(), 2, "both MUIDs");
    assert_ne!(before, after);
    // The Profile Inquiry after the Discovery went to the new MUID.
    assert!(!rig.texts().contains(&"No reply."), "{:?}", rig.texts());
}

#[test]
fn the_tab_takes_no_request_while_the_suite_runs() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.ci.request(CiRequest::Suite);
    rig.step();
    assert!(rig.ci.suite.is_some());
    rig.ci.request(CiRequest::Discover);
    assert!(
        rig.ci
            .waiting
            .iter()
            .all(|request| request.origin != Origin::Tab)
            && !rig.ci.log.iter().any(|line| line.sent == Some(true)),
        "the tab takes no request while the suite runs"
    );
    rig.settle();
}

#[test]
fn an_exchange_with_no_block_waits_for_one_and_notes_it() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.ci.request(CiRequest::Discover);
    for _ in 0..=STALL_TICKS {
        rig.tick();
    }
    assert!(rig.ci.current.is_some(), "it still waits");
    assert!(
        rig.texts()
            .last()
            .is_some_and(|text| text.starts_with("Waiting for a block")),
        "{:?}",
        rig.texts()
    );
    // Its message goes in with the next block, and the reply comes.
    rig.settle();
    assert!(rig.ci.found().is_some());
}

#[test]
fn the_suite_stops_when_no_block_plays_and_a_new_run_reads_only_its_own_replies() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.ci.request(CiRequest::Suite);
    for _ in 0..=STALL_TICKS {
        rig.tick();
    }
    assert!(rig.ci.suite.is_none() && rig.ci.results.is_none());
    assert!(
        rig.ci
            .waiting
            .iter()
            .all(|request| request.origin == Origin::Tab),
        "the stopped suite's messages that waited are dropped"
    );
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.starts_with("The conformance suite stopped")),
        "{:?}",
        rig.texts()
    );
    // The stopped suite's exchange still waits for a block, so a new run
    // waits too.
    rig.ci.request(CiRequest::Suite);
    assert!(rig.ci.suite.is_none());
    rig.settle();
    rig.ci.request(CiRequest::Suite);
    rig.settle();
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
}

#[test]
fn a_request_made_long_after_the_blocks_stopped_is_still_noted_as_waiting() {
    let mut rig = Rig::new::<Profiled<0>>();
    for _ in 0..=STALL_TICKS * 2 {
        rig.tick();
    }
    assert!(rig.texts().is_empty(), "{:?}", rig.texts());
    rig.ci.request(CiRequest::Discover);
    for _ in 0..=STALL_TICKS {
        rig.tick();
    }
    assert!(
        rig.texts()
            .last()
            .is_some_and(|text| text.starts_with("Waiting for a block")),
        "{:?}",
        rig.texts()
    );
}

#[test]
fn a_suite_started_long_after_the_blocks_stopped_still_stops() {
    let mut rig = Rig::new::<Profiled<0>>();
    for _ in 0..=STALL_TICKS * 2 {
        rig.tick();
    }
    rig.ci.request(CiRequest::Suite);
    for _ in 0..=STALL_TICKS {
        rig.tick();
    }
    assert!(rig.ci.suite.is_none() && rig.ci.results.is_none());
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.starts_with("The conformance suite stopped")),
        "{:?}",
        rig.texts()
    );
}

#[test]
fn a_reply_to_an_exchange_that_ran_out_of_time_reaches_no_later_one() {
    let (to, from) = mpsc::channel();
    let (replies, back) = mpsc::channel();
    let mut port = SuitePort {
        to,
        replies: back,
        next: 1,
    };
    // The reply to exchange 0 comes late, before the one to exchange 1.
    replies
        .send((0, vec![(0, vec![0xAA])]))
        .expect("the port listens");
    replies
        .send((1, vec![(0, vec![0xBB])]))
        .expect("the port listens");
    let mut got = Vec::new();
    port.exchange(0, &[0x7E, 0x7F, 0x0D], &mut got);
    assert_eq!(got, [(0, vec![0xBB])]);
    assert!(matches!(
        from.try_recv(),
        Ok(FromSuite::Exchange { id: 1, .. })
    ));
}

#[test]
fn an_exchange_counts_only_the_replies_to_the_muid_that_sent_it() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    rig.ci.request(CiRequest::Inquire);
    rig.tick();
    let asker = rig.ci.current.as_ref().and_then(|exchange| exchange.asker);
    let other = Muid::new(0x0123_4567).expect("28 bits");
    assert_eq!(asker, Some(rig.ci.initiator.muid()));
    let plugin = rig.ci.found().expect("the plugin").muid;
    let reply = |destination| {
        let device = Discovery {
            identity: IDENTITY,
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 0,
        };
        let body = Body::DiscoveryReply {
            device,
            function_block: None,
        };
        let mut bytes = Vec::new();
        Message::new(0, Address::FunctionBlock, plugin, destination, body)
            .write(&mut bytes)
            .expect("a message");
        bytes
    };
    // A reply to another device, and one to every device.
    rig.ci.received(0, &reply(other));
    rig.ci.received(0, &reply(Muid::BROADCAST));
    let exchange = rig.ci.current.as_ref().expect("the inquiry");
    assert_eq!(exchange.replies.len(), 1, "only the one to every device");
}

#[test]
fn an_exchange_waits_for_the_block_that_took_its_message_and_two_after_its_tick() {
    let rig = Rig::new::<Profiled<0>>();
    let mut ci = tab::<Profiled<0>>();
    let injection = rig.midi.injection().clone();
    ci.request(CiRequest::Discover);
    ci.before_tick(&injection);
    assert!(ci.current.is_some(), "sent");
    // A block that started before the message was queued ends without it.
    injection.count_block();
    ci.before_tick(&injection);
    ci.after_tick(&injection);
    let exchange = ci.current.as_ref().expect("under way");
    assert!(exchange.taken.is_none() && exchange.ticked.is_none());
    // A block takes the message and hasn't ended.
    assert!(injection.take() > 0);
    ci.before_tick(&injection);
    ci.after_tick(&injection);
    let exchange = ci.current.as_ref().expect("under way");
    assert!(exchange.taken.is_some() && exchange.ticked.is_none());
    // That block ends, so the next tick reads the message.
    injection.count_block();
    ci.before_tick(&injection);
    ci.after_tick(&injection);
    let ticked = ci.current.as_ref().and_then(|exchange| exchange.ticked);
    assert_eq!(ticked, Some(2));
    // A block after the tick may have missed the replies, and the next one
    // sends them.
    injection.count_block();
    ci.read(&injection);
    assert!(ci.current.is_some(), "one block after its tick");
    injection.count_block();
    ci.read(&injection);
    assert!(ci.current.is_none(), "two blocks after its tick");
}

#[test]
fn an_idle_tab_shows_why_and_sends_nothing() {
    let unnamed = tab::<Unnamed>();
    assert!(
        unnamed
            .why
            .is_some_and(|why| why.contains("names no MIDI-CI identity"))
    );
    assert_eq!(unnamed.json()["identity"], serde_json::Value::Null);
    let deaf = tab::<Deaf>();
    assert!(deaf.why.is_some_and(|why| why.contains("takes no MIDI")));
    for mut tab in [unnamed, deaf] {
        tab.request(CiRequest::Discover);
        tab.request(CiRequest::Suite);
        assert!(tab.waiting.is_empty() && tab.suite.is_none());
    }
}

/// The page's fixture, which `page/test/devHostMidiCi.test.ts` draws.
const FIXTURE: &str = include_str!("../../../tests/fixtures/midi_ci_tab.json");

/// Returns `value`'s shape: each object's keys with their shapes, an array's
/// first item's shape, and null for anything else.
pub(crate) fn shape(value: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, field)| (key.clone(), shape(field)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.first().map(shape).into_iter().collect()),
        _ => Value::Null,
    }
}

#[test]
fn the_page_s_fixture_has_the_tab_s_shape_and_posts_what_the_tab_reads() {
    let fixture: serde_json::Value = serde_json::from_str(FIXTURE).expect("JSON");
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    rig.ci.request(CiRequest::Details {
        group: 0,
        address: Address::Channel(0),
        profile: PIANO,
        target: 0,
    });
    rig.settle();
    rig.ci.request(CiRequest::Suite);
    rig.settle();
    // After the suite, which finds the plugin again.
    rig.ci.request(CiRequest::Get {
        resource: "ChannelList".into(),
    });
    rig.settle();
    assert_eq!(
        shape(&fixture["state"]["midiCi"]),
        shape(&rig.ci.json()),
        "regenerate the fixture's state.midiCi from MidiCi::json"
    );
    assert_eq!(
        shape(&fixture["vst3"]),
        shape(&vst3::shown()),
        "regenerate the fixture's vst3 from MidiCi::json"
    );
    let posts = fixture["posts"].as_object().expect("the posts");
    assert_eq!(posts.len(), 10);
    for (button, post) in posts {
        use crate::dev_host::message::Message;
        let read = Message::read(&post.to_string());
        let reads = match button.as_str() {
            "inBand" => read == Some(Message::InBand(true)),
            _ => matches!(read, Some(Message::Ci(_))),
        };
        assert!(reads, "{button}: {post}");
    }
}

#[test]
fn an_exchange_with_no_reply_says_so() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    // A Profile Inquiry to a MUID that no device has.
    let nobody = Muid::new(0x0234_5678).expect("28 bits");
    let inquiry = bytes(
        Address::FunctionBlock,
        rig.ci.initiator.muid(),
        nobody,
        Body::ProfileInquiry,
    );
    rig.ci.waiting.push_back(Request {
        origin: Origin::Tab,
        group: 0,
        bytes: inquiry,
    });
    rig.settle();
    assert_eq!(rig.texts().last(), Some(&"No reply."));
}

#[test]
fn a_suite_whose_thread_ends_without_results_says_so() {
    let mut ci = tab::<Profiled<0>>();
    let (to, _back) = played_suite(&mut ci);
    drop(to);
    let rig = Rig::new::<Profiled<0>>();
    ci.before_tick(rig.midi.injection());
    assert!(ci.suite.is_none() && ci.results.is_none());
    assert_eq!(
        ci.log.back().map(|line| line.text.as_str()),
        Some("The conformance suite stopped without results.")
    );
}

#[test]
fn a_suite_s_message_that_waits_when_the_suite_ends_is_not_sent() {
    let rig = Rig::new::<Profiled<0>>();
    let injection = rig.midi.injection().clone();
    let mut ci = tab::<Profiled<0>>();
    let (to, _back) = played_suite(&mut ci);
    let inquiry = bytes(
        Address::FunctionBlock,
        ci.initiator.muid(),
        Muid::BROADCAST,
        Body::ProfileInquiry,
    );
    let exchange = |id| FromSuite::Exchange {
        id,
        group: 0,
        bytes: inquiry.clone(),
    };
    to.send(exchange(0)).expect("the tab listens");
    ci.before_tick(&injection);
    assert!(ci.current.is_some(), "exchange 0 is under way");
    // The thread's wait for exchange 0 ran out, so it sent exchange 1, and
    // then it ended.
    to.send(exchange(1)).expect("the tab listens");
    drop(to);
    ci.before_tick(&injection);
    assert!(ci.suite.is_none());
    assert!(ci.waiting.is_empty(), "exchange 1 is dropped");
}

#[test]
fn a_suite_s_message_too_long_for_the_queue_is_dropped_and_gets_no_reply() {
    let rig = Rig::new::<Profiled<0>>();
    let injection = rig.midi.injection().clone();
    let mut ci = tab::<Profiled<0>>();
    let (to, back) = played_suite(&mut ci);
    // Six bytes go in each packet, so this takes one more packet than the
    // queue holds.
    let bytes = vec![0x01; (INJECT_ROOM + 1) * 6];
    to.send(FromSuite::Exchange {
        id: 0,
        group: 0,
        bytes,
    })
    .expect("the tab listens");
    ci.before_tick(&injection);
    assert_eq!(back.try_recv().ok(), Some((0, Vec::new())));
    assert!(ci.current.is_none() && ci.waiting.is_empty());
    assert!(!injection.waiting(), "nothing went in");
    assert_eq!(
        ci.log.back().map(|line| line.text.as_str()),
        Some("A message was too long for the tab's queue, and was dropped.")
    );
}

#[test]
fn a_message_waits_while_the_queue_has_no_room_and_one_exchange_runs_at_a_time() {
    let rig = Rig::new::<Profiled<0>>();
    let injection = rig.midi.injection().clone();
    let mut ci = tab::<Profiled<0>>();
    assert!(injection.send(&vec![[0x3020_0000, 0, 0, 0]; INJECT_ROOM]));
    ci.request(CiRequest::Discover);
    let version = ci.version();
    ci.before_tick(&injection);
    assert!(ci.current.is_none(), "the queue is full");
    assert_eq!(ci.version(), version, "nothing changed");
    injection.take();
    ci.before_tick(&injection);
    assert!(ci.current.is_some(), "the queue has room again");
    assert_ne!(ci.version(), version, "the sent line shows");
    // A second message waits for the first exchange to end.
    ci.waiting.push_back(Request {
        origin: Origin::Tab,
        group: 0,
        bytes: ci
            .waiting
            .front()
            .map_or_else(Vec::new, |r| r.bytes.clone()),
    });
    let waiting = ci.waiting.len();
    ci.before_tick(&injection);
    assert_eq!(ci.waiting.len(), waiting);
}

#[test]
fn quiet_ticks_leave_the_page_s_version_as_it_was() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let version = rig.ci.version();
    for _ in 0..10 {
        rig.step();
    }
    assert_eq!(rig.ci.version(), version);
}

/// A plugin with an identity whose processor fills the room that its plugin
/// declares, `MAX_EVENTS` notes in every block.
struct Full;

impl Plugin for Full {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.test.full",
        midi_output: true,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Fills;

    fn new(_: NoParams, _: Parts) -> Self {
        Full
    }

    fn activate(&mut self, _: &ProcessSetup) -> Fills {
        Fills
    }
}

struct Fills;

impl Processor for Fills {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        let mut out = block.midi_out;
        for _ in 0..hapto_host::MAX_EVENTS {
            out.send_packet(hapto_host::Event::new(0, [0x2090_3C7F, 0, 0, 0]));
        }
        Status::Continue
    }
}

#[test]
fn a_plugin_that_fills_its_midi_out_still_gets_its_replies_to_the_tab() {
    let cabi = Rig::new::<Full>();
    let mut vst3 = Rig::through::<Full>(Format::Vst3);
    vst3::switch(&mut vst3, true);
    for mut rig in [cabi, vst3] {
        rig.ci.request(CiRequest::Discover);
        for _ in 0..200 {
            let notes = rig.block().len();
            assert_eq!(
                notes,
                hapto_host::MAX_EVENTS,
                "every note goes to the devices"
            );
            rig.tick();
            if !rig.ci.busy() {
                break;
            }
        }
        assert!(rig.ci.found().is_some(), "{:?}", rig.texts());
    }
}
