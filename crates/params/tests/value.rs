//! Plain values: what `Value::set_if_changed` writes, and what it leaves as
//! it was.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use hapto_params::{Commit, Origin, ParamSet, Tracker, Value};

fn set() -> Arc<ParamSet> {
    ParamSet::from_decls([]).expect("valid")
}

/// What undo records of what the tracker's value did since the last call.
fn commits<T: Clone>(tracker: &Tracker<T>) -> Vec<Commit<T>> {
    tracker
        .take()
        .into_iter()
        .map(|stamped| stamped.commit)
        .collect()
}

#[test]
fn a_value_that_differs_is_written_as_set_writes_it() {
    let set = set();
    let name = Value::new(String::from("Init"), &set);
    let tracker = name.take_tracker().expect("untracked");
    assert!(name.set_if_changed(String::from("Lead")));
    let reading = name.read();
    assert_eq!(
        (reading.changes, reading.value.as_str(), reading.origin),
        (1, "Lead", Origin::User)
    );
    let written = Commit {
        before: String::from("Init"),
        after: String::from("Lead"),
    };
    assert_eq!(commits(&tracker), [written]);
}

#[test]
fn an_equal_value_moves_no_count_keeps_the_origin_and_commits_nothing() {
    let set = set();
    let name = Value::new(String::from("Init"), &set);
    let tracker = name.take_tracker().expect("untracked");
    assert!(!name.set_if_changed(String::from("Init")));
    assert_eq!(name.read().origin, Origin::Restore);

    name.set_from(String::from("Lead"), Origin::Host);
    assert!(!name.set_if_changed(String::from("Lead")));
    assert_eq!((name.changes(), name.read().origin), (1, Origin::Host));
    assert_eq!(commits(&tracker), []);
}

#[test]
fn a_gesture_takes_only_the_values_that_differ() {
    let set = set();
    let level = Value::new(0.5_f32, &set);
    let tracker = level.take_tracker().expect("untracked");

    let drag = level.begin();
    assert!(!level.set_if_changed(0.5));
    // The host's value is no part of the gesture, and an equal write after
    // it doesn't make it one.
    level.set_from(0.75, Origin::Host);
    assert!(!level.set_if_changed(0.75));
    drop(drag);
    assert_eq!(commits(&tracker), []);

    let drag = level.begin();
    assert!(level.set_if_changed(0.25));
    assert!(!level.set_if_changed(0.25));
    drop(drag);
    let dragged = Commit {
        before: 0.75,
        after: 0.25,
    };
    assert_eq!(commits(&tracker), [dragged]);
}

#[test]
fn an_equal_value_is_no_write_while_a_restore_applies_either() {
    let set = set();
    let name = Value::new(String::from("Init"), &set);
    name.set(String::from("Lead"));
    let writer = set.clock().writer();
    let _applying = writer.applying();
    assert!(!name.set_if_changed(String::from("Lead")));
    assert_eq!((name.changes(), name.read().origin), (1, Origin::User));
    assert!(name.set_if_changed(String::from("Pad")));
    assert_eq!((name.changes(), name.read().origin), (2, Origin::Restore));
}

#[test]
fn a_value_that_isnt_equal_to_itself_is_written_at_every_call() {
    let set = set();
    let level = Value::new(f32::NAN, &set);
    assert!(level.set_if_changed(f32::NAN));
    assert!(level.set_if_changed(f32::NAN));
    assert_eq!(level.changes(), 2);
}

#[test]
fn of_two_threads_that_write_one_value_only_one_writes_it() {
    const ROUNDS: u64 = 2_000;
    let set = set();
    let value = Value::new(0_u64, &set);
    let start = Barrier::new(2);
    let wrote = AtomicU64::new(0);
    let race = || {
        for round in 1..=ROUNDS {
            start.wait();
            if value.set_if_changed(round) {
                wrote.fetch_add(1, Ordering::Relaxed);
            }
        }
    };
    std::thread::scope(|scope| {
        scope.spawn(race);
        scope.spawn(race);
    });
    assert_eq!((value.changes(), wrote.into_inner()), (ROUNDS, ROUNDS));
}

#[test]
fn an_untracked_gesture_keeps_one_change_over_any_number_of_loads() {
    let set = set();
    let writer = set.clock().writer();
    let held = Arc::new(());
    let value = Value::new(Arc::clone(&held), &set);
    let load = || {
        let _applying = writer.applying();
        value.set(Arc::clone(&held));
    };
    let drag = value.begin();
    for _ in 0..10 {
        drag.set(Arc::clone(&held));
        load();
        value.set_from(Arc::clone(&held), Origin::Host);
        load();
    }
    // This one, the value's own, and the one that the change started from.
    assert_eq!(Arc::strong_count(&held), 3);
    drop(drag);
    assert_eq!(Arc::strong_count(&held), 2);
}

#[test]
fn a_gesture_tracked_after_a_load_is_one_change_from_the_loaded_value() {
    let set = set();
    let writer = set.clock().writer();
    let level = Value::new(0, &set);
    let drag = level.begin();
    drag.set(1);
    {
        let _applying = writer.applying();
        level.set(2);
    }
    drag.set(3);
    let tracker = level.take_tracker().expect("untracked");
    assert_eq!(commits(&tracker), [], "the gesture is still open");
    drag.set(4);
    drop(drag);
    let dragged = Commit {
        before: 2,
        after: 4,
    };
    assert_eq!(commits(&tracker), [dragged]);
}
