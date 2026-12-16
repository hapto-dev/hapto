//! Remaps: what a taught controller plays, what becomes of the remap's own
//! controller, which target a controller goes to when two want it, and what a
//! project saves of it. The model's test also shares some controllers with the
//! plugin.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hapto_learn::{
    CcReservation, Config, Control, Curve, Learn, LearnError, Learned, Mapping, NrpnReservation,
    Remap, SESSION_KEY, SharedControllers, Source, Takes, Target, TargetId,
};
use hapto_midi::{Channel, Group};
use hapto_params::{Declarer, FloatDecl, Kind, ParamDecl, ParamSet};
use hapto_session::Session;
use hapto_ump::scale::{unit_of_32, up_7_to_32, up_14_to_32};
use hapto_ump::{Attribute, ChannelMessage, Event, Midi1Message, Origin};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use serde_json::json;

use common::{Rig, cc, midi2, on, upgraded};

const SUSTAIN: Remap = Remap::new("sustain", 64);
const SOSTENUTO: Remap = Remap::new("sostenuto", 66);
const SOFT: Remap = Remap::new("soft", 67);
/// A footswitch that isn't one of a piano's pedals.
const LEGATO: Remap = Remap::new("legato", 68);

/// The config of a piano, whose three pedals are remaps.
fn piano() -> Config {
    let mut config = Config::default();
    config.remaps = vec![SUSTAIN, SOSTENUTO, SOFT];
    config
}

/// Returns a rig of two parameters at 0.5 with the piano's remaps.
fn rig() -> Rig {
    Rig::new(2, 0.5, piano())
}

/// The mapping of controller `number` on any group and channel.
fn any_cc(number: u8) -> Mapping {
    Mapping::new(Source::any(Control::Cc(number)))
}

/// The mapping of controller `number` on group 0 and `channel`.
fn on_channel(number: u8, channel: u8) -> Mapping {
    Mapping::new(Source {
        control: Control::Cc(number),
        group: Some(0),
        channel: Some(channel),
    })
}

/// A MIDI 1.0 controller on group 0 and `channel`.
fn cc_on(channel: u8, controller: u8, value: u8) -> Event {
    on(
        0,
        channel,
        Midi1Message::ControlChange { controller, value },
    )
}

/// A MIDI 2.0 controller on group 0, channel 0.
fn cc2(controller: u8, value: u32) -> Event {
    midi2(0, 0, ChannelMessage::ControlChange { controller, value })
}

/// A MIDI 1.0 note-on on group 0, channel 0.
fn note_on(note: u8) -> Event {
    on(
        0,
        0,
        Midi1Message::NoteOn {
            note,
            velocity: 100,
        },
    )
}

/// Runs `sent` through `rig` as one block, each message at the frame of its
/// place, and returns the packets that the plugin then reads.
fn read(rig: &mut Rig, sent: &[Event]) -> Vec<Event> {
    let mut events = upgraded(&mut rig.upgrade, sent);
    rig.audio.process(&mut events);
    events.as_slice().to_vec()
}

/// As [`read`], and returns the controller and 7-bit value of each message,
/// after its place in the block.
fn played(rig: &mut Rig, sent: &[Event]) -> Vec<(u32, u8, u8)> {
    let controller = |event: &Event| match event.channel_voice().map(|voice| voice.message) {
        Some(ChannelMessage::ControlChange { controller, value }) => {
            (event.offset, controller, (value >> 25) as u8)
        }
        other => panic!("a controller, not {other:?}"),
    };
    read(rig, sent).iter().map(controller).collect()
}

#[test]
fn until_one_is_taught_every_message_stays_as_it_is() {
    let mut rig = rig();
    rig.learn.map(rig.ids[0], any_cc(7)).expect("legal");
    let sent = [cc(64, 127), cc(4, 9), cc(7, 1), note_on(60), cc(66, 0)];
    let before = upgraded(&mut rig.upgrade, &sent);
    assert_eq!(read(&mut rig, &sent), before.as_slice());
}

#[test]
fn a_taught_controller_becomes_the_remap_s_own_at_full_resolution_in_its_place() {
    let mut rig = rig();
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    let full = 0x1234_5678;
    let sent = [
        cc(1, 2),
        midi2(
            3,
            9,
            ChannelMessage::ControlChange {
                controller: 4,
                value: full,
            },
        ),
        cc_on(5, 4, 90),
        note_on(60),
    ];
    let mut expected = upgraded(&mut rig.upgrade, &sent).as_slice().to_vec();
    // The controller's number alone changes: its frame, group, channel, value
    // and origin stay.
    for at in [1, 2] {
        expected[at].words[0] = expected[at].words[0] & !0xFF00 | 64 << 8;
    }
    assert_eq!(expected[1].words[1], full);
    assert_eq!(expected[2].words[1], up_7_to_32(90));
    assert_eq!(expected[2].origin, Origin::Midi1);
    assert_eq!(read(&mut rig, &sent), expected);
}

#[test]
fn a_taught_nrpn_plays_at_14_bits_or_at_7_from_a_sender_of_high_bytes_alone() {
    let mut rig = rig();
    let nrpn = Mapping::new(Source::any(Control::Nrpn(300)));
    rig.learn.map(SUSTAIN, nrpn).expect("legal");
    let values = |rig: &mut Rig, sent: &[Event]| -> Vec<(u32, u32)> {
        read(rig, sent)
            .iter()
            .map(|event| (event.words[0], event.words[1]))
            .collect()
    };
    let sustain = 0x40B0_4000;
    // The high byte alone waits for its low byte, as a parameter's does.
    let address = [cc(99, 2), cc(98, 44)];
    assert_eq!(values(&mut rig, &[address[0], address[1], cc(6, 100)]), []);
    let low = values(&mut rig, &[cc(38, 5)]);
    assert_eq!(low, [(sustain, up_14_to_32(100 << 7 | 5))]);
    // MIDI 2.0 sends the number as one message, with every bit.
    let message = ChannelMessage::AssignableController {
        bank: 2,
        index: 44,
        value: 0x0BAD_CAFE,
    };
    let sent = [midi2(0, 0, message)];
    assert_eq!(values(&mut rig, &sent), [(sustain, 0x0BAD_CAFE)]);

    // A coarse mapping reads the high byte as 7 bits, so it reaches the top.
    rig.learn.map(SUSTAIN, nrpn.as_coarse()).expect("legal");
    let sent = [address[0], address[1], cc(6, 127)];
    assert_eq!(values(&mut rig, &sent), [(sustain, u32::MAX)]);
    assert_eq!(values(&mut rig, &[cc(6, 0)]), [(sustain, 0)]);
    // A control change has no low byte that may come later.
    let origins =
        |events: Vec<Event>| -> Vec<Origin> { events.iter().map(|event| event.origin).collect() };
    assert_eq!(origins(read(&mut rig, &[cc(6, 64)])), [Origin::Midi1]);
}

#[test]
fn a_reversed_controller_plays_upside_down_to_both_ends() {
    let mut rig = rig();
    let mut reversed = any_cc(4);
    reversed.curve = reversed.curve.inverted();
    rig.learn.map(SUSTAIN, reversed).expect("legal");
    let sent = [cc(4, 0), cc(4, 127), cc(4, 64), cc(4, 30)];
    assert_eq!(
        played(&mut rig, &sent),
        [(0, 64, 127), (1, 64, 0), (2, 64, 64), (3, 64, 97)]
    );
    let values: Vec<u32> = read(&mut rig, &[cc2(4, 0), cc2(4, u32::MAX), cc2(4, 7)])
        .iter()
        .map(|event| event.words[1])
        .collect();
    assert_eq!(values, [u32::MAX, 0, u32::MAX - 7]);
}

#[test]
fn a_curve_changes_what_the_plugin_reads() {
    let mut rig = rig();
    let curve = Curve::new(1.0, 0.5, 1.0).expect("legal");
    rig.learn
        .map(SUSTAIN, any_cc(4).with_curve(curve))
        .expect("legal");
    let read = read(&mut rig, &[cc2(4, 0), cc2(4, u32::MAX)]);
    assert!((unit_of_32(read[0].words[1]) - 0.5).abs() < 1e-9);
    assert_eq!(read[1].words[1], u32::MAX);
}

#[test]
fn the_remap_s_own_controller_plays_nothing_where_the_taught_one_listens() {
    let mut rig = rig();
    let sent = [cc_on(0, 64, 127), cc_on(2, 64, 127), cc_on(2, 64, 0)];
    assert_eq!(played(&mut rig, &sent).len(), 3);

    // Taught on one channel, it's removed on that channel, at 0 as well.
    rig.learn.map(SUSTAIN, on_channel(4, 2)).expect("legal");
    assert_eq!(played(&mut rig, &sent), [(0, 64, 127)]);
    let pedals = [cc_on(2, 4, 127), cc_on(0, 4, 127)];
    assert_eq!(played(&mut rig, &pedals), [(0, 64, 127), (1, 4, 127)]);

    // Taught on any, it's removed everywhere.
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    assert_eq!(played(&mut rig, &sent), []);
    // The other pedals' controllers play them still.
    assert_eq!(played(&mut rig, &[cc(66, 1), cc(67, 2)]).len(), 2);

    rig.learn.unmap(SUSTAIN).expect("mapped");
    assert_eq!(played(&mut rig, &sent).len(), 3);
}

#[test]
fn two_remaps_can_swap_controllers() {
    let mut rig = rig();
    rig.learn.map(SUSTAIN, any_cc(66)).expect("legal");
    rig.learn.map(SOSTENUTO, any_cc(64)).expect("legal");
    let sent = [cc(64, 1), cc(66, 2), cc(67, 3)];
    assert_eq!(
        played(&mut rig, &sent),
        [(0, 66, 1), (1, 64, 2), (2, 67, 3)]
    );
    // Each one's own controller plays it alone, so one that gets its own back
    // gives the other its own back too.
    rig.learn.map(SUSTAIN, any_cc(64)).expect("legal");
    assert_eq!(rig.learn.mapping(SOSTENUTO), None);
    rig.learn.map(SOSTENUTO, any_cc(64)).expect("legal");
    assert_eq!(rig.learn.played_by(SUSTAIN), None);
    rig.learn.reset(SUSTAIN);
    assert!(rig.learn.is_empty());
}

/// A target written on the UI thread, which counts its bursts' ends.
struct Fader(Rc<Cell<u32>>);

impl Target for Fader {
    fn begin(&mut self) {}
    fn apply(&mut self, _normalized: f64) {}
    fn end(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[test]
fn a_remap_takes_its_controller_from_every_target_that_the_controller_drove() {
    let mut rig = rig();
    let [gain, pan] = [rig.ids[0], rig.ids[1]];
    let ends = Rc::new(Cell::new(0));
    let fader = Box::new(Fader(Rc::clone(&ends)));
    let fader = rig.learn.register("fader", fader).expect("free");
    let decl = FloatDecl::new("volume", "Volume", 0.0..=1.0, 0.5);
    let (volume, _) = Declarer::run_time_one(&rig.set, Box::new(|_| None), decl);
    rig.learn.map(gain, any_cc(4)).expect("legal");
    rig.learn.map(fader, on_channel(4, 0)).expect("legal");
    rig.learn.map(&volume, any_cc(4)).expect("legal");
    rig.learn.map(SOFT, any_cc(5)).expect("legal");
    // Another channel of the same controller, and another controller.
    rig.learn.map(pan, on_channel(4, 1)).expect("legal");
    rig.block(&[cc(4, 127)]);
    rig.learn.poll();

    let before = rig.learn.revision();
    rig.learn.map(SUSTAIN, on_channel(4, 0)).expect("legal");
    assert_eq!(rig.learn.revision(), before + 1, "published once");
    let left: Vec<TargetId> = rig.learn.mappings().map(|(target, _)| target).collect();
    assert_eq!(left, [pan.into(), SOFT.into(), SUSTAIN.into()]);
    // The burst that was open closes, once.
    rig.learn.poll();
    rig.learn.poll();
    assert_eq!(ends.get(), 1);

    rig.block(&[cc(4, 0)]);
    assert_eq!((rig.value(0), volume.get()), (1.0, 1.0), "they moved");
}

#[test]
fn a_target_that_registers_again_takes_no_controller_back_from_a_remap() {
    let mut rig = rig();
    let register = |rig: &mut Rig| {
        let fader = Box::new(Fader(Rc::default()));
        rig.learn.register("fader", fader).expect("free")
    };
    for (taught, kept) in [(4, false), (5, true)] {
        let fader = register(&mut rig);
        rig.learn.map(fader, any_cc(4)).expect("legal");
        assert!(rig.learn.detach(fader));
        rig.learn
            .map(SUSTAIN, on_channel(taught, 2))
            .expect("legal");
        let fader = register(&mut rig);
        let mapping = kept.then(|| any_cc(4));
        assert_eq!(rig.learn.mapping(fader), mapping.as_ref());
        let pedal = rig.learn.mapping(SUSTAIN);
        assert_eq!(pedal, Some(&on_channel(taught, 2)));
        rig.learn.unmap(fader);
        rig.learn.detach(fader);
    }
    // No target takes the key that a remap's mapping is saved under.
    let fader = Box::new(Fader(Rc::default()));
    let taken = rig.learn.register("remap/soft", fader);
    assert_eq!(taken, Err(LearnError::KeyTaken));
}

#[test]
fn a_target_takes_a_controller_from_the_remap_that_it_played() {
    let mut rig = rig();
    let gain = rig.ids[0];
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    rig.learn.map(SOFT, any_cc(5)).expect("legal");
    // Another remap takes it, then a parameter.
    rig.learn.map(SOFT, any_cc(4)).expect("legal");
    assert_eq!(rig.learn.mapping(SUSTAIN), None);
    rig.learn.map(gain, on_channel(4, 3)).expect("legal");
    assert_eq!(rig.learn.mapping(SOFT), None);

    // Both play their own controllers again, and 4 drives the gain alone.
    let sent = [cc_on(3, 4, 127), cc_on(3, 64, 1), cc_on(3, 67, 2)];
    assert_eq!(
        played(&mut rig, &sent),
        [(0, 4, 127), (1, 64, 1), (2, 67, 2)]
    );
    assert_eq!(rig.value(0), 1.0);

    // And the remap takes it back.
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    assert_eq!(rig.learn.mapping(gain), None);
    assert_eq!(played(&mut rig, &[cc(4, 0)]), [(0, 64, 0)]);
    assert_eq!(rig.value(0), 1.0);
}

/// The piano's config with learn exclusive.
fn exclusive() -> Config {
    let mut config = piano();
    config.exclusive = true;
    config
}

#[test]
fn a_remap_shares_its_own_controller_with_a_parameter_until_another_one_plays_it() {
    let mut rig = rig();
    let gain = rig.ids[0];
    let own = any_cc(64);
    assert_eq!(rig.learn.played_by(SUSTAIN), Some(own));
    rig.learn.map(gain, on_channel(64, 2)).expect("legal");
    assert_eq!(rig.learn.played_by(SUSTAIN), Some(own));
    let sent = [cc_on(2, 64, 0), cc_on(1, 64, 9), cc_on(2, 64, 127)];
    assert_eq!(played(&mut rig, &sent).len(), 3);
    assert_eq!(rig.value(0), 1.0);

    // Reversing the remap leaves the parameter its controller, and so does
    // giving the remap its own controller back.
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    assert_eq!(
        played(&mut rig, &sent),
        [(0, 64, 127), (1, 64, 118), (2, 64, 0)]
    );
    assert_eq!(rig.value(0), 1.0);
    rig.learn.map(gain, on_channel(64, 2)).expect("legal");
    let reversed = rig.learn.played_by(SUSTAIN).expect("its own");
    assert!(reversed.curve.is_inverted(), "not taken either way round");
    rig.learn.reset(SUSTAIN);
    assert_eq!(rig.learn.mapping(gain), Some(&on_channel(64, 2)));

    // Once the user teaches the remap another one, its own one drives the
    // parameter alone.
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    assert_eq!(rig.learn.mapping(gain), Some(&on_channel(64, 2)));
    assert_eq!(played(&mut rig, &[cc_on(2, 64, 127), cc_on(2, 64, 0)]), []);
    assert_eq!(rig.value(0), 0.0);
}

#[test]
fn an_exclusive_learn_keeps_a_remap_s_own_controller_for_the_parameter_that_learned_it() {
    let mut rig = Rig::new(2, 0.5, exclusive());
    let gain = rig.ids[0];
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    rig.learn.map(gain, on_channel(64, 2)).expect("legal");
    assert_eq!(rig.learn.mapping(SUSTAIN), None);
    assert_eq!(rig.learn.played_by(SUSTAIN), None);
    assert_eq!(rig.learn.played_by(SOFT), Some(any_cc(67)));
    // A pedal that comes up still reaches the plugin, in case it was down when
    // the user taught it.
    let sent = [cc_on(2, 64, 127), cc_on(1, 64, 9), cc_on(2, 64, 0)];
    assert_eq!(played(&mut rig, &sent), [(1, 64, 9), (2, 64, 0)]);
    // Once another controller plays the remap, the pedal no longer lifts it.
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    assert_eq!(played(&mut rig, &sent), []);
    assert_eq!(rig.learn.mapping(gain), Some(&on_channel(64, 2)));
}

#[test]
fn an_older_project_s_controller_drives_what_it_did_once_the_plugin_names_it_as_a_remap() {
    // The plugin reads the mod wheel as its vibrato, and a user's slider has
    // had it too since before the plugin named it.
    let vibrato = Remap::new("vibrato", 1);
    let project = json!({"schema": 1, "mappings": [
        {"target": "p0", "kind": "cc", "group": -1, "channel": -1, "number": 1},
    ]});
    for (exclusive, remaps) in [(false, 0), (false, 1), (true, 0), (true, 1)] {
        let mut config = Config::default();
        config.exclusive = exclusive;
        config.remaps = [vibrato][..remaps].to_vec();
        let mut rig = Rig::new(1, 0.5, config);
        rig.learn.restore(Some(&project)).expect("readable");
        let read = played(&mut rig, &[cc(1, 127)]);
        assert_eq!(read.len(), usize::from(!exclusive), "{exclusive} {remaps}");
        assert_eq!(rig.value(0), 1.0);
        // Forget takes nothing from the slider unless learn is exclusive.
        rig.learn.reset(vibrato);
        assert_eq!(rig.learn.is_empty(), exclusive && remaps == 1);
    }
}

#[test]
fn a_pedal_that_teaches_something_else_comes_up_in_the_plugin() {
    let down = [(0, 64, 127)];
    let up = [(0, 64, 0)];
    // A slider learns the pedal that plays the sustain.
    let mut sliding = rig();
    sliding.learn.map(SUSTAIN, on_channel(4, 0)).expect("legal");
    let gain = sliding.ids[0];
    sliding.learn.arm(gain, Takes::CONTROLLER).expect("known");
    assert_eq!(played(&mut sliding, &[cc(4, 127)]), []);
    sliding.learn.poll().expect("learned");
    assert_eq!(played(&mut sliding, &[cc(4, 0)]), [(0, 4, 0)]);

    // The sustain is reversed, so its pedal sends 0 as it goes down.
    let mut upside_down = rig();
    let learn = &mut upside_down.learn;
    learn.set_reversed(SUSTAIN, true).expect("a remap");
    for target in [SOFT, SUSTAIN] {
        let learn = &mut upside_down.learn;
        learn.arm(target, Takes::CONTROLLER).expect("a remap");
        assert_eq!(played(&mut upside_down, &[cc(64, 0)]), []);
        assert_eq!(played(&mut upside_down, &[cc(64, 127)]), up);
    }

    // The pedal is down before another remap learns its release.
    let mut held = rig();
    held.learn.map(SUSTAIN, on_channel(4, 0)).expect("legal");
    assert_eq!(played(&mut held, &[cc(4, 127)]), down);
    held.learn.arm(SOFT, Takes::CONTROLLER).expect("a remap");
    assert_eq!(played(&mut held, &[cc(4, 0)]), up);
}

#[test]
fn a_footswitch_that_is_no_piano_pedal_comes_up_in_the_plugin_too() {
    let legato = |exclusive: bool| {
        let mut config = Config::default();
        config.remaps = vec![LEGATO];
        config.exclusive = exclusive;
        Rig::new(2, 0.5, config)
    };
    // The switch that plays the remap is down when a slider is armed, and
    // comes up before the tick.
    let mut taught = legato(false);
    taught.learn.map(LEGATO, on_channel(5, 0)).expect("legal");
    assert_eq!(played(&mut taught, &[cc(5, 127)]), [(0, 68, 127)]);
    let gain = taught.ids[0];
    taught.learn.arm(gain, Takes::CONTROLLER).expect("known");
    assert_eq!(played(&mut taught, &[cc(5, 0)]), [(0, 68, 0)]);

    // The same on the remap's own controller, which an exclusive learn takes.
    let mut own = legato(true);
    assert_eq!(played(&mut own, &[cc(68, 127)]), [(0, 68, 127)]);
    let gain = own.ids[0];
    own.learn.arm(gain, Takes::CONTROLLER).expect("known");
    assert_eq!(played(&mut own, &[cc(68, 0)]), [(0, 68, 0)]);
}

#[test]
fn what_teaches_a_remap_is_removed_and_the_next_one_plays_it() {
    let mut rig = rig();
    // It takes no note, whatever it's armed with.
    let takes = Takes::CONTROLLER | Takes::NOTE;
    rig.learn.arm(SUSTAIN, takes).expect("a remap");
    let armed = Some((SUSTAIN.into(), Takes::CONTROLLER));
    assert_eq!(rig.learn.armed(), armed);
    let left = read(&mut rig, &[cc_on(2, 4, 127), note_on(60), cc_on(2, 4, 0)]);
    let places: Vec<u32> = left.iter().map(|event| event.offset).collect();
    assert_eq!(places, [1]);
    let mapping = on_channel(4, 2);
    let target = SUSTAIN.into();
    assert_eq!(rig.learn.poll(), Some(Learned::Mapped { target, mapping }));
    let sent = [cc_on(2, 4, 127), cc_on(2, 4, 0)];
    assert_eq!(played(&mut rig, &sent), [(0, 64, 127), (1, 64, 0)]);

    // What teaches a parameter stays, because learn isn't exclusive.
    rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
    assert_eq!(played(&mut rig, &[cc(9, 1)]), [(0, 9, 1)]);
    assert!(rig.learn.cancel());
    // A pedal that comes up reaches the plugin as it teaches a remap, so one
    // that was down doesn't stay down.
    rig.learn.arm(SOFT, Takes::CONTROLLER).expect("a remap");
    let sent = [cc(66, 127), cc(66, 0)];
    assert_eq!(played(&mut rig, &sent), [(1, 66, 0)]);
}

#[test]
fn a_remap_learns_any_remap_s_controller_however_it_s_reserved_and_no_other_reserved_one() {
    let mut config = piano();
    let reserve = |first, last| CcReservation::new(None, None, first, last).expect("legal");
    config.reserved_ccs = vec![reserve(64, 67), reserve(11, 11)];
    config.reserved_nrpns = vec![NrpnReservation::new(None, None, 300, 300).expect("legal")];
    let mut rig = Rig::new(1, 0.5, config);
    let nrpn = [cc(99, 2), cc(98, 44), cc(6, 1), cc(38, 1)];

    rig.learn.arm(SUSTAIN, Takes::CONTROLLER).expect("a remap");
    rig.block(&[cc(65, 1), cc(11, 1), cc(123, 1)]);
    rig.block(&nrpn);
    assert_eq!(
        rig.learn.poll(),
        None,
        "reserved, and a channel mode message"
    );
    rig.block(&[cc(67, 127)]);
    let mapping = on_channel(67, 0);
    let target = SUSTAIN.into();
    assert_eq!(rig.learn.poll(), Some(Learned::Mapped { target, mapping }));

    // A parameter learns none of them.
    rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
    rig.block(&[cc(64, 1), cc(66, 1), cc(67, 1)]);
    assert_eq!(rig.learn.poll(), None);
}

#[test]
fn an_exclusive_learn_still_lets_a_remap_play() {
    let mut rig = Rig::new(2, 0.5, exclusive());
    rig.learn.map(rig.ids[0], any_cc(7)).expect("legal");
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    let sent = [cc(4, 1), cc(7, 2), cc(8, 3)];
    assert_eq!(played(&mut rig, &sent), [(0, 64, 1), (2, 8, 3)]);
    // While a parameter is armed, what teaches it plays no remap.
    rig.learn.arm(rig.ids[1], Takes::CONTROLLER).expect("known");
    assert_eq!(played(&mut rig, &sent), []);
}

#[test]
fn a_reversed_remap_stays_reversed_on_another_controller_until_it_is_reset() {
    let mut rig = rig();
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    let mut reversed = any_cc(64);
    reversed.curve = reversed.curve.inverted();
    assert_eq!(rig.learn.played_by(SUSTAIN), Some(reversed));
    assert_eq!(played(&mut rig, &[cc(64, 0)]), [(0, 64, 127)]);

    rig.learn.arm(SUSTAIN, Takes::CONTROLLER).expect("a remap");
    // Reversing it leaves it armed.
    rig.learn.set_reversed(SUSTAIN, false).expect("a remap");
    assert!(rig.learn.is_empty(), "its own controller, as before");
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    rig.block(&[cc(4, 9)]);
    assert!(rig.learn.poll().is_some());
    assert_eq!(played(&mut rig, &[cc(4, 0)]), [(0, 64, 127)]);

    rig.learn.reset(SUSTAIN);
    assert_eq!(rig.learn.played_by(SUSTAIN), Some(any_cc(64)));
    assert_eq!(played(&mut rig, &[cc(4, 0), cc(64, 0)]).len(), 2);

    // A parameter's curve goes with the controller that it was for.
    let gain = rig.ids[0];
    rig.learn.map(gain, reversed).expect("legal");
    rig.learn
        .arm(gain, Takes::CONTROLLER)
        .expect("a target here");
    rig.block(&[cc(5, 9)]);
    rig.learn.poll();
    assert_eq!(rig.learn.mapping(gain), Some(&on_channel(5, 0)));
    rig.learn.unmap(gain);

    // A curve of the plugin's own keeps the rest of its shape.
    let curve = Curve::new(2.0, 0.25, 1.0).expect("legal");
    rig.learn
        .map(SUSTAIN, any_cc(4).with_curve(curve))
        .expect("legal");
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    let now = rig.learn.played_by(SUSTAIN).map(|mapping| mapping.curve);
    assert_eq!(now, Some(curve.inverted()));
    rig.learn.set_reversed(SUSTAIN, false).expect("a remap");
    let now = rig.learn.played_by(SUSTAIN).map(|mapping| mapping.curve);
    assert_eq!(now, Some(curve));
    rig.learn.arm(SUSTAIN, Takes::CONTROLLER).expect("a remap");
    rig.block(&[cc(5, 9)]);
    rig.learn.poll();
    let taught = on_channel(5, 0).with_curve(curve);
    assert_eq!(rig.learn.mapping(SUSTAIN), Some(&taught));
}

#[test]
fn a_remap_that_nothing_plays_is_not_reversed_and_a_reset_takes_its_controller_back() {
    let mut rig = Rig::new(2, 0.5, exclusive());
    let gain = rig.ids[0];
    rig.learn.map(gain, on_channel(64, 0)).expect("legal");
    rig.learn.map(SOFT, on_channel(64, 1)).expect("legal");
    rig.learn.set_reversed(SUSTAIN, true).expect("a remap");
    assert_eq!(rig.learn.len(), 2, "nothing to reverse");

    let before = rig.learn.revision();
    rig.learn.arm(SUSTAIN, Takes::CONTROLLER).expect("a remap");
    rig.learn.reset(SUSTAIN);
    assert!(rig.learn.is_empty(), "taken from both");
    assert_eq!(rig.learn.armed(), None);
    assert_eq!(rig.learn.revision(), before + 1);
    // One that its own controller plays has nothing to reset.
    rig.learn.reset(SUSTAIN);
    assert_eq!(rig.learn.revision(), before + 1);
}

#[test]
fn a_bad_mapping_of_a_remap_is_refused_and_changes_nothing() {
    let mut config = piano();
    config.max_mappings = 1;
    let mut rig = Rig::new(2, 0.5, config);
    let note = Source::any(Control::Note(60));
    let gain = rig.ids[0];
    rig.learn.map(gain, Mapping::new(note)).expect("legal");
    let refused = rig.learn.map(SUSTAIN, Mapping::new(note));
    assert_eq!(refused, Err(LearnError::Blocked(note)));
    assert!(rig.learn.unmap(gain).is_some(), "it keeps its note");
    let other = Remap::new("other", 64);
    let unknown = LearnError::UnknownTarget(other.into());
    assert_eq!(rig.learn.map(other, any_cc(4)), Err(unknown));
    assert_eq!(rig.learn.arm(other, Takes::CONTROLLER), Err(unknown));
    assert_eq!(rig.learn.set_reversed(other, true), Err(unknown));
    assert_eq!(rig.learn.played_by(other), None);
    rig.learn.reset(other);
    assert!(rig.learn.is_empty());
    assert!(rig.learn.is_target(SUSTAIN) && !rig.learn.is_target(other));
    assert_eq!(rig.learn.key(SUSTAIN), Some("sustain"));
    assert_eq!(rig.learn.key(other), None);

    // A full table still takes a controller over from what it drove.
    rig.learn.map(rig.ids[0], any_cc(4)).expect("room for one");
    assert_eq!(rig.learn.map(SUSTAIN, any_cc(5)), Err(LearnError::Full));
    assert_eq!(rig.learn.set_reversed(SUSTAIN, true), Err(LearnError::Full));
    assert_eq!(rig.learn.map(SUSTAIN, any_cc(4)), Ok(None));
    assert_eq!(rig.learn.len(), 1);
}

#[test]
#[should_panic(expected = "two remaps have the key \"sustain\"")]
fn two_remaps_of_one_key_are_refused() {
    let mut config = Config::default();
    config.remaps = vec![SUSTAIN, Remap::new("sustain", 4)];
    Rig::new(0, 0.5, config);
}

#[test]
#[should_panic(expected = "have controller 64")]
fn two_remaps_of_one_controller_are_refused() {
    let mut config = Config::default();
    config.remaps = vec![SUSTAIN, Remap::new("damper", 64)];
    Rig::new(0, 0.5, config);
}

#[test]
fn a_remap_plays_no_parameter_number_s_controller_and_no_channel_mode_message() {
    for controller in [95, 102, 119] {
        assert_eq!(Remap::new("a", controller).controller(), controller);
    }
    for controller in [96, 101, 120, 127, 128, 255] {
        let made = std::panic::catch_unwind(|| Remap::new("a", controller));
        assert!(made.is_err(), "{controller}");
    }
    assert!(std::panic::catch_unwind(|| Remap::new("", 64)).is_err());
}

/// A set with a parameter that has a remap's key, and learn over it with the
/// piano's remaps or with none.
fn saving(remaps: bool) -> (std::sync::Arc<ParamSet>, Learn) {
    let decl = ParamDecl::new("soft", "Soft", Kind::continuous(0.0, 1.0, 0.0, None), 0.5);
    let set = ParamSet::from_decls([decl]).expect("valid");
    let config = if remaps { piano() } else { Config::default() };
    let (learn, _) = Learn::new(&set, config);
    (set, learn)
}

#[test]
fn a_remap_is_saved_under_a_key_of_its_own_and_loads_again() {
    let (set, mut learn) = saving(true);
    let param = set.id("soft").expect("declared");
    learn.map(param, any_cc(20)).expect("legal");
    let mut reversed = on_channel(4, 2);
    reversed.curve = reversed.curve.inverted();
    learn.map(SOFT, reversed).expect("legal");
    let saved = learn.save();
    let targets: Vec<_> = saved["mappings"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry["target"].as_str().expect("a key"))
        .collect();
    // A parameter and a remap may have one key.
    assert_eq!(targets, ["remap/soft", "soft"]);
    assert_eq!(saved["schema"], 1);

    let (_, mut loaded) = saving(true);
    loaded.restore(Some(&saved)).expect("readable");
    assert_eq!(loaded.mapping(SOFT), Some(&reversed));
    assert_eq!(loaded.mapping(param), Some(&any_cc(20)));
    assert_eq!(loaded.save(), saved);

    // A build with no remaps keeps the entry and gives it to nothing.
    let (_, mut older) = saving(false);
    older.restore(Some(&saved)).expect("readable");
    assert_eq!(older.len(), 1);
    assert_eq!(older.mapping(param), Some(&any_cc(20)));
    assert_eq!(older.save(), saved);
    // So does one whose remap has gone.
    let gone = json!({"schema": 1, "mappings": [
        {"target": "remap/una_corda", "kind": "cc", "group": -1, "channel": -1, "number": 4},
    ]});
    loaded.restore(Some(&gone)).expect("readable");
    assert!(loaded.is_empty());
    let saved = loaded.save();
    assert_eq!(saved["mappings"], gone["mappings"]);
    // And a project from before the remaps loads with each on its own.
    loaded.restore(None).expect("readable");
    assert_eq!(loaded.played_by(SOFT), Some(any_cc(67)));
}

#[test]
fn a_saved_entry_that_a_remap_can_t_have_is_dropped_and_the_last_of_two_lands() {
    let entry = |kind: &str, number: u8| {
        json!({
            "target": "remap/soft", "kind": kind, "group": -1, "channel": -1, "number": number,
        })
    };
    for (entries, left) in [
        (vec![entry("note", 60)], None),
        (vec![entry("cc", 99)], None),
        (vec![entry("cc", 5), entry("cc", 4)], Some(4)),
        (vec![entry("cc", 4), entry("cc", 5)], Some(5)),
    ] {
        let (_, mut learn) = saving(true);
        let section = json!({"schema": 1, "mappings": entries});
        learn.restore(Some(&section)).expect("readable");
        assert_eq!(learn.mapping(SOFT), left.map(any_cc).as_ref());
    }
}

#[test]
fn a_remap_reversed_or_reset_reaches_the_session_at_its_next_tick() {
    let (set, learn) = saving(true);
    let session = Session::new(&set);
    let ui = session.take_ui().expect("the first UI handle");
    let learn = Rc::new(RefCell::new(learn));
    Learn::attach(&learn, &ui).expect("free");
    let saved = || {
        ui.tick();
        let saved = session.save().expect("a section");
        saved[SESSION_KEY]["mappings"].clone()
    };
    learn
        .borrow_mut()
        .set_reversed(SOFT, true)
        .expect("a remap");
    assert_eq!(saved()[0]["target"], "remap/soft");
    assert_eq!(saved()[0]["curve"]["invert"], true);
    learn.borrow_mut().reset(SOFT);
    assert_eq!(saved(), json!([]));
}

#[test]
fn a_project_whose_entries_clash_loads_the_same_whatever_their_order() {
    let entry = |target: &str, number: u8, channel: i8| {
        json!({
            "target": target, "kind": "cc", "group": -1, "channel": channel, "number": number,
        })
    };
    let entries = [
        entry("soft", 4, -1),
        entry("remap/sustain", 4, 2),
        entry("remap/soft", 4, 2),
    ];
    for order in [
        [0, 1, 2],
        [2, 1, 0],
        [1, 0, 2],
        [0, 2, 1],
        [1, 2, 0],
        [2, 0, 1],
    ] {
        let (_, mut learn) = saving(true);
        let mappings = order.map(|at| entries[at].clone());
        let section = json!({"schema": 1, "mappings": mappings});
        learn.restore(Some(&section)).expect("readable");
        // The remaps win, and the last of them by its key.
        let left: Vec<TargetId> = learn.mappings().map(|(target, _)| target).collect();
        assert_eq!(left, [SUSTAIN.into()], "{order:?}");
    }
}

/// A source of one of a few controllers, so that mappings and messages meet
/// often.
fn source() -> impl Strategy<Value = Source> {
    let control = prop_oneof![
        prop::sample::select(vec![4_u8, 5, 64, 67, 68]).prop_map(Control::Cc),
        Just(Control::Nrpn(300)),
    ];
    let field = || prop::option::of(0_u8..2);
    (control, field(), field()).prop_map(|(control, group, channel)| Source {
        control,
        group,
        channel,
    })
}

/// A message, in MIDI 1.0 or MIDI 2.0.
fn message() -> impl Strategy<Value = Event> {
    let controller = || prop::sample::select(vec![4_u8, 5, 64, 66, 67, 68, 123]);
    let value = || prop::sample::select(vec![0_u32, 1, 0x1234_5678, u32::MAX]);
    let voice = prop_oneof![
        (controller(), value())
            .prop_map(|(controller, value)| ChannelMessage::ControlChange { controller, value }),
        value().prop_map(|value| ChannelMessage::AssignableController {
            bank: 2,
            index: 44,
            value,
        }),
        Just(ChannelMessage::NoteOn {
            note: 4,
            velocity: 1,
            attribute: Attribute::NONE,
        }),
    ];
    let midi1 = (controller(), 0_u8..128)
        .prop_map(|(controller, value)| Midi1Message::ControlChange { controller, value });
    prop_oneof![
        (0_u8..2, 0_u8..2, voice).prop_map(|(group, channel, voice)| midi2(group, channel, voice)),
        (0_u8..2, 0_u8..2, midi1).prop_map(|(group, channel, sent)| on(group, channel, sent)),
        Just(Event::new(0, [0x3016_7E7F, 0x0D70_0201, 0, 0])),
    ]
}

/// The model's targets: the remaps, then two parameters.
const REMAPS: [Remap; 4] = [SUSTAIN, SOSTENUTO, SOFT, LEGATO];

/// How many targets the model has.
const TARGETS: usize = REMAPS.len() + 2;

/// The config of the model's plugin.
fn modelled(exclusive: bool) -> Config {
    let mut config = Config::default();
    config.remaps = REMAPS.to_vec();
    config.exclusive = exclusive;
    config
}

/// One mapping of the model: a target's place, its source and whether it's
/// reversed.
type Taught = (usize, Source, bool);

/// The mappings after `taught` is mapped to what `mappings` hold: the target's
/// own goes, and so does each that could hear one of its messages, where the
/// two are remaps, or where one is a remap whose own controller can't drive
/// another target too.
fn teach(mappings: &mut Vec<Taught>, taught: Taught, exclusive: bool) {
    let (target, source, _) = taught;
    // Whether `source`'s controller may drive the target and one of another
    // kind too.
    let doubles = |target: usize| match REMAPS.get(target) {
        Some(remap) => !exclusive && source.control == Control::Cc(remap.controller()),
        None => true,
    };
    let is_remap = |target: usize| target < REMAPS.len();
    let could_meet = |a: Option<u8>, b: Option<u8>| a.is_none() || b.is_none() || a == b;
    mappings.retain(|(other, theirs, _)| {
        let meet = source.control == theirs.control
            && could_meet(source.group, theirs.group)
            && could_meet(source.channel, theirs.channel);
        let both = is_remap(target) && is_remap(*other);
        let doubled = !both && doubles(target) && doubles(*other);
        *other != target && (!meet || doubled)
    });
    mappings.push(taught);
}

/// A controller that the model's plugin shares: its group, channel and number.
type Shared = (u8, u8, u8);

/// What the plugin reads in place of `event`, which the upgrade has read:
/// nothing where learn removes it, and two messages where it's shared and
/// plays a remap on another controller.
fn model(
    event: &Event,
    mappings: &[Taught],
    armed: Option<usize>,
    exclusive: bool,
    shared: &[Shared],
) -> Vec<Event> {
    let Some(voice) = event.channel_voice() else {
        return vec![*event];
    };
    let control = match voice.message {
        ChannelMessage::ControlChange { controller, .. } => Control::Cc(controller),
        ChannelMessage::AssignableController { bank, index, .. } => {
            Control::Nrpn(u16::from(bank) * 128 + u16::from(index))
        }
        _ => return vec![*event],
    };
    let is_shared = matches!(control, Control::Cc(number)
        if shared.contains(&(voice.group, voice.channel, number)));
    let hears = |source: &Source, control: Control| {
        source.control == control
            && source.group.is_none_or(|group| group == voice.group)
            && source
                .channel
                .is_none_or(|channel| channel == voice.channel)
    };
    let heard = |remaps: bool| {
        mappings.iter().find(|(target, source, _)| {
            (*target < REMAPS.len()) == remaps && hears(source, control)
        })
    };
    let plays = heard(true);
    // The remap that the message's controller is the own controller of.
    let own = REMAPS
        .iter()
        .position(|remap| control == Control::Cc(remap.controller()));
    if let (None, Some(own)) = (plays, own) {
        let elsewhere = mappings.iter().any(|(target, source, _)| {
            let here = Source { control, ..*source };
            *target == own && hears(&here, control)
        });
        if elsewhere {
            return if is_shared { vec![*event] } else { Vec::new() };
        }
    }
    let plugin_reads = plays.map_or(*event, |taught| rewritten(event, *taught));
    // Learn uses what moves a target that it drives, and what it takes for the
    // armed one. The plugin doesn't get either if learn is exclusive, and
    // doesn't get what learn takes if a remap is armed or loses its pedal.
    let moves = heard(false).is_some();
    let taken = armed.is_some() && !matches!(control, Control::Cc(120..=127));
    let hidden = exclusive && (moves || taken)
        || taken && (plays.is_some() || armed.is_some_and(|target| target < REMAPS.len()));
    let reads = (!hidden || is_up(&plugin_reads)).then_some(plugin_reads);
    // A shared controller reaches the plugin as itself, and then as the remap
    // that it plays. A remap's own reaches it once, as the remap plays it, even
    // while learn takes it.
    let own = plays.is_some_and(|taught| control == Control::Cc(REMAPS[taught.0].controller()));
    if is_shared && own {
        return vec![plugin_reads];
    }
    if !is_shared {
        return reads.into_iter().collect();
    }
    let copy = reads.filter(|_| plays.is_some());
    std::iter::once(*event).chain(copy).collect()
}

/// The list that shares each of `shared`.
fn sharing(shared: &[Shared]) -> SharedControllers {
    let mut list = SharedControllers::new();
    for &(group, channel, controller) in shared {
        list.share(
            Group::from_wire(group),
            Channel::from_wire(channel),
            [controller],
        );
    }
    list
}

/// Whether the plugin reads `event` as a footswitch coming up.
fn is_up(event: &Event) -> bool {
    match event.channel_voice().map(|voice| voice.message) {
        Some(ChannelMessage::ControlChange { controller, value }) => {
            let footswitch = (64..=69).contains(&controller);
            let midi1 = event.origin != Origin::Midi2;
            footswitch && (value == 0 || midi1 && value >> 25 == 0)
        }
        _ => false,
    }
}

/// `event`, a controller that plays the remap that `taught` maps, as the
/// remap's own controller.
fn rewritten(event: &Event, taught: Taught) -> Event {
    let (target, _, reversed) = taught;
    let voice = event.channel_voice().expect("a channel voice message");
    let (ChannelMessage::ControlChange { value, .. }
    | ChannelMessage::AssignableController { value, .. }) = voice.message
    else {
        panic!("a controller, not {voice:?}");
    };
    let value = match (reversed, event.origin) {
        (false, _) => value,
        (true, Origin::Midi2) => u32::MAX - value,
        (true, _) => {
            // MIDI 1.0's centre, 64, stays at the centre.
            let seven = f64::from(value >> 25);
            let unit = if seven <= 64.0 {
                seven / 128.0
            } else {
                0.5 + (seven - 64.0) / 126.0
            };
            ((1.0 - unit) * f64::from(u32::MAX)).round() as u32
        }
    };
    let controller = REMAPS[target].controller();
    let played = midi2(
        voice.group,
        voice.channel,
        ChannelMessage::ControlChange { controller, value },
    );
    Event {
        offset: event.offset,
        origin: event.origin,
        ..played
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/remaps.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// Whatever was taught and in whatever order, and whatever the plugin
    /// shares, the mappings are the model's, the plugin reads what the model
    /// says, and no parameter moves but one whose mapping heard a message.
    #[test]
    fn the_plugin_reads_what_a_model_says(
        taught in prop::collection::vec((0..TARGETS, source(), prop::bool::ANY), 0..8),
        armed in prop::option::of(0..TARGETS),
        exclusive: bool,
        shared in prop::collection::vec(
            (0_u8..2, 0_u8..2, prop::sample::select(vec![4_u8, 5, 64, 66, 67, 68, 123])),
            0..4,
        ),
        sent in prop::collection::vec(message(), 0..24),
    ) {
        let mut rig = Rig::new(2, 0.25, modelled(exclusive));
        let params = [rig.ids[0], rig.ids[1]];
        let target = |place: usize| -> TargetId {
            match REMAPS.get(place) {
                Some(&remap) => remap.into(),
                None => params[place - REMAPS.len()].into(),
            }
        };
        let mut mappings = Vec::new();
        for (place, source, reversed) in taught {
            let mut mapping = Mapping::new(source);
            if reversed {
                mapping.curve = mapping.curve.inverted();
            }
            rig.learn.map(target(place), mapping).expect("legal");
            teach(&mut mappings, (place, source, reversed), exclusive);
        }
        for place in 0..TARGETS {
            let expected = mappings.iter().find(|taught| taught.0 == place);
            let now = rig.learn.mapping(target(place));
            prop_assert_eq!(now.map(|mapping| mapping.source), expected.map(|taught| taught.1));
        }
        if let Some(place) = armed {
            rig.learn.arm(target(place), Takes::CONTROLLER).expect("known");
        }
        rig.learn.set_shared(&sharing(&shared));
        let before = upgraded(&mut rig.upgrade, &sent);
        let expected: Vec<Event> = before
            .as_slice()
            .iter()
            .flat_map(|event| model(event, &mappings, armed, exclusive, &shared))
            .collect();
        prop_assert_eq!(read(&mut rig, &sent), expected);
        for (index, place) in [(0, REMAPS.len()), (1, REMAPS.len() + 1)] {
            if !mappings.iter().any(|taught| taught.0 == place) {
                prop_assert_eq!(rig.value(index), 0.25);
            }
        }
    }
}

/// The foot pedals of the test below, by controller: the plugin's own four,
/// and two that a user may teach it.
const PEDALS: [u8; 6] = [4, 5, 64, 66, 67, 68];

/// One thing that a user does, with a pedal's or a target's place in its list.
#[derive(Debug, Clone, Copy)]
enum Act {
    Press(usize),
    LetGo,
    Arm(usize),
    Cancel,
    /// The plugin's tick, at which what armed learn took is mapped.
    Tick,
    Forget(usize),
}

fn act() -> impl Strategy<Value = Act> {
    prop_oneof![
        3 => (0..PEDALS.len()).prop_map(Act::Press),
        3 => Just(Act::LetGo),
        3 => (0..TARGETS).prop_map(Act::Arm),
        1 => Just(Act::Cancel),
        3 => Just(Act::Tick),
        1 => (0..TARGETS).prop_map(Act::Forget),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/remaps.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// Whatever pedals a user teaches to whatever targets, pressed before or
    /// after learn is armed and let go before or after the tick that maps
    /// them, no pedal is down in the plugin once every foot pedal is up. The
    /// user presses one pedal at a time, reverses the remap that a pedal plays
    /// if the pedal sends its highest value while it's up, and forgets a
    /// controller only while every pedal is up.
    #[test]
    fn no_pedal_stays_down_in_the_plugin(
        taught: [Option<usize>; 4],
        acts in prop::collection::vec(act(), 0..40),
        upside_down: [bool; 6],
        exclusive: bool,
        reserved: bool,
    ) {
        let mut config = modelled(exclusive);
        if reserved {
            let pedals = CcReservation::new(None, None, 64, 67).expect("legal");
            config.reserved_ccs = vec![pedals];
        }
        let mut rig = Rig::new(2, 0.5, config);
        let params = [rig.ids[0], rig.ids[1]];
        let target = |place: usize| -> TargetId {
            match REMAPS.get(place) {
                Some(&remap) => remap.into(),
                None => params[place - REMAPS.len()].into(),
            }
        };
        for (remap, pedal) in REMAPS.into_iter().zip(taught) {
            if let Some(pedal) = pedal {
                let pedal = on_channel(PEDALS[pedal % PEDALS.len()], 0);
                rig.learn.map(remap, pedal).expect("legal");
            }
        }
        // What the plugin last read of each of its pedals.
        let mut read_last = [0_u8; 128];
        let mut held = None;
        for act in acts.into_iter().chain([Act::LetGo]) {
            let moved = match act {
                Act::Press(pedal) if held.is_none() => {
                    held = Some(pedal);
                    Some((pedal, true))
                }
                Act::LetGo => held.take().map(|pedal| (pedal, false)),
                Act::Arm(place) => {
                    rig.learn.arm(target(place), Takes::CONTROLLER).expect("known");
                    None
                }
                Act::Cancel => {
                    rig.learn.cancel();
                    None
                }
                Act::Tick => {
                    rig.learn.poll();
                    None
                }
                Act::Forget(place) if held.is_none() => {
                    match REMAPS.get(place) {
                        Some(&remap) => rig.learn.reset(remap),
                        None => drop(rig.learn.unmap(target(place))),
                    }
                    None
                }
                Act::Press(_) | Act::Forget(_) => None,
            };
            if let Some((pedal, down)) = moved {
                let value = if down != upside_down[pedal] { 127 } else { 0 };
                for (_, controller, value) in played(&mut rig, &[cc(PEDALS[pedal], value)]) {
                    read_last[usize::from(controller)] = value;
                }
            }
            for remap in REMAPS {
                let played = rig.learn.played_by(remap).map(|mapping| mapping.source.control);
                let pedal = PEDALS.iter().position(|&pedal| played == Some(Control::Cc(pedal)));
                if let Some(pedal) = pedal {
                    rig.learn.set_reversed(remap, upside_down[pedal]).expect("a remap");
                }
            }
            for remap in REMAPS.iter().filter(|_| held.is_none()) {
                prop_assert_eq!(read_last[usize::from(remap.controller())], 0, "{:?}", remap);
            }
        }
    }
}
