//! The MIDI-CI tab against a plugin hosted through the C interface, as the
//! dev host drives it: a block, the tab's mark before the plugin's tick,
//! the tick, its mark after it, and the log.
//! - Discover finds the plugin under its identity and lists its profiles.
//! - A profile turned off and on, and one that the plugin turns on itself,
//!   show as the plugin reports them.
//! - Details at target 0x00 show the channels in use and the most.
//! - The conformance suite passes the plugin from its own thread.
//! - An exchange with no block waits for one and says so, and the suite
//!   stops.
//! - In VST3, and for a plugin without an identity or MIDI, the tab says why
//!   it sends nothing, and sends nothing.

use std::sync::atomic::{AtomicBool, Ordering};

use hapto_host::ci::{Address, Identity, Offer, ProfileChange, ProfileId};
use hapto_host::layout::{AnyLayout, Width};
use hapto_host::standalone::StandaloneBlock;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_params::{Declarer, Params};

use super::{CiRequest, MidiCi, Origin, STALL_TICKS};
use crate::block::Render;
use crate::dev_host::format::Format;
use crate::dev_host::hosted::{Hosted, host};
use crate::dev_host::midi::DevMidi;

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
};

#[derive(Clone)]
struct NoParams;

impl Params for NoParams {
    fn declare(_: &mut Declarer) -> Self {
        NoParams
    }
}

/// Set to have a [`Profiled`] plugin turn MPE on in its next idle.
static MPE_ON: AtomicBool = AtomicBool::new(false);

/// A plugin that offers the Piano Profile on channel 1, on, and MPE on
/// channel 2 for up to 16 channels, off. `SELF_ON` has it read
/// [`MPE_ON`].
struct Profiled<const SELF_ON: bool> {
    piano: bool,
    mpe: Offer,
}

impl<const SELF_ON: bool> Plugin for Profiled<SELF_ON> {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Profiled {
            piano: true,
            mpe: Offer {
                max_channels: 16,
                ..Offer::channel(MPE, 0, 1, false)
            },
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn idle(&mut self) {
        if SELF_ON && MPE_ON.swap(false, Ordering::Relaxed) {
            self.mpe.on = true;
            self.mpe.channels = 4;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.piano));
        offers.push(self.mpe);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if change.offer.profile == PIANO {
            self.piano = change.on;
        } else {
            self.mpe.on = change.on;
            self.mpe.channels = change.channels.clamp(1, 16);
        }
    }
}

struct Quiet;

impl Processor for Quiet {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Continue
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

/// The dev host's parts that the tab works with: the hosted plugin, its
/// logged render, the MIDI's log and the tab.
struct Rig {
    hosted: Box<dyn Hosted>,
    midi: DevMidi,
    render: Box<dyn Render>,
    ci: MidiCi,
}

impl Rig {
    fn new<P: Plugin>() -> Rig {
        let hosted = host::<P>(Format::Cabi);
        let midi = DevMidi::none();
        let render = midi
            .render(&*hosted, 48_000.0, FRAMES, Width::STEREO)
            .expect("the plugin activates");
        Rig {
            hosted,
            midi,
            render,
            ci: MidiCi::new::<P>(Format::Cabi),
        }
    }

    /// Plays a block, then ticks as the dev host does.
    fn step(&mut self) {
        let input = [0.0_f32; FRAMES];
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        let outputs = &mut [&mut left[..], &mut right[..]];
        self.render.render(
            StandaloneBlock::new(&[&input, &input], outputs),
            &mut |_| {},
        );
        self.tick();
    }

    /// Ticks as the dev host does, with no block.
    fn tick(&mut self) {
        let injection = self.midi.injection().clone();
        self.ci.before_tick(&injection);
        self.hosted.tick();
        self.ci.after_tick(&injection);
        let blocks = injection.blocks();
        let (seen, _) = self.midi.tick(std::time::Instant::now(), 1000);
        self.ci.seen(blocks, &seen);
    }

    /// Steps until the tab has nothing under way, and returns how many steps
    /// it took.
    fn settle(&mut self) -> usize {
        for steps in 1..=2000 {
            self.step();
            let idle = self.ci.current.is_none() && self.ci.waiting.is_empty();
            if idle && self.ci.suite.is_none() {
                return steps;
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
}

#[test]
fn discover_finds_the_plugin_and_lists_its_profiles() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.discovered();
    let found = rig.ci.initiator.discovered().first().expect("the plugin");
    assert_eq!(found.device.identity, IDENTITY);
    assert_eq!(found.device.max_sysex, 4096);
    assert_eq!(
        rig.rows(),
        [
            (Address::Channel(0), PIANO, true, None),
            (Address::Channel(1), MPE, false, None),
        ]
    );
    let json = rig.ci.json();
    assert_eq!(json["found"]["identity"]["manufacturer"], "7D 00 00");
    assert_eq!(json["profiles"][0]["where"], "channel 1 of group 1");
    assert_eq!(json["profiles"][0]["profile"], "7E 20 00 01 01");
    assert_eq!(rig.hosted.faults(), 0);
}

#[test]
fn a_profile_turned_off_and_on_shows_as_the_plugin_reports_it() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.discovered();
    let turn = |on| CiRequest::Profile {
        group: 0,
        address: Address::Channel(1),
        profile: MPE,
        on,
    };
    rig.ci.request(turn(true));
    rig.settle();
    assert!(
        rig.rows()
            .contains(&(Address::Channel(1), MPE, true, Some(1)))
    );
    rig.ci.request(turn(false));
    rig.settle();
    assert!(
        rig.rows()
            .contains(&(Address::Channel(1), MPE, false, Some(1)))
    );
    let texts: Vec<&str> = rig.ci.log.iter().map(|line| line.text.as_str()).collect();
    assert!(
        texts.contains(&"Set Profile Off 7E 31 00 01 01, at channel 2 of group 1"),
        "{texts:?}"
    );
}

#[test]
fn a_profile_that_the_plugin_turns_on_itself_shows_from_its_report() {
    let mut rig = Rig::new::<Profiled<true>>();
    rig.discovered();
    MPE_ON.store(true, Ordering::Relaxed);
    for _ in 0..4 {
        rig.step();
    }
    assert!(
        rig.rows()
            .contains(&(Address::Channel(1), MPE, true, Some(4)))
    );
}

#[test]
fn details_at_target_0_show_the_channels_in_use_and_the_most() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.discovered();
    rig.ci.request(CiRequest::Details {
        group: 0,
        address: Address::Channel(0),
        profile: PIANO,
        target: 0,
    });
    rig.settle();
    let details = &rig.ci.json()["details"];
    assert_eq!(details["text"], "1 channels in use, of 1 at most");
    assert_eq!(details["bytes"], "01 00 01 00");
    assert!(
        rig.rows()
            .contains(&(Address::Channel(0), PIANO, true, Some(1)))
    );
}

#[test]
fn the_conformance_suite_passes_the_plugin_from_its_own_thread() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.ci.request(CiRequest::Suite);
    assert!(rig.ci.suite.is_some());
    rig.settle();
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
    assert!(!results.checks.is_empty());
    // It leaves the profiles as it found them.
    rig.discovered();
    assert_eq!(
        rig.rows(),
        [
            (Address::Channel(0), PIANO, true, Some(1)),
            (Address::Channel(1), MPE, false, Some(1)),
        ]
    );
}

#[test]
fn an_exchange_with_no_block_waits_for_one_and_says_so() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.ci.request(CiRequest::Discover);
    for _ in 0..STALL_TICKS {
        rig.tick();
    }
    assert!(rig.ci.current.is_some(), "it still waits");
    let last = rig.ci.log.back().expect("a note");
    assert!(last.text.starts_with("Waiting for a block"), "{last:?}");
    // Its message goes in with the next block, and the reply comes.
    rig.settle();
    assert!(!rig.ci.initiator.discovered().is_empty());
}

#[test]
fn the_suite_stops_when_no_block_plays() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.ci.request(CiRequest::Suite);
    for _ in 0..STALL_TICKS + 50 {
        rig.tick();
        if rig.ci.suite.is_none() {
            break;
        }
    }
    assert!(rig.ci.suite.is_none() && rig.ci.results.is_none());
    assert!(
        rig.ci
            .log
            .iter()
            .any(|line| line.text.starts_with("The conformance suite stopped")),
        "{:?}",
        rig.ci.log
    );
    // The tab can talk to the plugin again once blocks play.
    rig.settle();
    rig.discovered();
    assert!(!rig.ci.initiator.discovered().is_empty());
}

#[test]
fn a_request_before_discover_asks_for_discover_first() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.ci.request(CiRequest::Inquire);
    assert!(rig.ci.waiting.is_empty());
    let last = rig.ci.log.back().expect("a note");
    assert_eq!(last.text, "Discover the plugin first.");
}

#[test]
fn the_tab_says_why_it_sends_nothing_where_it_cant_talk_to_the_plugin() {
    let vst3 = MidiCi::new::<Profiled<false>>(Format::Vst3);
    assert!(vst3.why.is_some_and(|why| why.starts_with("In VST3")));
    let unnamed = MidiCi::new::<Unnamed>(Format::Cabi);
    assert!(
        unnamed
            .why
            .is_some_and(|why| why.contains("names no MIDI-CI identity"))
    );
    assert_eq!(unnamed.json()["identity"], serde_json::Value::Null);
    let deaf = MidiCi::new::<Deaf>(Format::Cabi);
    assert!(deaf.why.is_some_and(|why| why.contains("takes no MIDI")));
    for mut tab in [vst3, unnamed, deaf] {
        tab.request(CiRequest::Discover);
        tab.request(CiRequest::Suite);
        assert!(tab.waiting.is_empty() && tab.suite.is_none());
    }
}

#[test]
fn the_suite_s_exchanges_are_its_own_and_the_tab_waits_meanwhile() {
    let mut rig = Rig::new::<Profiled<false>>();
    rig.ci.request(CiRequest::Suite);
    // The suite's first message reaches the queue within a few ticks.
    for _ in 0..50 {
        rig.step();
        if rig.ci.current.is_some() {
            break;
        }
    }
    let current = rig.ci.current.as_ref().expect("an exchange");
    assert_eq!(current.origin, Origin::Suite);
    rig.ci.request(CiRequest::Discover);
    assert!(
        rig.ci
            .waiting
            .iter()
            .all(|request| request.origin == Origin::Suite),
        "the tab's own requests wait for the suite"
    );
    rig.settle();
}
