//! The control changes that the user's mappings reassign: on which groups and
//! channels, for each kind of target, which of them a remap reassigns, and
//! whether they are the ones that learn's audio side uses, removes or
//! rewrites.

mod common;

use hapto_learn::{
    Config, Control, Curve, Mapping, Remap, SharedControllers, Source, Takes, Target, TargetId,
};
use hapto_midi::{Channel, Group};
use hapto_params::{Declarer, FloatDecl};
use hapto_ump::{ChannelMessage, ChannelVoice, EventList, Midi1Message};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

use common::{Rig, cc, midi2, on, upgraded};

const SUSTAIN: Remap = Remap::new("sustain", 64);
const SOFT: Remap = Remap::new("soft", 67);

/// No controller.
const NONE: [u8; 0] = [];

/// Returns a rig of two parameters at 0.5 with two pedals as remaps.
fn rig(exclusive: bool) -> Rig {
    let mut config = Config::default();
    config.remaps = vec![SUSTAIN, SOFT];
    config.exclusive = exclusive;
    Rig::new(2, 0.5, config)
}

/// The mapping of `control` on any group and channel.
fn any(control: Control) -> Mapping {
    Mapping::new(Source::any(control))
}

/// Returns the controllers reassigned on `channel` of `group`, each from 0,
/// in order and each once.
fn reassigned_on(rig: &Rig, group: u8, channel: u8) -> Vec<u8> {
    let (group, channel) = (Group::from_wire(group), Channel::from_wire(channel));
    let controllers = rig.learn.reassigned_controllers(group, channel);
    let mut controllers: Vec<u8> = controllers.map(|(_, controller)| controller).collect();
    controllers.sort_unstable();
    controllers.dedup();
    controllers
}

/// Returns the controllers reassigned on channel 1 of group 1.
fn reassigned(rig: &Rig) -> Vec<u8> {
    reassigned_on(rig, 0, 0)
}

/// Returns what learn returns for channel 1 of group 1, in its own order.
fn with_targets(rig: &Rig) -> Vec<(TargetId, u8)> {
    let all = rig
        .learn
        .reassigned_controllers(Group::FIRST, Channel::FIRST);
    all.collect()
}

/// A target of the plugin's own that does nothing.
struct Nothing;

impl Target for Nothing {
    fn begin(&mut self) {}
    fn apply(&mut self, _: f64) {}
    fn end(&mut self) {}
}

#[test]
fn a_mapping_reassigns_its_controller_on_the_groups_and_channels_that_it_listens_to() {
    let everywhere = [[true; 2]; 2];
    for (group, channel, expected) in [
        (None, None, everywhere),
        (Some(0), None, [[true, true], [false, false]]),
        (None, Some(1), [[false, true], [false, true]]),
        (Some(1), Some(0), [[false, false], [true, false]]),
    ] {
        let mut rig = rig(false);
        let control = Control::Cc(7);
        let source = Source {
            control,
            group,
            channel,
        };
        rig.map(0, source);
        for (group, channels) in (0..).zip(expected) {
            for (channel, listens) in (0..).zip(channels) {
                let expected: &[u8] = if listens { &[7] } else { &[] };
                assert_eq!(reassigned_on(&rig, group, channel), expected, "{source:?}");
            }
        }
    }
}

#[test]
fn a_controller_comes_once_for_each_mapping_that_reassigns_it() {
    let mut rig = rig(false);
    for index in 0..2 {
        rig.map(index, Source::any(Control::Cc(7)));
    }
    let (first, second) = (rig.ids[0].into(), rig.ids[1].into());
    assert_eq!(with_targets(&rig), [(first, 7), (second, 7)]);
}

#[test]
fn every_kind_of_target_reassigns_its_controller_while_it_is_mapped() {
    let mut rig = rig(false);
    let fader = rig.learn.register("fader", Box::new(Nothing));
    let fader = fader.expect("a free key");
    let decl = FloatDecl::new("volume", "Volume", 0.0..=1.0, 0.5);
    let (volume, _) = Declarer::run_time_one(&rig.set, Box::new(|_| None), decl);
    rig.map(0, Source::any(Control::Cc(7)));
    rig.learn.map(fader, any(Control::Cc(8))).expect("legal");
    rig.learn.map(&volume, any(Control::Cc(9))).expect("legal");
    rig.learn.map(SUSTAIN, any(Control::Cc(4))).expect("legal");
    let all = with_targets(&rig);
    let [parameter, custom, (run_time, 9), taught, own] = all[..] else {
        panic!("one for each target, and the remap's own: {all:?}");
    };
    assert_eq!(parameter, (rig.ids[0].into(), 7));
    assert_eq!(custom, (fader.into(), 8));
    assert!(matches!(run_time, TargetId::RunTime(_)));
    assert_eq!([taught, own], [(SUSTAIN.into(), 4), (SUSTAIN.into(), 64)]);

    // Learn holds the mapping of a target that goes, and the controller has
    // its function back until the target returns.
    assert!(rig.learn.detach(fader));
    assert_eq!(reassigned(&rig), [4, 7, 9, 64]);
    let back = rig.learn.register("fader", Box::new(Nothing));
    assert!(with_targets(&rig).contains(&(back.expect("a free key").into(), 8)));
}

#[test]
fn every_controller_that_learn_can_bind_is_returned() {
    let mut rig = rig(false);
    let target = rig.ids[0];
    let returned = (0..128_u8).filter(|&controller| {
        let bound = rig.learn.map(target, any(Control::Cc(controller)));
        bound.is_ok() && with_targets(&rig) == [(target.into(), controller)]
    });
    // Learn never binds the increment, the decrement and the bytes that
    // address an RPN or an NRPN.
    let expected: Vec<u8> = (0..96).chain(102..128).collect();
    assert_eq!(returned.collect::<Vec<u8>>(), expected);
}

#[test]
fn a_program_change_and_an_rpn_get_past_a_mapping_of_the_controllers_that_they_use() {
    let mut rig = rig(true);
    // Bank select's high byte and data entry's.
    rig.map(0, Source::any(Control::Cc(0)));
    rig.map(1, Source::any(Control::Cc(6)));
    assert_eq!(reassigned(&rig), [0, 6]);
    let sent = [
        cc(0, 3),
        on(0, 0, Midi1Message::ProgramChange { program: 5 }),
        cc(101, 0),
        cc(100, 0),
        cc(6, 12),
    ];
    let messages = |events: &EventList| -> Vec<ChannelMessage> {
        let voices = events.as_slice().iter();
        let voices = voices.filter_map(|event| ChannelVoice::decode(event.words));
        voices.map(|voice| voice.message).collect()
    };
    let mut events = upgraded(&mut rig.upgrade, &sent);
    let whole = messages(&events);
    assert!(matches!(
        whole[..],
        [
            ChannelMessage::ControlChange { controller: 0, .. },
            ChannelMessage::ProgramChange { program: 5, bank: Some(bank) },
            ChannelMessage::RegisteredController { bank: 0, index: 0, .. },
        ] if bank.msb == 3
    ));
    // Learn removes the bank select, whose bank the program change carries.
    rig.audio.process(&mut events);
    assert_eq!(messages(&events), whole[1..]);
}

#[test]
fn unmapping_each_target_that_is_returned_gives_every_controller_back() {
    let mut rig = rig(false);
    rig.map(0, Source::any(Control::Cc(64)));
    rig.map(1, Source::any(Control::Cc(7)));
    rig.learn.map(SUSTAIN, any(Control::Cc(4))).expect("legal");
    rig.learn.map(SOFT, any(Control::Nrpn(7))).expect("legal");
    assert_eq!(reassigned(&rig), [4, 7, 64, 67]);
    for (target, _) in with_targets(&rig) {
        rig.learn.unmap(target);
    }
    assert_eq!(reassigned(&rig), NONE);
    assert_eq!(rig.learn.played_by(SUSTAIN), Some(any(Control::Cc(64))));
}

#[test]
fn a_mapping_that_goes_reassigns_nothing_more() {
    let mut rig = rig(false);
    assert_eq!(reassigned(&rig), NONE);
    rig.map(0, Source::any(Control::Cc(7)));
    assert_eq!(reassigned(&rig), [7]);
    rig.map(0, Source::any(Control::Cc(11)));
    assert_eq!(reassigned(&rig), [11]);
    rig.learn.unmap(rig.ids[0]);
    assert_eq!(reassigned(&rig), NONE);
}

#[test]
fn notes_and_nrpns_are_no_control_changes_but_an_nrpn_displaces_a_pedal() {
    let mut rig = rig(false);
    rig.map(0, Source::any(Control::Note(7)));
    rig.map(1, Source::any(Control::Nrpn(300)));
    assert_eq!(reassigned(&rig), NONE);
    rig.learn
        .map(SUSTAIN, any(Control::Nrpn(7)))
        .expect("legal");
    assert_eq!(reassigned(&rig), [64]);
}

#[test]
fn a_learned_14_bit_pair_reassigns_the_byte_that_learn_bound() {
    let mut rig = rig(false);
    let arm = |rig: &mut Rig| {
        let armed = rig.learn.arm(rig.ids[0], Takes::CONTROLLER);
        armed.expect("a parameter");
    };
    // The volume's high byte (7), then its low byte (39).
    arm(&mut rig);
    rig.block(&[cc(7, 100), cc(39, 5)]);
    assert!(rig.learn.poll().is_some());
    assert_eq!(reassigned(&rig), [7]);
    // A fine move, which sends the low byte alone.
    arm(&mut rig);
    rig.block(&[cc(39, 6)]);
    assert!(rig.learn.poll().is_none(), "it waits for the high byte");
    rig.block(&[]);
    assert!(rig.learn.poll().is_some());
    assert_eq!(reassigned(&rig), [39]);
}

#[test]
fn a_remap_reassigns_the_controller_that_it_is_taught_and_its_own() {
    let mut rig = rig(false);
    rig.learn.map(SUSTAIN, any(Control::Cc(4))).expect("legal");
    assert_eq!(reassigned(&rig), [4, 64]);
    // On the channel that it listens to alone.
    let channel = Some(1);
    let source = Source {
        channel,
        ..Source::any(Control::Cc(4))
    };
    rig.learn.map(SUSTAIN, Mapping::new(source)).expect("legal");
    assert_eq!(reassigned(&rig), NONE);
    assert_eq!(reassigned_on(&rig, 0, 1), [4, 64]);
    // Two pedals swapped.
    rig.learn.map(SUSTAIN, any(Control::Cc(67))).expect("legal");
    rig.learn.map(SOFT, any(Control::Cc(64))).expect("legal");
    assert_eq!(reassigned(&rig), [64, 67]);
    rig.learn.reset(SUSTAIN);
    assert_eq!(reassigned(&rig), NONE);
}

#[test]
fn a_remap_taught_its_own_controller_reassigns_it_only_while_a_curve_changes_it() {
    let mut rig = rig(false);
    rig.learn.map(SUSTAIN, any(Control::Cc(64))).expect("legal");
    assert_eq!(reassigned(&rig), NONE);
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    assert_eq!(reassigned(&rig), [64]);
    // A curve that isn't reversed changes the values too.
    for (skew, low, high) in [(0.5, 0.0, 1.0), (1.0, 0.0, 0.5), (1.0, 0.5, 1.0)] {
        let mut mapping = any(Control::Cc(64));
        mapping.curve = Curve::new(skew, low, high).expect("a legal curve");
        rig.learn.map(SUSTAIN, mapping).expect("legal");
        assert_eq!(reassigned(&rig), [64], "{:?}", mapping.curve);
    }
}

#[test]
fn a_remap_s_own_controller_that_another_target_took_is_reassigned() {
    let mut rig = rig(true);
    rig.map(0, Source::any(Control::Cc(64)));
    assert_eq!(rig.learn.played_by(SUSTAIN), None);
    assert_eq!(reassigned(&rig), [64]);
}

#[test]
fn a_shared_controller_is_reassigned_by_a_mapping_and_not_as_a_remap_s_own() {
    let mut rig = rig(true);
    let mut shared = SharedControllers::new();
    shared.share(Group::FIRST, Channel::FIRST, [7, 64]);
    rig.learn.set_shared(&shared);
    rig.learn.map(SUSTAIN, any(Control::Cc(4))).expect("legal");
    assert_eq!(reassigned(&rig), [4], "64 still plays the sustain pedal");
    assert_eq!(reassigned_on(&rig, 0, 1), [4, 64], "where 64 isn't shared");
    rig.map(0, Source::any(Control::Cc(7)));
    assert_eq!(reassigned(&rig), [4, 7], "7 moves the parameter too");
}

/// The controllers that the test below teaches, plays and shares: the volume,
/// one that a user may teach a pedal, and the two pedals' own.
const PLAYED: [u8; 4] = [4, 7, 64, 67];

fn source() -> impl Strategy<Value = Source> {
    let control = prop_oneof![
        6 => prop::sample::select(PLAYED.to_vec()).prop_map(Control::Cc),
        1 => Just(Control::Nrpn(300)),
        1 => Just(Control::Note(64)),
    ];
    let field = || prop::option::of(0_u8..2);
    (control, field(), field()).prop_map(|(control, group, channel)| Source {
        control,
        group,
        channel,
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/reassigned.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// Whatever the user has taught and the plugin shares, a controller is
    /// reassigned on a channel exactly when its message there changes a
    /// parameter or doesn't reach the plugin as it came.
    #[test]
    fn the_reassigned_controllers_are_the_ones_that_the_audio_side_takes(
        taught in prop::collection::vec((0_usize..4, source(), prop::bool::ANY), 0..6),
        exclusive: bool,
        shared in prop::collection::vec(
            (0_u8..2, 0_u8..2, prop::sample::select(PLAYED.to_vec())),
            0..4,
        ),
    ) {
        let mut rig = rig(exclusive);
        let targets: [TargetId; 4] =
            [SUSTAIN.into(), SOFT.into(), rig.ids[0].into(), rig.ids[1].into()];
        for (target, source, reversed) in taught {
            let mut mapping = Mapping::new(source);
            if reversed {
                mapping.curve = mapping.curve.inverted();
            }
            // A remap refuses a note.
            let _ = rig.learn.map(targets[target], mapping);
        }
        let mut list = SharedControllers::new();
        for (group, channel, controller) in shared {
            list.share(Group::from_wire(group), Channel::from_wire(channel), [controller]);
        }
        rig.learn.set_shared(&list);

        for (group, channel) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let taken = PLAYED.into_iter().filter(|&controller| {
                for &id in &rig.ids {
                    rig.set.audio().host_write(id, 0.5);
                }
                let value = u32::MAX;
                let sent = midi2(group, channel, ChannelMessage::ControlChange { controller, value });
                let mut events = upgraded(&mut rig.upgrade, &[sent]);
                rig.audio.process(&mut events);
                events.as_slice() != [sent] || rig.value(0) != 0.5 || rig.value(1) != 0.5
            });
            let taken: Vec<u8> = taken.collect();
            prop_assert_eq!(reassigned_on(&rig, group, channel), taken);
        }
    }
}
