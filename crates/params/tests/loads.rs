//! What the host hears of an edit when a load writes the parameter before the
//! next tick: no value that the load replaced, every edit made after the load,
//! and an end for each begin.

use std::sync::{Arc, Barrier};

use hapto_params::{
    HostEvent, HostEventDrain, Kind, ParamDecl, ParamId, ParamSet, RELAY_IDLE_TICKS,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

/// Parameters from 0 to 10 in steps of 1, at 5, under `keys`.
fn set_of(keys: &[&'static str]) -> Arc<ParamSet> {
    let kind = Kind::continuous(0.0, 10.0, 1.0, None);
    ParamSet::from_decls(keys.iter().map(|&key| ParamDecl::new(key, key, kind, 5.0)))
        .expect("valid")
}

/// One main-thread tick of the host's drain, as the engine runs it, and what
/// the host heard.
fn tick(drain: &mut HostEventDrain) -> Vec<HostEvent> {
    let mut events = Vec::new();
    drain.drain(|event| events.push(event));
    drain.tick(|event| events.push(event));
    events
}

fn value(id: ParamId, real: f32) -> HostEvent {
    HostEvent::Value {
        id,
        normalized: f64::from(real) / 10.0,
    }
}

/// What the host hears of a whole gesture that writes `real`.
fn click(id: ParamId, real: f32) -> [HostEvent; 3] {
    [HostEvent::Begin(id), value(id, real), HostEvent::End(id)]
}

#[test]
fn an_edit_that_a_load_replaced_before_the_tick_is_not_told() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");

    // A user's click, the plugin's own edit and an undo's replay.
    assert!(ui.write(p, 8.0));
    set.program().load().restore(p, 2.0);
    assert_eq!(tick(&mut host), []);
    assert_eq!(set.value(p), 2.0);

    assert!(ui.edit().write(p, 8.0));
    set.program().load().restore(p, 3.0);
    assert_eq!(tick(&mut host), []);

    assert!(ui.replay(p, 8.0));
    set.program().load().restore(p, 4.0);
    assert_eq!(tick(&mut host), []);

    // Automation after the load doesn't bring the click back.
    assert!(ui.write(p, 8.0));
    set.program().load().restore(p, 2.0);
    set.audio().host_write(p, 0.6);
    assert_eq!(tick(&mut host), []);
    assert_eq!(set.value(p), 6.0);
}

#[test]
fn a_drag_that_a_load_lands_in_keeps_its_bracket_and_loses_only_its_waiting_value() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");

    // The host hears the begin before the load, and the user drags on after.
    let drag = ui.begin(p);
    drag.write(6.0);
    assert_eq!(tick(&mut host), [HostEvent::Begin(p), value(p, 6.0)]);
    drag.write(7.0);
    set.program().load().restore(p, 2.0);
    assert_eq!(tick(&mut host), []);
    drag.write(8.0);
    assert_eq!(tick(&mut host), [value(p, 8.0)]);

    // Released after the load and before the tick.
    drag.write(9.0);
    set.program().load().restore(p, 2.0);
    drop(drag);
    assert_eq!(tick(&mut host), [HostEvent::End(p)]);
    assert_eq!(set.value(p), 2.0);

    // Released before the load.
    let drag = ui.begin(p);
    drag.write(6.0);
    assert_eq!(tick(&mut host), [HostEvent::Begin(p), value(p, 6.0)]);
    drag.write(7.0);
    drop(drag);
    set.program().load().restore(p, 3.0);
    assert_eq!(tick(&mut host), [HostEvent::End(p)]);

    // The host hears the begin only after the load.
    let drag = ui.begin(p);
    drag.write(7.0);
    set.program().load().restore(p, 2.0);
    assert_eq!(tick(&mut host), [HostEvent::Begin(p)]);
    drop(drag);
    assert_eq!(tick(&mut host), [HostEvent::End(p)]);

    // The user lets go after the load, before the host has heard anything.
    let drag = ui.begin(p);
    drag.write(7.0);
    set.program().load().restore(p, 2.0);
    drop(drag);
    assert_eq!(tick(&mut host), []);

    // A touch that wrote nothing is told as it is without a load.
    drop(ui.begin(p));
    set.program().load().restore(p, 3.0);
    assert_eq!(tick(&mut host), [HostEvent::Begin(p), HostEvent::End(p)]);
}

#[test]
fn an_edit_after_the_load_is_told_at_the_same_tick() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");

    assert!(ui.write(p, 8.0));
    set.program().load().restore(p, 2.0);
    assert!(ui.write(p, 9.0));
    assert_eq!(tick(&mut host), click(p, 9.0));

    // A drag that the load landed in.
    let drag = ui.begin(p);
    drag.write(7.0);
    set.program().load().restore(p, 2.0);
    drag.write(4.0);
    drop(drag);
    assert_eq!(tick(&mut host), click(p, 4.0));
    assert_eq!(set.value(p), 4.0);
}

#[test]
fn an_edit_that_the_load_leaves_in_place_is_told() {
    let set = set_of(&["p", "q"]);
    let [p, q] = ["p", "q"].map(|key| set.id(key).expect("declared"));
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");

    // A load of one parameter leaves the other's edit alone.
    assert!(ui.write(p, 8.0));
    assert!(ui.write(q, 8.0));
    set.program().load().restore(p, 2.0);
    assert_eq!(tick(&mut host), click(q, 8.0));

    // So does a load of the value that the parameter holds, as a preset's is
    // for a parameter that the plugin keeps, and of one that snaps to it.
    for loaded in [7.0, 7.04] {
        assert!(ui.write(p, 7.0));
        set.program().load().restore(p, loaded);
        assert_eq!(tick(&mut host), click(p, 7.0), "{loaded}");
        set.program().load().restore(p, 2.0);
    }
}

#[test]
fn an_edit_that_automation_and_then_a_load_replaced_is_not_told() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");
    // The load writes the automation's value, not the click's.
    assert!(ui.write(p, 8.0));
    set.audio().host_write(p, 0.6);
    set.program().load().restore(p, 6.0);
    assert_eq!(tick(&mut host), []);
}

#[test]
fn a_load_that_lands_inside_the_host_s_begin_takes_the_value_back() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");
    assert!(ui.write(p, 8.0));
    let mut heard = Vec::new();
    host.drain(|event| {
        if event == HostEvent::Begin(p) {
            set.program().load().restore(p, 2.0);
        }
        heard.push(event);
    });
    assert_eq!(heard, [HostEvent::Begin(p), HostEvent::End(p)]);
    assert_eq!(tick(&mut host), []);
}

#[test]
fn a_load_inside_the_begin_of_a_relayed_burst_takes_the_value_back() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let mut host = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(p, 8.0);
    let mut heard = Vec::new();
    host.drain(|event| {
        if event == HostEvent::Begin(p) {
            set.program().load().restore(p, 2.0);
        }
        heard.push(event);
    });
    assert_eq!(heard, [HostEvent::Begin(p)]);
    // The burst goes on.
    audio.edit(p, 3.0);
    assert_eq!(tick(&mut host), [value(p, 3.0)]);
    host.finish(|event| assert_eq!(event, HostEvent::End(p)));
}

/// The user takes hold of a parameter whose burst the host hears, so the end
/// of the user's gesture ends the bracket, whether a load lands in it or not.
#[test]
fn a_gesture_that_a_load_lands_in_still_ends_the_burst_that_it_met() {
    for load in [false, true] {
        let set = set_of(&["p"]);
        let p = set.id("p").expect("declared");
        let ui = set.take_ui().expect("the first UI handle");
        let mut host = set.take_host_event_drain().expect("the first drain");
        let audio = set.audio();
        audio.edit(p, 9.0);
        assert_eq!(tick(&mut host), [HostEvent::Begin(p), value(p, 9.0)]);
        let drag = ui.begin(p);
        drag.write(7.0);
        if load {
            set.program().load().restore(p, 2.0);
        }
        drag.write(4.0);
        drop(drag);
        let expected = [value(p, 4.0), HostEvent::End(p)];
        assert_eq!(tick(&mut host), expected, "load: {load}");
        assert!(!audio.relaying(p));
    }
}

#[test]
fn a_click_that_a_load_replaced_leaves_a_relayed_burst_one_gesture() {
    let set = set_of(&["p"]);
    let p = set.id("p").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut host = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    audio.edit(p, 9.0);
    assert_eq!(tick(&mut host), [HostEvent::Begin(p), value(p, 9.0)]);

    // A relayed value and a click both wait as the state loads.
    audio.edit(p, 7.0);
    assert!(ui.write(p, 8.0));
    set.program().load().restore(p, 2.0);
    assert!(audio.relaying(p), "the host still hears the burst");
    assert_eq!(tick(&mut host), []);
    audio.edit(p, 3.0);
    assert_eq!(tick(&mut host), [value(p, 3.0)]);

    // The relayed value that waits keeps its place, so the next is told once.
    audio.edit(p, 7.0);
    assert!(ui.write(p, 8.0));
    set.program().load().restore(p, 2.0);
    audio.edit(p, 4.0);
    assert_eq!(tick(&mut host), [value(p, 4.0)]);
    let rest: Vec<HostEvent> = (0..RELAY_IDLE_TICKS)
        .flat_map(|_| tick(&mut host))
        .collect();
    assert_eq!(rest, [HostEvent::End(p)]);
}

#[test]
fn an_edit_racing_a_load_on_another_thread_is_told_only_if_it_came_last() {
    for _ in 0..200 {
        let set = set_of(&["p"]);
        let p = set.id("p").expect("declared");
        let ui = set.take_ui().expect("the first UI handle");
        let mut host = set.take_host_event_drain().expect("the first drain");
        let start = Arc::new(Barrier::new(2));
        let (program, go) = (set.program(), Arc::clone(&start));
        let loader = std::thread::spawn(move || {
            let load = program.load();
            go.wait();
            load.restore(p, 2.0);
        });
        start.wait();
        assert!(ui.write(p, 8.0));
        loader.join().expect("the loading thread");
        let told = tick(&mut host)
            .into_iter()
            .find(|event| matches!(event, HostEvent::Value { .. }));
        let expected = (set.value(p) == 8.0).then(|| value(p, 8.0));
        assert_eq!(told, expected, "the store holds {}", set.value(p));
    }
}

/// One thing that happens between or at the host's ticks.
#[derive(Debug, Clone)]
enum Step {
    /// The user opens a gesture on the parameter, or closes the one open.
    Hold(usize),
    /// The user writes a value in the gesture open, if there is one.
    Drag(f32),
    /// A click, the plugin's own edit or an undo's replay.
    Click(usize, f32),
    Edit(usize, f32),
    Replay(usize, f32),
    /// A load of one parameter, after which the host reads it again.
    Load(usize, f32),
    Tick,
}

fn step() -> impl Strategy<Value = Step> {
    let real = || (0_u8..=10).prop_map(f32::from);
    let write = move || (0_usize..2, real());
    prop_oneof![
        1 => (0_usize..2).prop_map(Step::Hold),
        2 => real().prop_map(Step::Drag),
        1 => write().prop_map(|(at, real)| Step::Click(at, real)),
        1 => write().prop_map(|(at, real)| Step::Edit(at, real)),
        1 => write().prop_map(|(at, real)| Step::Replay(at, real)),
        3 => write().prop_map(|(at, real)| Step::Load(at, real)),
        2 => Just(Step::Tick),
    ]
}

/// A host that keeps each parameter's value as it was told it or read it last,
/// and checks that every gesture is a begin, values and an end.
struct Host {
    values: Vec<f64>,
    open: Vec<bool>,
}

impl Host {
    fn hear(&mut self, events: Vec<HostEvent>) -> Result<(), TestCaseError> {
        for event in events {
            match event {
                HostEvent::Begin(id) => {
                    prop_assert!(!self.open[id.index()], "a begin inside a gesture");
                    self.open[id.index()] = true;
                }
                HostEvent::Value { id, normalized } => {
                    prop_assert!(self.open[id.index()], "a value outside a gesture");
                    self.values[id.index()] = normalized;
                }
                HostEvent::End(id) => {
                    prop_assert!(self.open[id.index()], "an end with no begin");
                    self.open[id.index()] = false;
                }
            }
        }
        Ok(())
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/loads.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// Whatever the order of edits, loads and ticks, a host that reads the
    /// values again after each load holds the store's values after each tick,
    /// and no gesture stays open once the user lets go.
    #[test]
    fn a_host_ends_every_tick_with_the_store_s_values(
        steps in prop::collection::vec(step(), 0..80),
    ) {
        let set = set_of(&["a", "b"]);
        let ids: Vec<ParamId> = set.ids().collect();
        let ui = set.take_ui().expect("the first UI handle");
        let mut drain = set.take_host_event_drain().expect("the first drain");
        let stored = || ids.iter().map(|&id| set.normalized(id)).collect::<Vec<f64>>();
        let mut host = Host { values: stored(), open: vec![false; ids.len()] };
        let mut held = None;
        for step in steps {
            match step {
                Step::Hold(at) => {
                    held = match held.take() {
                        Some(_) => None,
                        None => Some(ui.begin(ids[at])),
                    };
                }
                Step::Drag(real) => {
                    if let Some(gesture) = &held {
                        gesture.write(real);
                    }
                }
                Step::Click(at, real) => {
                    ui.write(ids[at], real);
                }
                Step::Edit(at, real) => {
                    ui.edit().write(ids[at], real);
                }
                Step::Replay(at, real) => {
                    ui.replay(ids[at], real);
                }
                Step::Load(at, real) => {
                    set.program().load().restore(ids[at], real);
                    host.values[at] = set.normalized(ids[at]);
                }
                Step::Tick => {
                    host.hear(tick(&mut drain))?;
                    prop_assert_eq!(&host.values, &stored());
                }
            }
        }
        drop(held);
        host.hear(tick(&mut drain))?;
        prop_assert_eq!(&host.values, &stored());
        let mut left_open = Vec::new();
        drain.finish(|event| left_open.push(event));
        prop_assert_eq!(left_open, []);
        prop_assert!(!host.open.contains(&true), "a gesture left open");
    }
}
