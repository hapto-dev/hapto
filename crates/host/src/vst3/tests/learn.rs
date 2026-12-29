//! Tests of learn's MIDI 2.0 controllers through the VST3 exporter: the grid
//! listed through `IMidiMapping2`, and the pool, whose proxies carry the
//! assignable controllers that learn listens to, bound as the host reports
//! them through `IMidiLearn2` and brought in line with learn at each tick,
//! each on its own group's bus, after the registered controllers that the
//! plugin ties to its parameters.

use std::cell::RefCell;
use std::rc::Rc;

use ::vst3::Steinberg::Vst::{BusDirections, BusDirections_, Midi2Controller, RestartFlags_};
use ::vst3::Steinberg::{kInvalidArgument, kResultFalse, kResultTrue};
use hapto_learn::{Config, Control, Learn, Mapping, Remap, Source, Takes};
use hapto_params::{FloatDecl, ParamId, RESERVED_HOST_IDS, host_id};
use hapto_ump::scale::unit_to_32;

use super::super::{HostCall, MappedController, TestHost};
use super::{Sender, Table, play, playing};
use crate::layout::Stereo;
use crate::{
    Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, RegisteredController, Status,
};

/// The grid's size, 16 channels by 130 controllers.
const GRID: u32 = 16 * 130;
/// How many proxies the pool has.
const POOL: usize = 128;
/// The input, where the plugin's controllers are mapped.
const INPUT: BusDirections = BusDirections_::kInput;

thread_local! {
    /// The parts of the last [`Learner`] made, which a test reaches between
    /// ticks, as an editor's code would.
    static PARTS: RefCell<Option<Rc<RefCell<Parts>>>> = const { RefCell::new(None) };
}

/// The learner's sustain pedal.
const SUSTAIN: Remap = Remap::new("sustain", 64);

/// A plugin that takes `GROUPS` groups of MIDI, turns learn on, and keeps
/// its parts where a test reaches them.
struct Learner<const GROUPS: u8 = 1> {
    _parts: Rc<RefCell<Parts>>,
}

/// A processor that plays nothing.
#[derive(Default)]
struct Quiet;

impl Processor for Quiet {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

impl<const GROUPS: u8> Plugin for Learner<GROUPS> {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.learner",
        vst3_class_id: [11; 16],
        midi_groups: GROUPS,
        ..<Sender<Quiet, false> as Plugin>::INFO
    };
    const REMAPS: &'static [Remap] = &[SUSTAIN];
    type Params = Table;
    type Processor = Quiet;

    fn new(_: Table, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        let parts = Rc::new(RefCell::new(parts));
        PARTS.set(Some(Rc::clone(&parts)));
        Learner { _parts: parts }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

/// A learner that ties MIDI's 3D sound controllers' gain (bank 0x3D,
/// index 2) to its gain parameter.
struct TiedLearner {
    _learner: Learner,
}

impl Plugin for TiedLearner {
    const INFO: PluginInfo = PluginInfo {
        registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
        ..<Learner as Plugin>::INFO
    };
    type Params = Table;
    type Processor = Quiet;

    fn new(table: Table, parts: Parts) -> Self {
        TiedLearner {
            _learner: Learner::new(table, parts),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

/// The first grid proxy's id.
fn first() -> u32 {
    *RESERVED_HOST_IDS.start()
}

/// The `slot`th pool proxy's id, after the grid's.
fn pool(slot: u32) -> u32 {
    first() + GRID + slot
}

/// A host of `P`, playing and ticked once, with nothing left to tell.
fn ticked<P: Plugin>() -> TestHost<P> {
    let host = playing::<P>();
    host.tick();
    let _ = host.calls();
    host
}

/// A learner, ticked once, with nothing left to tell.
fn learner() -> TestHost<Learner> {
    ticked()
}

/// Runs `f` on the last learner's learn, with its gain parameter.
fn learn<R>(f: impl FnOnce(&mut Learn, ParamId) -> R) -> R {
    PARTS.with_borrow(|parts| {
        let parts = parts.as_ref().expect("a learner was made").borrow();
        let gain = parts.set().id("gain").expect("declared");
        let mut learn = parts.learn();
        f(&mut learn, gain)
    })
}

/// The assignable controller `index` in `bank`, as VST3 names it.
fn assignable(bank: u8, index: u8) -> Midi2Controller {
    Midi2Controller {
        byte1: bank,
        byte2: index,
    }
}

/// An assignable controller `number` on group 0 and `channel`, as learn
/// records one.
fn nrpn(number: u16, channel: u8) -> Source {
    Source {
        control: Control::Nrpn(number),
        group: Some(0),
        channel: Some(channel),
    }
}

/// Whether `host` was asked since the last look to read the controllers it
/// maps again.
fn remapped<P: Plugin>(host: &TestHost<P>) -> bool {
    host.calls().iter().any(|call| {
        matches!(call, HostCall::Restart(flags)
            if flags & RestartFlags_::kMidiCCAssignmentChanged != 0)
    })
}

/// The pool's list of MIDI 2.0 controllers on the input.
fn listed<P: Plugin>(host: &TestHost<P>) -> Vec<(u32, u8, u16)> {
    host.midi2_mappings(INPUT)
}

/// The words of each MIDI 2.0 assignable controller that the last block
/// held, on any group, with its frame.
fn assignables_heard<P: Plugin>(host: &TestHost<P>) -> Vec<(u32, [u32; 2])> {
    host.component()
        .heard(|midi| {
            midi.packets()
                // Message type 4 and status 3, an assignable controller, on
                // any group.
                .filter(|packet| (packet.words[0] >> 20) & 0xF0F == 0x403)
                .map(|packet| (packet.offset, [packet.words[0], packet.words[1]]))
                .collect()
        })
        .expect("active")
}

#[test]
fn the_grid_is_listed_through_imidimapping2_as_through_imidimapping() {
    let host = learner();
    let grid = host.midi1_mappings(INPUT);
    assert_eq!(grid.len(), GRID as usize);
    assert_eq!(grid[0], (first(), 0, 0));
    assert_eq!(grid[GRID as usize - 1], (first() + GRID - 1, 15, 129));
    // One in 43 under Miri, which takes a second for each hundred.
    let stride = if cfg!(miri) { 43 } else { 1 };
    for (id, channel, controller) in grid.into_iter().step_by(stride) {
        assert_eq!(host.midi_mapping(i16::from(channel), controller), Some(id));
    }
    assert_eq!(listed(&host), []);
    // The plugin's controllers go out as events, so nothing maps them.
    let output = BusDirections_::kOutput;
    assert_eq!(host.midi1_mappings(output), []);
    assert_eq!(host.midi2_mappings(output), []);
}

#[test]
fn a_controller_reported_while_learn_is_armed_gets_a_proxy_and_is_learned() {
    let mut host = learner();
    learn(|learn, gain| learn.arm(gain, Takes::CONTROLLER)).expect("armed");
    assert_eq!(host.live_midi2(0, 2, assignable(1, 5)), kResultTrue);
    // Reported again, it keeps the one proxy.
    assert_eq!(host.live_midi2(0, 2, assignable(1, 5)), kResultTrue);
    host.tick();
    assert!(remapped(&host), "the host reads the lists again");
    assert_eq!(listed(&host), [(pool(0), 2, 128 + 5)]);
    let mapped = MappedController {
        bus: 0,
        channel: 2,
        registered: false,
        bank: 1,
        index: 5,
        id: pool(0),
    };
    assert_eq!(host.midi2_controllers(), [mapped]);

    // The host sends the controller through its proxy, as MIDI 2.0 at full
    // width at the point's frame, and learn captures it.
    play(&mut host, &[], &[(pool(0), &[(3, 1.0 / 3.0), (5, 1.0)])]);
    let head = 0x4032_0105;
    assert_eq!(unit_to_32(1.0 / 3.0), 0x5555_5555);
    assert_eq!(
        assignables_heard(&host),
        [(3, [head, 0x5555_5555]), (5, [head, 0xFFFF_FFFF])]
    );
    host.tick();
    let source = learn(|learn, gain| learn.mapping(gain).map(|mapping| mapping.source));
    assert_eq!(source, Some(nrpn(128 + 5, 2)));
    // Learn disarmed as it captured, and its mapping keeps the proxy.
    assert_eq!(learn(|learn, _| learn.armed()), None);
    assert_eq!(listed(&host), [(pool(0), 2, 128 + 5)]);
}

#[test]
fn a_controller_reported_while_armed_is_let_go_at_the_tick_after_learn_is_disarmed() {
    let host = learner();
    learn(|learn, gain| learn.arm(gain, Takes::CONTROLLER)).expect("armed");
    assert_eq!(host.live_midi2(0, 3, assignable(2, 2)), kResultTrue);
    host.tick();
    assert!(remapped(&host));
    assert_eq!(listed(&host), [(pool(0), 3, 2 * 128 + 2)]);
    assert!(learn(|learn, _| learn.cancel()));
    host.tick();
    assert!(remapped(&host), "the proxy was let go");
    assert_eq!(listed(&host), []);
    host.tick();
    assert!(!remapped(&host), "and the host was told once");
}

#[test]
fn a_controller_that_no_mapping_takes_and_no_armed_learn_captures_gets_no_proxy() {
    let host = learner();
    let knob = assignable(0, 9);
    assert_eq!(host.live_midi2(0, 0, knob), kResultFalse, "not armed");
    learn(|learn, gain| learn.arm(gain, Takes::NOTE)).expect("armed");
    assert_eq!(host.live_midi2(0, 0, knob), kResultFalse, "armed for notes");
    learn(|learn, gain| learn.arm(gain, Takes::CONTROLLER)).expect("armed");
    let registered = Midi2Controller {
        byte1: 0x80,
        byte2: 9,
    };
    assert_eq!(
        host.live_midi2(0, 0, registered),
        kResultFalse,
        "registered"
    );
    assert_eq!(host.live_midi2(1, 0, knob), kResultFalse, "another bus");
    assert_eq!(host.live_midi2(0, 16, knob), kResultFalse, "a 17th channel");
    host.tick();
    assert!(!remapped(&host));
    assert_eq!(listed(&host), []);
}

#[test]
fn a_mapping_s_controller_is_listed_for_the_host_and_again_after_a_load() {
    let host = learner();
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    assert!(remapped(&host));
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);
    let block = host.save().expect("saved");
    drop(host);

    // A new instance loads it, as a project that opens does.
    let host = learner();
    assert_eq!(listed(&host), []);
    assert_eq!(host.load(&block), Ok(()));
    host.tick();
    assert!(remapped(&host), "the load moved the mappings");
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);
}

#[test]
fn a_remap_s_controller_is_listed_for_the_host_and_plays_the_remap() {
    let mut host = learner();
    learn(|learn, _| learn.map(SUSTAIN, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    assert!(remapped(&host));
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);

    // The assignable controller arrives as the sustain pedal, at full width.
    play(&mut host, &[], &[(pool(0), &[(3, 1.0)])]);
    assert_eq!(assignables_heard(&host), []);
    let heard = host.component().heard(|midi| {
        midi.packets()
            .map(|packet| packet.words)
            .collect::<Vec<_>>()
    });
    let sustain = [0x40B4_4000, u32::MAX, 0, 0];
    assert_eq!(heard, Some(vec![sustain]));

    learn(|learn, _| learn.unmap(SUSTAIN)).expect("mapped");
    host.tick();
    assert_eq!(listed(&host), []);
}

#[test]
fn a_load_before_the_first_tick_is_listed_at_that_tick() {
    let host = learner();
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    let block = host.save().expect("saved");
    drop(host);

    let host = playing::<Learner>();
    assert_eq!(host.load(&block), Ok(()));
    host.tick();
    assert!(remapped(&host));
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);
}

#[test]
fn a_mapping_on_any_channel_gets_a_proxy_on_each_channel_the_host_reports() {
    let host = learner();
    let any = Source::any(Control::Nrpn(77));
    learn(|learn, gain| learn.map(gain, Mapping::new(any))).expect("mapped");
    host.tick();
    assert!(!remapped(&host), "no channel named yet");
    assert_eq!(listed(&host), []);
    assert_eq!(host.live_midi2(0, 9, assignable(0, 77)), kResultTrue);
    host.tick();
    assert!(remapped(&host));
    assert_eq!(listed(&host), [(pool(0), 9, 77)]);
}

#[test]
fn a_controller_reported_on_a_later_bus_gets_a_proxy_on_its_group_and_is_learned_there() {
    let mut host = ticked::<Learner<3>>();
    learn(|learn, gain| learn.arm(gain, Takes::CONTROLLER)).expect("armed");
    assert_eq!(
        host.live_midi2(3, 2, assignable(1, 5)),
        kResultFalse,
        "past the plugin's groups"
    );
    assert_eq!(host.live_midi2(1, 2, assignable(1, 5)), kResultTrue);
    host.tick();
    assert!(remapped(&host));
    assert_eq!(host.midi2_buses(INPUT), [(pool(0), 1)]);
    // The host sends it through the proxy, and it reaches the plugin on the
    // second group.
    play(&mut host, &[], &[(pool(0), &[(3, 1.0)])]);
    assert_eq!(assignables_heard(&host), [(3, [0x4132_0105, 0xFFFF_FFFF])]);
    host.tick();
    let source = learn(|learn, gain| learn.mapping(gain).map(|mapping| mapping.source));
    let second = Source {
        group: Some(1),
        ..nrpn(128 + 5, 2)
    };
    assert_eq!(source, Some(second));
    assert_eq!(
        host.midi2_buses(INPUT),
        [(pool(0), 1)],
        "kept by the mapping"
    );
}

#[test]
fn a_mapping_on_any_group_gets_a_proxy_on_each_of_the_plugin_s_groups() {
    let host = ticked::<Learner<3>>();
    let any_group = Source {
        group: None,
        ..nrpn(300, 4)
    };
    learn(|learn, gain| learn.map(gain, Mapping::new(any_group))).expect("mapped");
    host.tick();
    assert!(remapped(&host));
    assert_eq!(
        host.midi2_buses(INPUT),
        [(pool(0), 0), (pool(1), 1), (pool(2), 2)]
    );
    assert_eq!(
        listed(&host),
        [(pool(0), 4, 300), (pool(1), 4, 300), (pool(2), 4, 300)]
    );
}

#[test]
fn the_output_lists_no_controller_and_its_read_frees_no_slot() {
    let host = learner();
    let output = BusDirections_::kOutput;
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);
    assert_eq!(host.midi2_mappings(output), []);
    // The mapping goes, and the host reads only the output's list.
    learn(Learn::unmap).expect("unmapped");
    host.tick();
    assert_eq!(host.midi2_mappings(output), []);
    // So the slot let go still waits for the input's read.
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(301, 4)))).expect("mapped");
    host.tick();
    assert_eq!(listed(&host), [(pool(1), 4, 301)]);
}

#[test]
fn a_mapping_on_a_group_past_the_plugin_s_gets_no_proxy_and_tells_the_host_nothing() {
    let host = learner();
    let elsewhere = Source {
        group: Some(1),
        ..nrpn(300, 4)
    };
    learn(|learn, gain| learn.map(gain, Mapping::new(elsewhere))).expect("mapped");
    host.tick();
    assert!(!remapped(&host));
    assert_eq!(listed(&host), []);
}

#[test]
fn an_nrpn_learned_through_the_grid_gets_a_proxy_too() {
    let mut host = learner();
    learn(|learn, gain| learn.arm(gain, Takes::CONTROLLER)).expect("armed");
    let proxy = |number| host.midi_mapping(0, number).expect("mapped");
    let (high, low, entry, fine) = (proxy(99), proxy(98), proxy(6), proxy(38));
    // NRPN 300: its number's high byte (2) and low byte (44), then a value.
    let seven = |value: f64| value / 127.0;
    play(
        &mut host,
        &[],
        &[
            (high, &[(0, seven(2.0))]),
            (low, &[(0, seven(44.0))]),
            (entry, &[(0, seven(64.0))]),
            (fine, &[(0, 0.0)]),
        ],
    );
    host.tick();
    let source = learn(|learn, gain| learn.mapping(gain).map(|mapping| mapping.source));
    assert_eq!(source, Some(nrpn(300, 0)));
    assert!(remapped(&host));
    assert_eq!(listed(&host), [(pool(0), 0, 300)]);
}

#[test]
#[cfg_attr(
    miri,
    ignore = "129 mappings, each a new table, take minutes to interpret"
)]
fn mappings_past_the_pool_s_room_count_one_fault_until_it_has_room() {
    let host = learner();
    // Parameters made at run time, one mapped to each controller.
    let knobs: Vec<_> = PARTS.with_borrow(|parts| {
        let parts = parts.as_ref().expect("a learner was made").borrow();
        (0..=POOL)
            .map(|index| {
                // A declaration takes its key for the program's life.
                let key: &'static str = format!("knob{index}").leak();
                let knob = parts.add("", FloatDecl::new(key, key, 0.0..=1.0, 0.0));
                let number = u16::try_from(index).expect("small");
                let mut learn = parts.learn();
                learn
                    .map(&knob, Mapping::new(nrpn(number, 0)))
                    .expect("mapped");
                knob
            })
            .collect()
    });
    host.expect_faults(1);
    host.tick();
    assert!(remapped(&host));
    assert_eq!(listed(&host).len(), POOL);
    assert_eq!(host.faults(), 1);
    // Another read and another tick count nothing more.
    assert_eq!(listed(&host).len(), POOL);
    host.tick();
    assert_eq!(host.faults(), 1);
    drop(knobs);
}

#[test]
fn a_list_read_with_a_count_that_no_longer_matches_writes_nothing() {
    let host = learner();
    assert_eq!(
        host.read_midi2_list(0, false),
        kResultTrue,
        "empty, no room"
    );
    // The host counted before the tick bound a mapping's controller.
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    // A list with room to spare first, which a plugin that wrote anyway
    // would answer wrongly without writing past it.
    assert_eq!(host.read_midi2_list(2, true), kResultFalse);
    assert_eq!(host.read_midi2_list(0, true), kResultFalse);
    assert_eq!(host.read_midi2_list(1, false), kInvalidArgument);
    assert_eq!(host.read_midi2_list(1, true), kResultTrue);
}

#[test]
fn a_point_for_a_proxy_that_carries_nothing_plays_nothing() {
    let mut host = learner();
    play(&mut host, &[], &[(pool(5), &[(0, 0.5)])]);
    assert_eq!(assignables_heard(&host), []);
}

#[test]
fn a_slot_bound_again_plays_the_controller_it_carries_now() {
    let mut host = learner();
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);
    learn(Learn::unmap).expect("unmapped");
    host.tick();
    // The host reads the list, so slot 0 is free again.
    assert_eq!(listed(&host), []);
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(7, 9)))).expect("mapped");
    host.tick();
    assert_eq!(listed(&host), [(pool(0), 9, 7)]);
    play(&mut host, &[], &[(pool(0), &[(0, 1.0)])]);
    assert_eq!(assignables_heard(&host), [(0, [0x4039_0007, u32::MAX])]);
}

#[test]
fn the_pool_s_proxies_follow_the_registered_controllers_and_a_read_still_frees_a_slot() {
    let host = ticked::<TiedLearner>();
    let gain = host_id("gain");
    assert_eq!(
        host.midi2_registered(INPUT).len(),
        16,
        "one on each channel"
    );
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(300, 4)))).expect("mapped");
    host.tick();
    assert!(remapped(&host));
    let ids: Vec<u32> = host.midi2_buses(INPUT).iter().map(|&(id, _)| id).collect();
    let mut tied_first = vec![gain; 16];
    tied_first.push(pool(0));
    assert_eq!(ids, tied_first);
    assert_eq!(listed(&host), [(pool(0), 4, 300)]);
    // The mapping goes, and the host's read of the whole list frees its
    // slot, so the next mapping takes it again.
    learn(Learn::unmap).expect("unmapped");
    host.tick();
    assert_eq!(listed(&host), []);
    learn(|learn, gain| learn.map(gain, Mapping::new(nrpn(301, 4)))).expect("mapped");
    host.tick();
    assert_eq!(listed(&host), [(pool(0), 4, 301)]);
}
