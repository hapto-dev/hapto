//! The parameter writes made on the audio thread that the host hears: each
//! burst one gesture, the newest value at each tick, nothing while the user
//! holds the parameter, nothing that another write replaced, and a begin
//! always before its end. And the audio thread's sync, which the host re-reads.

use std::sync::Arc;

use hapto_params::{
    Declarer, Float, FloatDecl, HostEvent, HostEventDrain, Kind, Origin, ParamDecl, ParamId,
    ParamSet, ParamSetBuilder, RELAY_IDLE_TICKS,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

/// Parameters from 0 to 10 in steps of 1, at 5, under `keys`.
fn set_of(keys: &[&'static str]) -> Arc<ParamSet> {
    let mut builder = ParamSetBuilder::new();
    for &key in keys {
        let kind = Kind::continuous(0.0, 10.0, 1.0, None);
        builder
            .add(ParamDecl::new(key, key, kind, 5.0))
            .expect("valid");
    }
    builder.build()
}

/// One main-thread tick of the host's drain, as the engine runs it, and what
/// the host heard.
fn tick(drain: &mut HostEventDrain) -> Vec<HostEvent> {
    let mut events = Vec::new();
    drain.drain(|event| events.push(event));
    drain.tick(|event| events.push(event));
    events
}

/// `count` ticks, and everything that the host heard in them.
fn ticks(drain: &mut HostEventDrain, count: u32) -> Vec<HostEvent> {
    (0..count).flat_map(|_| tick(drain)).collect()
}

fn value(id: ParamId, real: f32) -> HostEvent {
    HostEvent::Value {
        id,
        normalized: f64::from(real) / 10.0,
    }
}

#[test]
fn a_burst_is_one_gesture_with_the_newest_value_at_each_tick() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    assert!(audio.edit(gain, 7.0));
    assert!(audio.edit(gain, 8.3), "snapped to 8");
    assert_eq!(set.read(gain).origin, Origin::Program);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 8.0)]);
    assert!(audio.edit(gain, 2.0));
    assert_eq!(tick(&mut drain), [value(gain, 2.0)]);
    // One tick short of the rest, the gesture stays open.
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS - 1), []);
    assert_eq!(tick(&mut drain), [HostEvent::End(gain)]);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS * 2), []);

    // A write that changes nothing is no edit, and keeps no burst alive.
    assert!(!audio.edit(gain, 2.2));
    assert!(!audio.edit(gain, f32::NAN));
    assert_eq!(tick(&mut drain), []);
    // The next burst is a gesture of its own.
    assert!(audio.edit(gain, 3.0));
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 3.0)]);
    drain.finish(|_| {});
}

#[test]
fn a_learned_edit_is_told_only_when_it_changes_the_value() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.learned_edit(gain, 0.52); // snapped to 5, which it holds
    assert_eq!(tick(&mut drain), []);
    audio.learned_edit(gain, 0.66);
    audio.learned_edit(gain, f64::NAN);
    assert_eq!(set.read(gain).origin, Origin::Learn);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 7.0)]);
    // A learned write never reaches the host.
    audio.learned_write(gain, 0.1);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS), [HostEvent::End(gain)]);
}

#[test]
fn a_burst_that_begins_while_the_user_holds_the_parameter_is_not_told() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    let drag = ui.begin(gain);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain)]);
    audio.edit(gain, 9.0);
    assert_eq!(tick(&mut drain), []);
    // The user lets go, and the rest of the burst isn't told either.
    drop(drag);
    audio.edit(gain, 1.0);
    assert_eq!(tick(&mut drain), [HostEvent::End(gain)]);
    audio.edit(gain, 2.0);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS + 1), []);
    // Once it has rested, the next burst is told.
    audio.edit(gain, 3.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 3.0)]);
    drain.finish(|_| {});
}

#[test]
fn a_burst_stops_telling_the_host_when_the_user_takes_hold_and_their_gesture_ends_it() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(gain, 9.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 9.0)]);
    let drag = ui.begin(gain);
    drag.write(4.0);
    audio.edit(gain, 1.0);
    // The host hears the user's value in the bracket that is open.
    assert_eq!(tick(&mut drain), [value(gain, 4.0)]);
    audio.edit(gain, 2.0);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS * 2), []);
    drop(drag);
    assert_eq!(tick(&mut drain), [HostEvent::End(gain)]);

    // A click between two ticks ends the bracket at the next one.
    audio.edit(gain, 9.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 9.0)]);
    assert!(ui.write(gain, 6.0));
    audio.edit(gain, 8.0);
    assert_eq!(tick(&mut drain), [value(gain, 6.0), HostEvent::End(gain)]);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS), []);
}

#[test]
fn a_finish_ends_the_burst_and_a_new_drain_hears_nothing_from_before_it() {
    let set = set_of(&["gain", "pan"]);
    let [gain, pan] = ["gain", "pan"].map(|key| set.id(key).expect("declared"));
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(gain, 9.0);
    tick(&mut drain);
    let mut heard = Vec::new();
    drain.finish(|event| heard.push(event));
    assert_eq!(heard, [HostEvent::End(gain)]);
    audio.edit(gain, 1.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 1.0)]);
    drain.finish(|_| {});

    // Written while no drain listens, and dropped by the next one.
    audio.edit(pan, 1.0);
    drop(drain);
    audio.edit(gain, 2.0);
    let mut drain = set.take_host_event_drain().expect("a new drain");
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS), []);
    audio.edit(pan, 2.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(pan), value(pan, 2.0)]);
    drain.finish(|_| {});
}

#[test]
fn every_parameter_written_at_every_tick_is_told_once_at_each() {
    let keys = ["a", "b", "c", "d", "e"];
    let set = set_of(&keys);
    let ids: Vec<ParamId> = set.ids().collect();
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    for round in 0..40_u16 {
        // In another order at each round, each one twice.
        for &id in ids.iter().rev().chain(&ids) {
            let real = f32::from((round + u16::try_from(id.index()).expect("small")) % 11);
            audio.edit(id, real);
        }
        let heard = tick(&mut drain);
        let values = heard
            .iter()
            .filter(|event| matches!(event, HostEvent::Value { .. }))
            .count();
        assert_eq!(values, ids.len(), "{heard:?}");
        for &id in &ids {
            let real = set.value(id);
            assert!(heard.contains(&value(id, real)), "{round}: {heard:?}");
        }
    }
    drain.finish(|_| {});
}

#[test]
fn a_parameter_written_again_leaves_the_others_in_the_ring() {
    let set = set_of(&["a", "b"]);
    let [a, b] = ["a", "b"].map(|key| set.id(key).expect("declared"));
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    for real in 1..=4_u8 {
        audio.edit(a, f32::from(real));
        audio.edit(b, f32::from(real));
        audio.edit(b, f32::from(real) + 4.0);
        audio.edit(b, f32::from(real) + 5.0);
        let heard = tick(&mut drain);
        let real = f32::from(real);
        assert!(heard.contains(&value(a, real)), "{heard:?}");
        assert!(heard.contains(&value(b, real + 5.0)), "{heard:?}");
        assert_eq!(
            heard
                .iter()
                .filter(|event| matches!(event, HostEvent::Value { .. }))
                .count(),
            2
        );
    }
    drain.finish(|_| {});
}

#[test]
fn a_gesture_that_opens_with_no_write_stops_the_host_hearing_a_burst() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(gain, 9.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 9.0)]);
    assert!(audio.relaying(gain));
    let drag = ui.begin(gain);
    audio.edit(gain, 2.0);
    assert_eq!(tick(&mut drain), []);
    assert!(
        !audio.relaying(gain),
        "the user's gesture holds the bracket"
    );
    drop(drag);
    assert_eq!(tick(&mut drain), [HostEvent::End(gain)]);
}

#[test]
fn a_controller_turned_a_step_a_third_of_a_second_stays_one_gesture() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    let mut heard = Vec::new();
    for step in 1..=5_u8 {
        audio.edit(gain, f32::from(step));
        // A third of a second at 60 ticks a second.
        heard.extend(ticks(&mut drain, 20));
    }
    let begins = heard
        .iter()
        .filter(|event| matches!(event, HostEvent::Begin(_)))
        .count();
    assert_eq!(begins, 1, "{heard:?}");
    assert!(!heard.contains(&HostEvent::End(gain)), "{heard:?}");
    drain.finish(|_| {});
}

#[test]
fn a_value_starts_the_burst_s_quiet_time_again() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(gain, 1.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 1.0)]);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS / 2), []);
    audio.edit(gain, 2.0);
    assert_eq!(tick(&mut drain), [value(gain, 2.0)]);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS - 1), []);
    assert_eq!(tick(&mut drain), [HostEvent::End(gain)]);
    assert!(!audio.relaying(gain));
}

#[test]
fn a_relayed_value_that_another_write_replaced_is_not_told() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();

    // The user's click before the tick.
    audio.edit(gain, 9.0);
    assert!(ui.write(gain, 3.0));
    assert_eq!(
        tick(&mut drain),
        [
            HostEvent::Begin(gain),
            value(gain, 3.0),
            HostEvent::End(gain)
        ]
    );
    // A sync from the audio thread, and a restore.
    audio.edit(gain, 9.0);
    assert!(audio.sync(gain, 4.0));
    assert_eq!(tick(&mut drain), []);
    audio.edit(gain, 9.0);
    set.program().load().restore(gain, 6.0);
    assert_eq!(tick(&mut drain), []);
    // A host write, and then a learned write that changes nothing.
    audio.learned_edit(gain, 0.9);
    audio.host_write(gain, 0.4);
    audio.learned_edit(gain, 0.4);
    assert_eq!(tick(&mut drain), []);
    assert_eq!(set.value(gain), 4.0);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS), []);
}

#[test]
fn a_sync_from_the_audio_thread_asks_for_a_re_read_and_records_nothing() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    assert!(audio.sync(gain, 7.4), "snapped to 7");
    assert_eq!(
        (set.value(gain), set.read(gain).origin),
        (7.0, Origin::Program)
    );
    assert!(set.take_rescan());
    assert!(!audio.sync(gain, 7.0), "no change");
    assert!(!audio.sync(gain, f32::NAN));
    assert!(!set.take_rescan());
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS + 1), []);
}

#[test]
fn a_typed_parameter_is_edited_and_one_made_at_run_time_is_stored_untold() {
    let set = set_of(&["gain"]);
    let gain: Float = set.bind("gain").expect("continuous");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    assert!(audio.edit(&gain, 7.0));
    assert_eq!(gain.get(), 7.0);
    assert_eq!(
        tick(&mut drain),
        [HostEvent::Begin(gain.id()), value(gain.id(), 7.0)]
    );

    let decl = FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.0);
    let (drive, _) = Declarer::run_time_one(&set, Box::new(|_| None), decl);
    assert!(audio.edit(&drive, 0.25));
    assert_eq!(drive.get(), 0.25);
    assert!(
        set.take_unlisted(),
        "the host hears that its project changed"
    );
    assert!(audio.sync(&drive, 0.5));
    assert!(!set.take_unlisted() && !set.take_rescan());
    assert_eq!(drive.get(), 0.5);

    // A parameter of another set is refused.
    let other = set_of(&["gain"]);
    let theirs: Float = other.bind("gain").expect("continuous");
    assert!(!audio.edit(&theirs, 1.0));
    assert!(!audio.sync(&theirs, 1.0));
    assert_eq!(theirs.get(), 5.0);
    assert_eq!(
        ticks(&mut drain, RELAY_IDLE_TICKS),
        [HostEvent::End(gain.id())]
    );
}

#[test]
fn after_a_finish_a_burst_while_the_user_holds_the_parameter_is_not_told() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let drag = ui.begin(gain);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain)]);
    let mut heard = Vec::new();
    drain.finish(|event| heard.push(event));
    assert_eq!(heard, [HostEvent::End(gain)]);
    set.audio().edit(gain, 7.0);
    assert_eq!(tick(&mut drain), []);
    drop(drag);
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS + 1), []);
}

#[test]
fn ending_the_bursts_ends_the_gesture_that_the_host_hears_and_no_user_s() {
    let set = set_of(&["gain", "pan"]);
    let [gain, pan] = ["gain", "pan"].map(|key| set.id(key).expect("declared"));
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(gain, 9.0);
    audio.edit(pan, 9.0);
    tick(&mut drain);
    let drag = ui.begin(pan);
    tick(&mut drain);
    let mut heard = Vec::new();
    drain.end_bursts(|event| heard.push(event));
    assert_eq!(heard, [HostEvent::End(gain)]);
    assert!(!audio.relaying(gain));
    assert_eq!(ticks(&mut drain, RELAY_IDLE_TICKS + 1), []);
    drop(drag);
    assert_eq!(tick(&mut drain), [HostEvent::End(pan)]);

    // A gesture that opened since the last drain holds the bracket too.
    audio.edit(gain, 1.0);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(gain), value(gain, 1.0)]);
    let drag = ui.begin(gain);
    let mut heard = Vec::new();
    drain.end_bursts(|event| heard.push(event));
    assert_eq!(heard, []);
    assert_eq!(tick(&mut drain), []);
    drop(drag);
    assert_eq!(tick(&mut drain), [HostEvent::End(gain)]);
}

#[test]
fn undo_records_none_of_it() {
    let set = set_of(&["gain"]);
    let gain = set.id("gain").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let records = ui.take_gesture_records().expect("the first drain");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    set.audio().edit(gain, 9.0);
    set.audio().learned_edit(gain, 0.2);
    ticks(&mut drain, RELAY_IDLE_TICKS + 1);
    assert!(records.take().is_empty());
    assert!(!ui.user_gesture_open());
}

/// One thing that happens between or at the host's ticks.
#[derive(Debug, Clone)]
enum Step {
    /// The processor edits parameter `0`.
    Edit(usize, f32),
    /// The user opens a gesture on the parameter, or closes the one open.
    Hold(usize),
    /// The user writes a value in the gesture open, if there is one.
    Drag(f32),
    Tick,
}

fn step() -> impl Strategy<Value = Step> {
    let real = || (0_u8..=10).prop_map(f32::from);
    prop_oneof![
        4 => (0_usize..3, real()).prop_map(|(at, real)| Step::Edit(at, real)),
        1 => (0_usize..3).prop_map(Step::Hold),
        1 => real().prop_map(Step::Drag),
        4 => Just(Step::Tick),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/relay.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// Whatever the processor and the user do, each parameter reaches the
    /// host in balanced brackets with values only inside them, and once
    /// both have stopped, the host holds no bracket open.
    #[test]
    fn the_host_hears_balanced_brackets_that_close_once_everything_rests(
        steps in prop::collection::vec(step(), 0..120),
    ) {
        let set = set_of(&["a", "b", "c"]);
        let ids: Vec<ParamId> = set.ids().collect();
        let ui = set.take_ui().expect("the first UI handle");
        let mut drain = set.take_host_event_drain().expect("the first drain");
        let audio = set.audio();
        let mut held = None;
        let mut heard = Vec::new();
        for step in steps {
            match step {
                Step::Edit(at, real) => {
                    audio.edit(ids[at], real);
                }
                Step::Hold(at) => {
                    held = match held.take() {
                        Some(gesture) => {
                            drop(gesture);
                            None
                        }
                        None => Some(ui.begin(ids[at])),
                    };
                }
                Step::Drag(real) => {
                    if let Some(gesture) = &held {
                        gesture.write(real);
                    }
                }
                Step::Tick => heard.extend(tick(&mut drain)),
            }
        }
        drop(held);
        heard.extend(ticks(&mut drain, RELAY_IDLE_TICKS + 1));
        let mut open = vec![false; ids.len()];
        for event in &heard {
            match *event {
                HostEvent::Begin(id) => {
                    prop_assert!(!open[id.index()], "a begin inside a bracket: {heard:?}");
                    open[id.index()] = true;
                }
                HostEvent::Value { id, .. } => {
                    prop_assert!(open[id.index()], "a value outside: {heard:?}");
                }
                HostEvent::End(id) => {
                    prop_assert!(open[id.index()], "an end with no begin: {heard:?}");
                    open[id.index()] = false;
                }
            }
        }
        prop_assert!(open.iter().all(|open| !open), "left open: {heard:?}");
        let mut nothing = Vec::new();
        drain.finish(|event| nothing.push(event));
        prop_assert_eq!(nothing, []);
    }
}
