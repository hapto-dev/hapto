//! An exclusive learn, which removes the messages that it uses from the block:
//! what it removes, what it leaves, and when a message reaches the plugin
//! again.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use hapto_learn::{
    CcReservation, Config, Control, Learned, Mapping, NrpnReservation, Source, Takes, Target,
};
use hapto_params::{Declarer, FloatDecl};
use hapto_ump::{Attribute, ChannelMessage, Event, EventList, Midi1Message};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

use common::{Rig, cc, midi2, on, upgraded};

/// What [`read`] returns when learn removed every message.
const NONE: [u32; 0] = [];

/// The config of an exclusive learn.
fn exclusive() -> Config {
    let mut config = Config::default();
    config.exclusive = true;
    config
}

/// Returns a rig of `count` parameters at 0.5 whose learn is exclusive.
fn rig(count: usize) -> Rig {
    Rig::new(count, 0.5, exclusive())
}

/// Runs `sent` through `rig` as one block and returns the places in it of the
/// messages that the plugin then reads.
fn read(rig: &mut Rig, sent: &[Event]) -> Vec<u32> {
    // Each message is at the frame of its place.
    let mut events = upgraded(&mut rig.upgrade, sent);
    rig.audio.process(&mut events);
    events.as_slice().iter().map(|event| event.offset).collect()
}

/// A MIDI 1.0 controller on group 0 and `channel`.
fn cc_on(channel: u8, controller: u8, value: u8) -> Event {
    on(
        0,
        channel,
        Midi1Message::ControlChange { controller, value },
    )
}

/// A MIDI 1.0 note-on on group 0, channel 0.
fn note_on(note: u8, velocity: u8) -> Event {
    on(0, 0, Midi1Message::NoteOn { note, velocity })
}

/// A MIDI 1.0 note-off on group 0, channel 0.
fn note_off(note: u8) -> Event {
    on(0, 0, Midi1Message::NoteOff { note, velocity: 0 })
}

/// A MIDI 2.0 controller on group 0, channel 0.
fn cc2(controller: u8, value: u32) -> Event {
    midi2(0, 0, ChannelMessage::ControlChange { controller, value })
}

/// The source of `control` on one group and channel.
fn exact(control: Control, group: u8, channel: u8) -> Source {
    Source {
        control,
        group: Some(group),
        channel: Some(channel),
    }
}

#[test]
fn a_mapped_control_change_is_removed_once_it_has_moved_its_target() {
    let mut rig = rig(1);
    rig.map(0, Source::any(Control::Cc(7)));
    assert_eq!(read(&mut rig, &[cc(7, 127), cc(8, 127)]), [1]);
    assert_eq!(rig.value(0), 1.0);
    assert_eq!(read(&mut rig, &[cc2(8, 0), cc2(7, 0)]), [0], "MIDI 2.0's");
    assert_eq!(rig.value(0), 0.0);
}

#[test]
fn a_mapped_nrpn_is_removed_with_both_bytes_of_its_value() {
    let mut rig = rig(1);
    rig.map(0, Source::any(Control::Nrpn(300)));
    let [high, low] = [cc(99, 2), cc(98, 44)];
    // The upgrade makes one message of each byte of the value. The fine
    // mapping writes nothing at the first, which is removed all the same.
    let sent = [high, low, cc(6, 127)];
    assert_eq!(read(&mut rig, &sent), NONE);
    assert_eq!(rig.value(0), 0.5);
    assert_eq!(read(&mut rig, &[cc(38, 127), cc(7, 1)]), [1]);
    assert_eq!(rig.value(0), 1.0);

    // NRPN 301 and an RPN stay.
    let other = [cc(98, 45), cc(6, 1), cc(101, 0), cc(100, 0), cc(6, 2)];
    assert_eq!(read(&mut rig, &other), [1, 4]);

    // MIDI 2.0 sends NRPN 300 as one assignable controller.
    let message = ChannelMessage::AssignableController {
        bank: 2,
        index: 44,
        value: 0,
    };
    assert_eq!(read(&mut rig, &[midi2(0, 0, message)]), NONE);
    assert_eq!(rig.value(0), 0.0);
}

#[test]
fn a_mapped_note_s_note_on_is_removed_and_its_note_off_stays() {
    let mut rig = rig(1);
    // The user holds the key as it's mapped, so its note-off has to arrive.
    assert_eq!(read(&mut rig, &[note_on(60, 100)]), [0]);
    rig.map(0, Source::any(Control::Note(60)));
    let sent = [note_off(60), note_on(60, 127), note_on(61, 127)];
    assert_eq!(read(&mut rig, &sent), [0, 2]);
    assert_eq!(rig.value(0), 1.0);
    // MIDI 1.0's other note-off is a note-on at velocity 0.
    assert_eq!(read(&mut rig, &[note_on(60, 0)]), [0]);
}

#[test]
fn a_mapping_on_one_channel_or_group_leaves_the_controller_on_every_other() {
    let mut rig = rig(2);
    rig.map(0, exact(Control::Cc(7), 0, 2));
    let on_group_1 = on(
        1,
        2,
        Midi1Message::ControlChange {
            controller: 7,
            value: 0,
        },
    );
    let sent = [cc_on(0, 7, 0), cc_on(2, 7, 127), on_group_1, cc_on(3, 7, 0)];
    assert_eq!(read(&mut rig, &sent), [0, 2, 3]);
    assert_eq!(rig.value(0), 1.0);

    // A mapping on any channel of group 1 takes the third too.
    let any_channel = Source {
        channel: None,
        ..exact(Control::Cc(7), 1, 0)
    };
    rig.map(1, any_channel);
    assert_eq!(read(&mut rig, &sent), [0, 3]);
    assert_eq!(rig.value(1), 0.0);
}

#[test]
fn several_mappings_and_two_on_one_controller_each_move_in_one_block() {
    let mut rig = rig(4);
    rig.map(0, Source::any(Control::Cc(7)));
    rig.map(1, exact(Control::Cc(7), 0, 0));
    rig.map(2, Source::any(Control::Note(60)));
    rig.map(3, Source::any(Control::Cc(1)));
    let sent = [cc(7, 10), cc(11, 1), note_on(60, 127), cc(7, 127), cc(1, 0)];
    assert_eq!(read(&mut rig, &sent), [1]);
    let values: Vec<f32> = (0..4).map(|index| rig.value(index)).collect();
    assert_eq!(values, [1.0, 1.0, 1.0, 0.0]);
}

/// A target written on the UI thread, which keeps the last value.
struct Fader(Rc<Cell<f64>>);

impl Target for Fader {
    fn begin(&mut self) {}
    fn apply(&mut self, normalized: f64) {
        self.0.set(normalized);
    }
    fn end(&mut self) {}
}

#[test]
fn a_controller_of_a_ui_tier_target_or_a_run_time_parameter_is_removed() {
    let mut rig = rig(0);
    let level = Rc::new(Cell::new(0.5));
    let fader = Box::new(Fader(Rc::clone(&level)));
    let fader = rig.learn.register("fader", fader).expect("free");
    let decl = FloatDecl::new("volume", "Volume", 0.0..=1.0, 0.5);
    let (volume, _) = Declarer::run_time_one(&rig.set, Box::new(|_| None), decl);
    let map = |control| Mapping::new(Source::any(control));
    rig.learn.map(fader, map(Control::Cc(7))).expect("legal");
    rig.learn.map(&volume, map(Control::Cc(8))).expect("legal");

    let sent = [cc(7, 127), cc(8, 127), cc(9, 127)];
    assert_eq!(read(&mut rig, &sent), [2]);
    assert_eq!(volume.get(), 1.0);
    assert_eq!(rig.learn.poll(), None);
    assert_eq!(level.get(), 1.0);
}

#[test]
fn a_message_that_teaches_is_removed_and_so_is_each_one_until_the_poll_maps_it() {
    let mut rig = rig(1);
    let target = rig.ids[0];
    rig.learn.arm(target, Takes::CONTROLLER).expect("known");
    // A note isn't what the arm takes. Every controller is, so the user
    // who brushes one on the way to another plays neither.
    let sent = [cc(1, 64), note_on(60, 100), cc(7, 100), cc(7, 101)];
    assert_eq!(read(&mut rig, &sent), [1]);
    assert_eq!(read(&mut rig, &sent), [1]);
    assert_eq!(rig.value(0), 0.5, "not mapped yet");

    // The poll maps the last of them. The others reach the plugin again.
    assert!(matches!(rig.learn.poll(), Some(Learned::Mapped { .. })));
    assert_eq!(read(&mut rig, &[cc(1, 64), cc(7, 127)]), [0]);
    assert_eq!(rig.value(0), 1.0);
}

#[test]
fn a_message_that_no_target_learns_stays_while_one_is_armed() {
    let mut config = exclusive();
    config.reserved_ccs = vec![CcReservation::new(None, None, 11, 11).expect("legal")];
    config.reserved_nrpns = vec![NrpnReservation::new(None, None, 300, 300).expect("legal")];
    let mut rig = Rig::new(1, 0.5, config);
    let target = rig.ids[0];
    rig.learn.arm(target, Takes::CONTROLLER).expect("known");
    // The plugin's own controller and NRPN, and a channel mode message.
    let sent = [cc(11, 1), cc(99, 2), cc(98, 44), cc(6, 1), cc(123, 0)];
    assert_eq!(read(&mut rig, &sent), [0, 3, 4]);

    // Once the arm is cancelled, nothing is removed.
    assert_eq!(read(&mut rig, &[cc(7, 1)]), NONE);
    assert!(rig.learn.cancel());
    assert_eq!(read(&mut rig, &[cc(7, 1)]), [0]);
}

#[test]
fn everything_else_stays_unchanged_and_in_order() {
    let mut rig = rig(2);
    rig.map(0, Source::any(Control::Cc(7)));
    rig.map(1, Source::any(Control::Note(60)));
    let note = 60;
    let velocity = 1;
    let attribute = Attribute::NONE;
    let packets = [
        cc(7, 100),
        // A SysEx in two packets, as MIDI-CI comes.
        Event::new(0, [0x3016_7E7F, 0x0D70_0201, 0, 0]),
        midi2(
            0,
            0,
            ChannelMessage::NoteOn {
                note,
                velocity,
                attribute,
            },
        ),
        Event::new(0, [0x3036_0102, 0x0304_0506, 0, 0]),
        midi2(0, 0, ChannelMessage::PolyPressure { note, value: 1 }),
        midi2(
            0,
            0,
            ChannelMessage::RegisteredPerNoteController {
                note,
                index: 7,
                value: 1,
            },
        ),
        cc(7, 101),
        midi2(0, 0, ChannelMessage::PerNotePitchBend { note, value: 1 }),
        midi2(0, 0, ChannelMessage::PitchBend { value: 1 }),
        midi2(0, 0, ChannelMessage::ChannelPressure { value: 1 }),
        midi2(
            0,
            0,
            ChannelMessage::NoteOff {
                note,
                velocity,
                attribute,
            },
        ),
        // A MIDI clock.
        Event::new(0, [0x10F8_0000, 0, 0, 0]),
        cc(8, 102),
    ];
    let mut events = upgraded(&mut rig.upgrade, &packets);
    let mut expected = events.as_slice().to_vec();
    for used in [6, 2, 0] {
        expected.remove(used);
    }
    rig.audio.process(&mut events);
    assert_eq!(events.as_slice(), expected);
    assert_eq!(events.dropped(), 0, "learn lost nothing");
}

#[test]
fn a_pedal_taught_while_it_was_down_still_lifts() {
    let mut rig = rig(1);
    let target = rig.ids[0];
    for pedal in 64..=69 {
        assert_eq!(read(&mut rig, &[cc(pedal, 127)]), [0]);
        rig.learn.arm(target, Takes::CONTROLLER).expect("known");
        // The release that teaches the pedal reaches the plugin, and so does
        // each later one. Nothing else does.
        assert_eq!(read(&mut rig, &[cc(pedal, 0)]), [0]);
        assert!(rig.learn.poll().is_some());
        let sent = [cc(pedal, 127), cc(pedal, 1), cc(pedal, 0), cc2(pedal, 0)];
        assert_eq!(read(&mut rig, &sent), [2, 3]);
        assert_eq!(rig.value(0), 0.0);
        rig.learn.unmap(target).expect("mapped");
    }
    rig.map(0, Source::any(Control::Cc(70)));
    assert_eq!(read(&mut rig, &[cc(70, 0)]), NONE, "no footswitch");
}

#[test]
fn a_mapped_channel_mode_message_still_reaches_the_plugin() {
    let mut rig = rig(1);
    for mode in 120..=127 {
        // A mapping made by hand, as a project's load makes one.
        rig.map(0, Source::any(Control::Cc(mode)));
        let sent = [cc(mode, 127), cc(mode, 0), cc2(mode, u32::MAX)];
        assert_eq!(read(&mut rig, &sent), [0, 1, 2], "controller {mode}");
        assert_eq!(rig.value(0), 1.0, "and it moved its target");
    }
}

#[test]
fn an_unmapped_controller_reaches_the_plugin_again() {
    let mut rig = rig(1);
    let target = rig.ids[0];
    rig.map(0, Source::any(Control::Cc(7)));
    assert_eq!(read(&mut rig, &[cc(7, 1)]), NONE);
    // Moved to another controller, then unmapped.
    rig.map(0, Source::any(Control::Cc(8)));
    assert_eq!(read(&mut rig, &[cc(7, 1), cc(8, 1)]), [0]);
    rig.learn.unmap(target).expect("mapped");
    assert_eq!(read(&mut rig, &[cc(7, 1), cc(8, 1)]), [0, 1]);
}

#[test]
fn the_audio_side_of_a_later_activation_is_exclusive_too() {
    let mut rig = rig(1);
    rig.map(0, Source::any(Control::Cc(7)));
    rig.audio = rig.learn.replace_audio();
    assert_eq!(read(&mut rig, &[cc(7, 127), cc(8, 127)]), [1]);
    assert_eq!(rig.value(0), 1.0);
}

#[test]
fn no_block_beside_the_poll_that_maps_a_controller_lets_it_through() {
    // The audio thread runs block after block of one controller while the UI
    // thread arms and polls, so some blocks run while the poll maps it. It
    // takes many rounds for one to run at the wrong moment.
    const ROUNDS: u32 = 5_000;
    let mut rig = rig(1);
    let target = rig.ids[0];
    // The last round that the UI thread armed, and the last that it mapped.
    let (armed, mapped) = (AtomicU32::new(0), AtomicU32::new(0));
    // The last round that the audio thread ended.
    let ended = AtomicU32::new(0);
    let stopped = AtomicBool::new(false);
    let mut leaked = 0;
    std::thread::scope(|scope| {
        let audio = &mut rig.audio;
        let leaked = &mut leaked;
        let (armed, mapped, ended, stopped) = (&armed, &mapped, &ended, &stopped);
        scope.spawn(move || {
            let _stop = StopOnPanic(stopped);
            let mut events = EventList::with_capacity(1);
            for round in 1..=ROUNDS {
                wait_until(stopped, || armed.load(Ordering::Acquire) == round);
                let mut last = false;
                while !last && !stopped.load(Ordering::Relaxed) {
                    last = mapped.load(Ordering::Acquire) == round;
                    events.clear();
                    events.push(cc2(7, 1));
                    audio.process(&mut events);
                    *leaked += events.as_slice().len();
                }
                ended.store(round, Ordering::Release);
            }
        });
        let _stop = StopOnPanic(stopped);
        for round in 1..=ROUNDS {
            rig.learn.arm(target, Takes::CONTROLLER).expect("known");
            armed.store(round, Ordering::Release);
            wait_until(stopped, || rig.learn.poll().is_some());
            mapped.store(round, Ordering::Release);
            wait_until(stopped, || ended.load(Ordering::Acquire) == round);
            rig.learn.unmap(target).expect("mapped");
        }
    });
    assert_eq!(leaked, 0, "messages that reached the plugin");
}

/// Sets its flag when its thread panics, so that the other thread stops too.
struct StopOnPanic<'a>(&'a AtomicBool);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::Release);
        }
    }
}

/// Waits until `ready` returns true. Panics after ten seconds, or once the
/// other thread has `stopped`.
fn wait_until(stopped: &AtomicBool, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(
            !stopped.load(Ordering::Acquire),
            "the other thread panicked"
        );
        assert!(Instant::now() < deadline, "waited for ten seconds");
        std::thread::yield_now();
    }
}

/// A control, from few enough that mappings and messages often meet.
fn control() -> impl Strategy<Value = Control> {
    prop_oneof![
        prop::sample::select(vec![7_u8, 64, 123]).prop_map(Control::Cc),
        prop::sample::select(vec![300_u16, 301]).prop_map(Control::Nrpn),
        Just(Control::Note(60)),
    ]
}

/// What a mapping listens to, as [`control`] on one of two groups and channels
/// or any.
fn source() -> impl Strategy<Value = Source> {
    let field = || prop::option::of(0_u8..2);
    (control(), field(), field()).prop_map(|(control, group, channel)| Source {
        control,
        group,
        channel,
    })
}

/// A message, in MIDI 1.0 or MIDI 2.0.
fn message() -> impl Strategy<Value = Event> {
    let controller = prop::sample::select(vec![7_u8, 64, 123, 99, 98, 6, 38, 96]);
    let value = prop::sample::select(vec![0_u32, 1, u32::MAX]);
    let message = prop_oneof![
        (controller.clone(), value.clone())
            .prop_map(|(controller, value)| ChannelMessage::ControlChange { controller, value }),
        (44_u8..46, value.clone()).prop_map(|(index, value)| {
            ChannelMessage::AssignableController {
                bank: 2,
                index,
                value,
            }
        }),
        (60_u8..62, 0_u16..2).prop_map(|(note, velocity)| ChannelMessage::NoteOn {
            note,
            velocity,
            attribute: Attribute::NONE,
        }),
        Just(ChannelMessage::NoteOff {
            note: 60,
            velocity: 0,
            attribute: Attribute::NONE,
        }),
        value.prop_map(|value| ChannelMessage::PolyPressure { note: 60, value }),
    ];
    let midi1 = (
        0_u8..2,
        0_u8..2,
        controller,
        prop::sample::select(vec![0, 2, 44, 45]),
    )
        .prop_map(|(group, channel, controller, value)| {
            on(
                group,
                channel,
                Midi1Message::ControlChange { controller, value },
            )
        });
    prop_oneof![
        midi1,
        (0_u8..2, 0_u8..2, message)
            .prop_map(|(group, channel, message)| midi2(group, channel, message)),
        Just(Event::new(0, [0x3016_7E7F, 0x0D70_0201, 0, 0])),
    ]
}

/// Returns whether an exclusive learn removes `event`, which the upgrade has
/// read, with `mappings` made and an arm that takes `armed`.
fn removed(event: &Event, mappings: &[Source], armed: Option<Takes>) -> bool {
    let Some(voice) = event.channel_voice() else {
        return false;
    };
    let control = match voice.message {
        // A footswitch's release, a channel mode message, and the controllers
        // that learn can't bind.
        ChannelMessage::ControlChange {
            controller: 64..=69,
            value: 0,
        }
        | ChannelMessage::ControlChange {
            controller: 96..=101 | 120..=127,
            ..
        } => return false,
        ChannelMessage::ControlChange { controller, .. } => Control::Cc(controller),
        ChannelMessage::AssignableController { bank, index, .. } => {
            Control::Nrpn(u16::from(bank) * 128 + u16::from(index))
        }
        ChannelMessage::NoteOn { note, .. } => Control::Note(note),
        _ => return false,
    };
    let mapped = mappings.iter().any(|source| {
        source.control == control
            && source.group.is_none_or(|group| group == voice.group)
            && source
                .channel
                .is_none_or(|channel| channel == voice.channel)
    });
    mapped || armed.is_some_and(|takes| takes.accepts(control))
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/exclusive.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// An exclusive learn removes what the model says, and nothing else
    /// changes: the rest stays as it was, and every parameter moves as it
    /// does when learn isn't exclusive.
    #[test]
    fn an_exclusive_learn_removes_what_a_model_says_and_moves_the_same_targets(
        mappings in prop::collection::vec(source(), 0..6),
        arm in prop::option::of(prop::sample::select(vec![
            Takes::CONTROLLER,
            Takes::NOTE,
            Takes::CONTROLLER | Takes::NOTE,
        ])),
        sent in prop::collection::vec(message(), 0..24),
    ) {
        let mut outcomes = Vec::new();
        for config in [Config::default(), exclusive()] {
            let is_exclusive = config.exclusive;
            let mut rig = Rig::new(8, 0.5, config);
            for (index, &source) in mappings.iter().enumerate() {
                rig.map(index, source);
            }
            if let Some(takes) = arm {
                let spare = rig.ids[7];
                rig.learn.arm(spare, takes).expect("known");
            }
            let mut events = upgraded(&mut rig.upgrade, &sent);
            let mut expected = events.as_slice().to_vec();
            if is_exclusive {
                expected.retain(|event| !removed(event, &mappings, arm));
            }
            rig.audio.process(&mut events);
            prop_assert_eq!(events.as_slice(), &expected[..]);
            let values: Vec<f32> = (0..8).map(|index| rig.value(index)).collect();
            outcomes.push((values, rig.learn.poll()));
        }
        prop_assert_eq!(&outcomes[0], &outcomes[1]);
    }
}
