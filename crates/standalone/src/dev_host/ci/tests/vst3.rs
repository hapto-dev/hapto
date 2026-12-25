//! The MIDI-CI tab in VST3, where the dev host plays the DAW:
//! - Discover finds the DAW under the dev host's own identity, with no block,
//!   and lists each profile that the plugin's lists show, on every bus and
//!   channel where they show it. It answers for a plugin without an identity.
//! - Each profile that the DAW reads from an item is the one that the
//!   exporter lists the item for.
//! - The lists show each item with the interface that lists it, where, and
//!   the profile that it's a sign of. Two items of one name stay two.
//! - A plugin that turns a profile off or on itself restarts its component,
//!   and the DAW reads the lists again and reports the change. It reads them
//!   for a change of the articulations alone too, and of the controllers
//!   alone. A restart that changes none of the lists says nothing.
//! - Set Profile Off leaves the profile on, and the log says why. The DAW
//!   refuses the details that it can't read and a profile that no item shows.
//! - The suite doesn't run while the DAW replies, and the tab asks it for no
//!   details to count channels.
//! - With the switch on, the plugin replies itself, passes the suite, and
//!   sends its report to the tab, none of which the devices get. The tab reads
//!   the report's MIDI 1.0 as whole messages. With the switch off again, the
//!   DAW replies, and the tab has forgotten what the plugin told it. The
//!   plugin's lists are followed meanwhile.
//! - While the switch is off, the plugin replies to no device, and what it
//!   sent before the switch went off reaches no later exchange. An exchange
//!   waits for the plugin's tick even if the exporter's timer never runs.
//! - The switch does nothing in the C interface, for a plugin without an
//!   identity, for a plugin that takes no MIDI, while the tab is busy or runs
//!   the suite, or when it's set already.
//! - Places are named in words.

use std::cell::{Cell, RefCell};

use hapto_host::ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
    ReportKinds,
};
use hapto_host::layout::Width;
use hapto_host::midi::{Articulations, Channel, Classification, Group};
use hapto_host::{
    Event, NoteController, Parts, Plugin, PluginInfo, ProcessSetup, RegisteredController,
};
use hapto_params::{Declarer, Kind, ParamDecl, Params};
use hapto_ump::SysEx7;
use serde_json::Value as Json;

use super::super::daw::{Lists, places};
use super::{CiRequest, Deaf, FRAMES, IDENTITY, INFO, Quiet, Rig, Unnamed};
use crate::dev_host::ci::NO_CALL;
use crate::dev_host::format::Format;
use crate::dev_host::hosted::host;

const ORCHESTRAL: ProfileId = ProfileId::standard(0x21, 0x01, 0x01, 0x01);
const PIANO: ProfileId = super::PIANO;
const DRAWBAR_ORGAN: ProfileId = ProfileId::standard(0x20, 0x01, 0x01, 0x01);
const ROTARY_SPEAKER: ProfileId = ProfileId::standard(0x22, 0x00, 0x01, 0x01);

thread_local! {
    /// The profiles that a [`Listed`] plugin offers now, which a test
    /// changes on its own thread, which ticks the plugin.
    static OFFERS: RefCell<Vec<Offer>> = const { RefCell::new(Vec::new()) };
    /// The short articulations that a [`Listed`] plugin plays now.
    static SHORTS: Cell<u8> = const { Cell::new(1) };
}

/// Sets the profiles that a [`Listed`] plugin offers.
fn offer(offers: &[Offer]) {
    OFFERS.with_borrow_mut(|now| *now = offers.to_vec());
}

/// The parameters that a [`Listed`] plugin's registered controllers move.
#[derive(Clone)]
struct Tied;

impl Params for Tied {
    fn declare(p: &mut Declarer) -> Self {
        let unit = Kind::continuous(0.0, 1.0, 0.0, None);
        p.extend(
            [
                ("lid", "Lid"),
                ("drawbar", "Drawbar"),
                ("speed", "Speed"),
                ("slur", "Slur"),
                ("mute", "Mute"),
                ("fine", "Fine Tuning"),
                ("extra", "Extra"),
            ]
            .map(|(key, name)| ParamDecl::new(key, name, unit, 0.0)),
        );
        Tied
    }
}

/// A plugin of two groups that declares an item of each profile that VST3
/// can show, and items of none, and offers [`OFFERS`]. It names an identity
/// if `ID`.
struct Listed<const ID: bool>;

impl<const ID: bool> Plugin for Listed<ID> {
    const INFO: PluginInfo = PluginInfo {
        midi_groups: 2,
        note_controllers: &[
            NoteController::assignable(0, "Bow Pressure"),
            NoteController::assignable(1, "Bow Pressure"),
            NoteController::registered(12),
            NoteController::registered(13),
            NoteController::registered(14),
            NoteController::registered(15),
        ],
        registered_controllers: &[
            RegisteredController::new(0x41, 0x07, "lid"),
            RegisteredController::new(0x40, 0x30, "drawbar"),
            RegisteredController::new(0x60, 0x20, "speed"),
            RegisteredController::new(0x20, 0x22, "slur"),
            RegisteredController::new(0x20, 0x23, "mute"),
            RegisteredController::new(0x00, 0x01, "fine"),
            // In the bank of the two above, but of no profile that VST3
            // can show.
            RegisteredController::new(0x20, 0x05, "extra"),
        ],
        ..INFO
    };
    const MIDI_CI: Option<Identity> = if ID { Some(IDENTITY) } else { None };
    const MIDI_REPORT: ReportKinds = ReportKinds::CONTROL_CHANGE
        .union(ReportKinds::REGISTERED)
        .union(ReportKinds::PROGRAM);
    type Params = Tied;
    type Processor = Quiet;

    fn new(_: Tied, _: Parts) -> Self {
        Listed
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn articulations(&self, _: Group, _: Channel) -> Articulations {
        Articulations::NONE.with(Classification::CORE, 0x0, 2).with(
            Classification::SHORTS,
            0x5,
            SHORTS.get(),
        )
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        OFFERS.with_borrow(|now| offers.extend_from_slice(now));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        OFFERS.with_borrow_mut(|now| {
            for offer in now.iter_mut() {
                if offer.profile == change.offer.profile {
                    offer.on = change.on;
                }
            }
        });
    }
}

/// Returns a rig of a [`Listed`] plugin in VST3 that offers `offers`.
fn listed(offers: &[Offer]) -> Rig {
    offer(offers);
    Rig::through::<Listed<true>>(Format::Vst3)
}

/// Returns each row of the tab's list as its group, channel, profile and
/// state.
fn rows(rig: &Rig) -> Vec<(u8, u8, ProfileId, bool)> {
    rig.ci
        .profiles
        .iter()
        .map(|row| {
            let channel = row.address.to_byte().expect("a channel");
            (row.group, channel, row.profile, row.on)
        })
        .collect()
}

/// Ticks with no block until the DAW has answered everything.
fn settle(rig: &mut Rig) {
    for _ in 0..100 {
        rig.tick();
        if !rig.ci.busy() {
            return;
        }
    }
    panic!("the DAW never answered: {:?}", rig.ci.log);
}

/// Sends `request` and ticks until the DAW has answered it.
fn ask(rig: &mut Rig, request: CiRequest) {
    rig.ci.request(request);
    settle(rig);
}

/// Returns a request for `profile`'s details at `target`, on channel 1.
fn details(profile: ProfileId, target: u8) -> CiRequest {
    CiRequest::Details {
        group: 0,
        address: Address::Channel(0),
        profile,
        target,
    }
}

/// Turns the switch, as the dev host does, and starts the plugin again.
pub(super) fn switch(rig: &mut Rig, on: bool) {
    assert!(rig.ci.reply_in_band(on, &*rig.hosted));
    rig.hosted.stop();
    rig.render = rig
        .midi
        .render(&*rig.hosted, 48_000.0, FRAMES, Width::STEREO)
        .expect("the plugin activates");
}

/// Returns the tab's state for the page's fixture: the DAW found for a
/// plugin with the Piano Profile on at channel 1, and the others off, with
/// that profile's details.
pub(super) fn shown() -> Json {
    let mut rig = listed(&[
        Offer::channel(PIANO, 0, 0, true),
        Offer::channel(ORCHESTRAL, 0, 0, false),
        Offer::channel(DRAWBAR_ORGAN, 0, 0, false),
        Offer::channel(ROTARY_SPEAKER, 0, 0, false),
    ]);
    ask(&mut rig, CiRequest::Discover);
    ask(&mut rig, details(PIANO, 0x00));
    rig.ci.json()
}

#[test]
fn discover_finds_the_daw_and_the_profiles_that_the_plugin_s_lists_show() {
    let mut rig = listed(&[
        Offer::channel(PIANO, 1, 4, true),
        Offer::channel(ORCHESTRAL, 0, 2, true),
        Offer::channel(DRAWBAR_ORGAN, 0, 0, false),
        Offer::channel(ROTARY_SPEAKER, 0, 0, false),
    ]);
    assert_eq!(rig.ci.json()["daw"], true);
    // No block has played, and none has to.
    ask(&mut rig, CiRequest::Discover);
    let found = rig.ci.found().expect("the DAW");
    // The dev host's own identity, not the plugin's, which a host can't read.
    assert_eq!(found.device.identity.manufacturer, [0x7C, 0, 0]);
    assert_eq!(found.device.identity.model, 1);
    assert_eq!(
        rows(&rig),
        [(0, 2, ORCHESTRAL, true), (1, 4, PIANO, true)],
        "a profile that is off lists nothing"
    );
    let counts: Vec<_> = rig
        .ci
        .profiles
        .iter()
        .map(|row| (row.channels, row.most))
        .collect();
    assert_eq!(counts, [(Some(1), Some(1)); 2]);
    let texts = rig.texts();
    let details = "Profile Details";
    assert!(
        !texts.iter().any(|text| text.starts_with(details)),
        "{texts:?}"
    );
    assert_eq!(rig.hosted.faults(), 0);
}

#[test]
fn the_daw_answers_for_a_plugin_without_an_identity() {
    offer(&[]);
    let mut rig = Rig::through::<Listed<false>>(Format::Vst3);
    ask(&mut rig, CiRequest::Discover);
    // Its items list on every channel, so each profile looks on there.
    assert_eq!(rig.ci.profiles.len(), 4 * 2 * 16);
    assert!(rig.ci.profiles.iter().all(|row| row.on));
    let json = rig.ci.json();
    assert_eq!(json["identity"], Json::Null);
    assert_eq!(json["inBand"]["can"], false);
    // A plugin that lists nothing of a profile has none.
    let mut plain = Rig::through::<Unnamed>(Format::Vst3);
    ask(&mut plain, CiRequest::Discover);
    assert!(plain.ci.found().is_some());
    assert_eq!(rows(&plain), []);
}

#[test]
fn the_daw_reads_each_profile_from_the_items_that_the_exporter_lists_for_it() {
    let names = [
        (ORCHESTRAL, "Note-On Orchestral Articulation"),
        (PIANO, "Piano"),
        (DRAWBAR_ORGAN, "Drawbar Organ"),
        (ROTARY_SPEAKER, "Rotary Speaker"),
    ];
    for (profile, name) in names {
        offer(&[Offer::channel(profile, 0, 2, true)]);
        let hosted = host::<Listed<true>>(Format::Vst3);
        let lists = hosted.lists().expect("read at first").json();
        let items = lists.as_array().expect("a list");
        // The exporter lists a claimed item where the profile is on, and any
        // other on every channel.
        for item in items {
            let place = if item["profile"] == name {
                "channel 3 of group 1"
            } else {
                "every channel"
            };
            assert_eq!(item["where"], place, "{name}: {item}");
        }
        assert!(items.iter().any(|item| item["profile"] == name), "{name}");
    }
}

#[test]
fn the_lists_show_each_item_with_its_interface_its_place_and_its_profile() {
    offer(&[Offer::channel(ORCHESTRAL, 0, 2, true)]);
    let hosted = host::<Listed<true>>(Format::Vst3);
    let lists = hosted.lists().expect("read at first").json();
    let mut items: Vec<Vec<&str>> = Vec::new();
    for item in lists.as_array().expect("a list") {
        let text = |key: &str| item[key].as_str().unwrap_or("none");
        items.push(vec![
            text("name"),
            text("through"),
            text("where"),
            text("profile"),
        ]);
    }
    let expressions = "INoteExpressionController";
    let mapping = "IMidiMapping2";
    let (here, everywhere) = ("channel 3 of group 1", "every channel");
    let orchestral = "Note-On Orchestral Articulation";
    let six = [
        "Volume",
        "Pan",
        "Tuning",
        "Vibrato",
        "Expression",
        "Brightness",
    ];
    let mut expected = vec![vec![
        "3 articulations in 2 classifications",
        "NoteOnOrchestralArticulation::IInfo",
        here,
        orchestral,
    ]];
    expected.extend(six.map(|name| vec![name, expressions, everywhere, "none"]));
    let rest = |name| vec![name, expressions, everywhere, "none"];
    expected.extend([rest("Bow Pressure"), rest("Bow Pressure")]);
    let piano = |name, through| vec![name, through, everywhere, "Piano"];
    expected.push(piano("Key Position (per-note controller 13)", expressions));
    expected.push(piano(
        "Hammer Position (per-note controller 14)",
        expressions,
    ));
    expected.push(piano(
        "Damper Position (per-note controller 15)",
        expressions,
    ));
    let mapped = |name, profile| vec![name, mapping, everywhere, profile];
    let sign = |name, through| vec![name, through, here, orchestral];
    expected.push(sign(
        "Playing Position (per-note controller 12)",
        expressions,
    ));
    expected.push(sign(
        "Core Sounds - Sustains and Strikes (note-on attribute type 0x10)",
        expressions,
    ));
    expected.push(sign(
        "Staccatos and Shorts (note-on attribute type 0x11)",
        expressions,
    ));
    expected.push(mapped("Registered controller 0x41/0x07, to Lid", "Piano"));
    expected.push(mapped(
        "Registered controller 0x40/0x30, to Drawbar",
        "Drawbar Organ",
    ));
    expected.push(mapped(
        "Registered controller 0x60/0x20, to Speed",
        "Rotary Speaker",
    ));
    expected.push(mapped(
        "Registered controller 0x00/0x01, to Fine Tuning",
        "none",
    ));
    expected.push(mapped("Registered controller 0x20/0x05, to Extra", "none"));
    expected.push(sign("Registered controller 0x20/0x22, to Slur", mapping));
    expected.push(sign("Registered controller 0x20/0x23, to Mute", mapping));
    assert_eq!(items, expected);
}

#[test]
fn a_profile_that_the_plugin_turns_off_itself_restarts_the_component_and_is_reported() {
    let mut rig = listed(&[
        Offer::channel(PIANO, 0, 0, true),
        Offer::channel(ORCHESTRAL, 0, 0, false),
        Offer::channel(DRAWBAR_ORGAN, 0, 0, false),
        Offer::channel(ROTARY_SPEAKER, 0, 0, false),
    ]);
    ask(&mut rig, CiRequest::Discover);
    assert_eq!(rows(&rig), [(0, 0, PIANO, true)]);
    let logged = rig.ci.log.len();
    offer(&[
        Offer::channel(PIANO, 0, 0, false),
        Offer::channel(ORCHESTRAL, 0, 5, true),
        Offer::channel(DRAWBAR_ORGAN, 0, 0, false),
        Offer::channel(ROTARY_SPEAKER, 0, 0, false),
    ]);
    // The plugin's tick restarts its component, and the tab reads the lists
    // at its next tick.
    rig.tick();
    rig.tick();
    assert_eq!(rows(&rig), [(0, 5, ORCHESTRAL, true)]);
    let texts: Vec<&str> = rig.texts().split_off(logged);
    let kinds: Vec<&str> = texts
        .iter()
        .map(|text| text.split_once(':').map_or(*text, |(kind, _)| kind))
        .collect();
    assert_eq!(
        kinds,
        [
            "The plugin restarted its component, so the dev host read its lists again.",
            "Profile Disabled Report",
            "Profile Removed Report",
            "Profile Added Report",
            "Profile Enabled Report",
        ],
        "{texts:?}"
    );
    // Nothing more once nothing changes.
    let (logged, version) = (rig.ci.log.len(), rig.ci.version());
    for _ in 0..5 {
        rig.step();
    }
    assert_eq!((rig.ci.log.len(), rig.ci.version()), (logged, version));
}

#[test]
fn a_restart_that_changes_none_of_the_lists_says_nothing() {
    let mut rig = listed(&[]);
    ask(&mut rig, CiRequest::Discover);
    let version = rig.ci.version();
    // An offer on every channel moves nothing, and an offer of MPE has no
    // counterpart in VST3.
    offer(&[Offer::function_block(PIANO, true)]);
    rig.tick();
    rig.tick();
    offer(&[Offer::channel(super::MPE, 0, 0, true)]);
    rig.tick();
    rig.tick();
    // A profile that turned off and on again between two reads leaves the
    // lists as the DAW read them.
    offer(&[Offer::channel(PIANO, 0, 0, false)]);
    rig.hosted.timer();
    offer(&[]);
    rig.hosted.timer();
    rig.tick();
    rig.tick();
    assert_eq!(rig.ci.version(), version, "{:?}", rig.texts().last());
}

#[test]
fn a_device_can_t_turn_a_profile_off_through_a_vst3_host() {
    let mut rig = listed(&[
        Offer::channel(PIANO, 0, 0, true),
        Offer::channel(ORCHESTRAL, 0, 0, false),
    ]);
    ask(&mut rig, CiRequest::Discover);
    let at = |profile| CiRequest::Profile {
        group: 0,
        address: Address::Channel(0),
        profile,
        on: false,
    };
    ask(&mut rig, at(PIANO));
    assert!(rows(&rig).contains(&(0, 0, PIANO, true)));
    let texts = rig.texts();
    let last = texts.split_last_chunk::<3>().expect("three lines").1;
    assert!(last[0].starts_with("Set Profile Off"), "{last:?}");
    assert!(last[1].starts_with("Profile Enabled Report"), "{last:?}");
    assert_eq!(last[2], NO_CALL);
    // The DAW refuses a profile that no item shows, and details that it has
    // no way to read.
    ask(&mut rig, at(ORCHESTRAL));
    let texts = rig.texts();
    let nak = "NAK of 23: profile not supported";
    assert!(
        texts.last().is_some_and(|text| text.starts_with(nak)),
        "{texts:?}"
    );
    ask(&mut rig, details(PIANO, 0x40));
    let texts = rig.texts();
    assert!(
        texts
            .last()
            .is_some_and(|text| text.starts_with("NAK of 28")),
        "{texts:?}"
    );
}

#[test]
fn the_suite_doesn_t_run_while_the_daw_replies() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    rig.ci.request(CiRequest::Suite);
    assert!(rig.ci.suite.is_none() && !rig.ci.busy());
    assert!(rig.ci.log.is_empty());
}

#[test]
fn with_the_switch_on_the_plugin_replies_itself_and_passes_the_suite() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    ask(&mut rig, CiRequest::Discover);
    let daw = rig.ci.found().expect("the DAW").muid;
    switch(&mut rig, true);
    assert_eq!(rig.ci.json()["daw"], false);
    assert_eq!(rig.ci.json()["inBand"]["on"], true);
    assert!(rig.ci.found().is_none() && rig.ci.profiles.is_empty());
    rig.discovered();
    let found = rig.ci.found().expect("the plugin");
    assert_eq!(found.device.identity, IDENTITY);
    assert_ne!(found.muid, daw);
    assert_eq!(rows(&rig), [(0, 0, PIANO, true)]);
    rig.ci.request(CiRequest::Suite);
    rig.settle();
    let results = rig.ci.results.as_ref().expect("the results");
    assert!(results.passed(), "{results:#?}");
    // The plugin turns its own profile off, and its lists follow, though the
    // DAW doesn't speak.
    rig.ci.request(CiRequest::Profile {
        group: 0,
        address: Address::Channel(0),
        profile: PIANO,
        on: false,
    });
    rig.settle();
    assert_eq!(rows(&rig), [(0, 0, PIANO, false)]);
    let lid = |rig: &Rig| {
        let lists = rig.ci.json()["lists"].clone();
        let items = lists.as_array().cloned().unwrap_or_default();
        items.iter().any(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| name.contains("Lid"))
        })
    };
    assert!(!lid(&rig), "the piano's items list nowhere");
    let restarted = "The plugin restarted its component";
    assert!(!rig.texts().iter().any(|text| text.starts_with(restarted)));

    switch(&mut rig, false);
    ask(&mut rig, CiRequest::Discover);
    assert_eq!(rig.ci.found().expect("the DAW").muid, daw);
    assert!(
        rows(&rig)
            .iter()
            .all(|(_, _, profile, _)| *profile != PIANO)
    );
    assert_eq!(rig.hosted.faults(), 0);
}

#[test]
fn the_plugin_s_own_replies_and_report_go_to_the_tab_and_none_to_the_devices() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    switch(&mut rig, true);
    rig.discovered();
    rig.ci.request(CiRequest::Report);
    let mut to_devices: Vec<Event> = Vec::new();
    for _ in 0..20 {
        to_devices.extend(rig.block());
        rig.tick();
    }
    let texts = rig.texts();
    let begins = |text: &&str| text.starts_with("Reply to MIDI Message Report");
    let from = texts.iter().position(begins).expect("a report") + 1;
    assert_eq!(
        texts[from..],
        [
            "In the report: controller 7 (Channel Volume) 0.500, channel 1, group 1",
            "In the report: registered controller 61:1 0.500, channel 1, group 1",
            "In the report: program 3, bank 129, channel 1, group 1",
            "End of MIDI Message Report, at the function block",
            "The report held 3 messages.",
        ]
    );
    assert_eq!(to_devices, []);
    assert_eq!(rig.hosted.faults(), 0);
}

/// Sends the plugin a Discovery, as a device would, and returns what the
/// plugin sends to the devices.
fn asked_by_a_device(rig: &mut Rig) -> Vec<Event> {
    let mut packets = Vec::new();
    let from = Muid::new(0x0A1_B2C3).expect("28 bits");
    let discovery = Body::Discovery(Discovery {
        identity: IDENTITY,
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    });
    let mut bytes = Vec::new();
    Message::new(0, Address::FunctionBlock, from, Muid::BROADCAST, discovery)
        .write(&mut bytes)
        .expect("a message");
    SysEx7::packets(0, &bytes, |words| packets.push(words));
    assert!(rig.midi.injection().send(&packets));
    let mut sent = Vec::new();
    for _ in 0..5 {
        sent.extend(rig.block());
        rig.tick();
    }
    sent
}

#[test]
fn the_plugin_replies_to_nobody_while_the_switch_is_off() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    assert_eq!(asked_by_a_device(&mut rig), [], "before it was ever on");
    switch(&mut rig, true);
    rig.discovered();
    switch(&mut rig, false);
    assert_eq!(asked_by_a_device(&mut rig), [], "off again");
}

#[test]
fn an_exchange_waits_for_a_tick_of_the_plugin_whatever_its_own_timer_does() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    switch(&mut rig, true);
    rig.timer = false;
    rig.discovered();
    assert!(rig.ci.found().is_some(), "{:?}", rig.texts());
}

#[test]
fn what_the_plugin_sent_before_the_switch_went_off_reaches_no_later_exchange() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    switch(&mut rig, true);
    rig.discovered();
    // The plugin reports its profile in a block that no tick has read.
    offer(&[Offer::channel(PIANO, 0, 0, false)]);
    rig.hosted.timer();
    rig.block();
    switch(&mut rig, false);
    rig.tick();
    let logged = rig.ci.log.len();
    switch(&mut rig, true);
    rig.tick();
    let texts: Vec<&str> = rig.texts().split_off(logged);
    assert!(
        !texts.iter().any(|text| text.starts_with("Profile")),
        "{texts:?}"
    );
}

#[test]
fn the_switch_does_nothing_where_the_plugin_can_t_reply_in_vst3_or_the_tab_is_busy() {
    offer(&[]);
    let mut cabi = Rig::through::<Listed<true>>(Format::Cabi);
    let mut unnamed = Rig::through::<Listed<false>>(Format::Vst3);
    let mut deaf = Rig::through::<Deaf>(Format::Vst3);
    for rig in [&mut cabi, &mut unnamed, &mut deaf] {
        assert!(!rig.ci.reply_in_band(true, &*rig.hosted));
        assert!(rig.ci.log.is_empty());
    }
    assert_eq!(cabi.ci.json()["inBand"], Json::Null);
    assert_eq!(cabi.ci.json()["lists"], Json::Null);
    assert!(deaf.ci.why.is_some_and(|why| why.contains("takes no MIDI")));
    assert_eq!(deaf.ci.json()["inBand"], Json::Null);
    deaf.ci.request(CiRequest::Discover);
    assert!(!deaf.ci.busy());

    let mut rig = listed(&[]);
    assert!(!rig.ci.reply_in_band(false, &*rig.hosted), "off already");
    rig.ci.request(CiRequest::Discover);
    assert!(!rig.ci.reply_in_band(true, &*rig.hosted), "a message waits");
    assert!(!rig.hosted.replies_in_band());
    settle(&mut rig);
    switch(&mut rig, true);
    assert!(rig.hosted.replies_in_band());
    rig.ci.request(CiRequest::Suite);
    assert!(!rig.ci.busy(), "the suite's thread has sent nothing yet");
    assert!(!rig.ci.reply_in_band(false, &*rig.hosted), "the suite runs");
    assert!(rig.hosted.replies_in_band());
    rig.settle();
    switch(&mut rig, false);
    assert!(!rig.hosted.replies_in_band());
}

#[test]
fn a_switch_forgets_what_the_tab_had_from_the_plugin() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    switch(&mut rig, true);
    rig.discovered();
    let requests = [
        CiRequest::Suite,
        details(PIANO, 0x00),
        CiRequest::Get {
            resource: "DeviceInfo".to_owned(),
        },
    ];
    for request in requests {
        rig.ci.request(request);
        rig.settle();
    }
    // A report whose end was lost.
    rig.ci.reported = Some(Vec::new());
    let has = |rig: &Rig| {
        let json = rig.ci.json();
        let some = |value: &Json| match value {
            Json::Array(items) => !items.is_empty(),
            other => !other.is_null(),
        };
        [
            some(&json["found"]),
            some(&json["profiles"]),
            some(&json["details"]),
            some(&json["results"]),
            some(&json["properties"]["resources"]),
            some(&json["properties"]["shown"]),
            rig.ci.reported.is_some(),
        ]
    };
    assert_eq!(has(&rig), [true; 7]);
    switch(&mut rig, false);
    assert_eq!(has(&rig), [false; 7]);
}

#[test]
fn the_page_follows_the_lists_while_the_plugin_replies_itself() {
    let mut rig = listed(&[Offer::channel(PIANO, 0, 0, true)]);
    switch(&mut rig, true);
    rig.discovered();
    let (logged, version) = (rig.ci.log.len(), rig.ci.version());
    SHORTS.set(3);
    rig.step();
    rig.step();
    let lists = rig.ci.json()["lists"].to_string();
    assert!(lists.contains("5 articulations in 2"), "{lists}");
    assert!(rig.ci.version() > version, "the page draws them");
    assert_eq!(rig.ci.log.len(), logged, "{:?}", rig.texts());
}

#[test]
fn places_are_named_in_words() {
    let named = |channels: &[u16], buses: u8| {
        let mut all = [0; 16];
        for (place, channels) in all.iter_mut().zip(channels) {
            *place = *channels;
        }
        places(&all, buses)
    };
    assert_eq!(named(&[u16::MAX], 1), "every channel");
    assert_eq!(
        named(&[u16::MAX, 0], 2),
        "every channel of group 1",
        "of two groups"
    );
    assert_eq!(
        named(&[1, 1 << 15], 2),
        "channel 1 of group 1, channel 16 of group 2"
    );
    assert_eq!(named(&[0b11], 1), "channels 1 and 2 of group 1");
    assert_eq!(
        named(&[0b1_0111_0101], 1),
        "channels 1, 3, 5 to 7 and 9 of group 1"
    );
}

#[test]
fn the_lists_are_read_once_until_a_restart_asks_for_them() {
    offer(&[Offer::channel(PIANO, 0, 0, true)]);
    let hosted = host::<Listed<true>>(Format::Vst3);
    let first: Lists = hosted.lists().expect("read at first");
    assert_eq!(hosted.lists(), None);
    hosted.timer();
    let _ = hosted.calls();
    assert_eq!(hosted.lists(), None, "nothing changed");
    offer(&[Offer::channel(PIANO, 0, 0, false)]);
    hosted.timer();
    assert_eq!(hosted.lists(), None, "the host hasn't taken the call yet");
    let calls = hosted.calls();
    let flags = &calls.first().expect("a restart").fields;
    assert_eq!(
        flags[..],
        [("Flags", "controllers note-expressions".into())]
    );
    let again = hosted.lists().expect("asked for");
    assert_ne!(again, first);
    // The drawbar organ's items are controllers alone.
    offer(&[
        Offer::channel(PIANO, 0, 0, false),
        Offer::channel(DRAWBAR_ORGAN, 0, 0, true),
    ]);
    hosted.timer();
    let calls = hosted.calls();
    let flags = &calls.first().expect("a restart").fields;
    assert_eq!(flags[..], [("Flags", "controllers".into())]);
    let mapped = hosted.lists().expect("asked for");
    assert_ne!(mapped, again);
    // The articulations are key switches and note expressions to a VST3 host.
    SHORTS.set(2);
    hosted.timer();
    let calls = hosted.calls();
    let flags = &calls.first().expect("a restart").fields;
    assert_eq!(
        flags[..],
        [("Flags", "note-expressions key-switches".into())]
    );
    assert_ne!(hosted.lists().expect("asked for"), mapped);
}
