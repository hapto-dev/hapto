//! Plain values: what `Value::set_if_changed` writes, and what it leaves as
//! it was, and the `Arc` that a plain value keeps its value in.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, mpsc};

use hapto_params::{Commit, Origin, ParamSet, Tracker, Value};
use hapto_testkit::sync::PATIENCE;

fn set() -> Arc<ParamSet> {
    ParamSet::from_decls([]).expect("valid")
}

/// What the tracker's value did since the last call, with each value copied
/// out of the `Arc` that the commit shares with the value.
fn commits<T: Clone>(tracker: &Tracker<T>) -> Vec<Commit<T>> {
    tracker
        .take()
        .into_iter()
        .map(|stamped| match stamped.commit {
            Commit::Set { value, recorded } => Commit::Set {
                value: T::clone(&value),
                recorded,
            },
            Commit::Gesture { before, after } => Commit::Gesture {
                before: T::clone(&before),
                after: T::clone(&after),
            },
        })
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
    let written = Commit::Set {
        value: String::from("Lead"),
        recorded: true,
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
    commits(&tracker);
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
    let host = Commit::Set {
        value: 0.75,
        recorded: false,
    };
    assert_eq!(commits(&tracker), [host]);

    let drag = level.begin();
    assert!(level.set_if_changed(0.25));
    assert!(!level.set_if_changed(0.25));
    drop(drag);
    let dragged = Commit::Gesture {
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
fn a_value_made_or_written_in_an_arc_keeps_that_arc() {
    let set = set();
    let first = Arc::new(String::from("Init"));
    let name = Value::from_arc(Arc::clone(&first), &set);
    assert_eq!(name.with(std::ptr::from_ref), Arc::as_ptr(&first));
    assert_eq!(name.read().origin, Origin::Restore, "as `new` makes it");
    let second = Arc::new(String::from("Lead"));
    name.set_arc(Arc::clone(&second));
    assert_eq!(name.with(std::ptr::from_ref), Arc::as_ptr(&second));
    let reading = name.read();
    assert_eq!((reading.changes, reading.origin), (1, Origin::User));
    drop(name);
    assert_eq!(
        (Arc::strong_count(&first), Arc::strong_count(&second)),
        (1, 1),
        "the value let go of both"
    );
}

#[test]
fn a_read_by_reference_holds_no_lock_so_it_may_write_the_same_value() {
    let set = set();
    let name = Value::new(String::from("Lead"), &set);
    let (done, finished) = mpsc::channel();
    let reader = name.clone();
    // On a thread of its own, because a read that held the value's lock would
    // deadlock on the write. The test then fails and leaves the thread behind.
    let worker = std::thread::spawn(move || {
        let read = reader.with(|held| {
            reader.set(format!("{held} 2"));
            // The read goes on with the value it was lent.
            (held.clone(), reader.get())
        });
        let _ = done.send(read);
    });
    let read = finished.recv_timeout(PATIENCE);
    assert!(
        !matches!(read, Err(mpsc::RecvTimeoutError::Timeout)),
        "the read held the value's lock, so the write deadlocked"
    );
    if let Err(panic) = worker.join() {
        std::panic::resume_unwind(panic);
    }
    assert_eq!(
        read.expect("the read's result"),
        (String::from("Lead"), String::from("Lead 2"))
    );
    assert_eq!(name.changes(), 1);
}
