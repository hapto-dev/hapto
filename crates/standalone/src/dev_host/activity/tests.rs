//! The Activity log stamps each entry from the run's start, numbers them so
//! the page takes each once, keeps them in time order, and keeps the latest.

use std::time::{Duration, Instant};

use hapto_midi_devices::Direction;

use super::{Activity, KEPT, What};
use crate::dev_host::format::Call;
use crate::dev_host::midi::Seen;

#[test]
fn entries_are_stamped_from_the_start_and_numbered_in_order() {
    let start = Instant::now();
    let mut log = Activity::new(start);
    assert_eq!(log.last(), 0);
    let begin = Call::edit("beginEdit", Some("Gain"), None);
    log.calls(vec![begin.clone()], start + Duration::from_millis(5));
    log.note("reactivated".into(), start + Duration::from_millis(9));
    let entries: Vec<_> = log.since(0).cloned().collect();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        (entries[0].number, entries[0].at),
        (1, Duration::from_millis(5))
    );
    assert_eq!(entries[0].what, What::Call(begin));
    assert_eq!(entries[1].what, What::Note("reactivated".into()));
    assert_eq!(log.since(1).count(), 1, "after the first");
    assert_eq!(log.since(log.last()).count(), 0);
}

#[test]
fn the_log_keeps_the_latest_entries() {
    let start = Instant::now();
    let mut log = Activity::new(start);
    for _ in 0..KEPT + 5 {
        log.note("blocks".into(), start);
    }
    let numbers: Vec<u64> = log.since(0).map(|entry| entry.number).collect();
    assert_eq!(numbers.len(), KEPT);
    assert_eq!(numbers.first(), Some(&6));
    assert_eq!(log.last(), u64::try_from(KEPT + 5).expect("small"));
}

#[test]
fn a_midi_message_is_stamped_when_it_played_but_never_before_the_entry_before_it() {
    let start = Instant::now();
    let mut log = Activity::new(start);
    let words = [0x2090_3C40, 0, 0, 0];
    let seen = |ms, frame, direction| Seen {
        direction,
        at: start + Duration::from_millis(ms),
        frame,
        words,
    };
    let first = seen(7, 3, Direction::Input);
    log.midi(vec![first, seen(4, 0, Direction::Output)]);
    log.note("reactivated".into(), start + Duration::from_millis(9));
    let entries: Vec<_> = log.since(0).cloned().collect();
    let at: Vec<u64> = entries
        .iter()
        .map(|entry| u64::try_from(entry.at.as_millis()).expect("small"))
        .collect();
    assert_eq!(at, [7, 7, 9], "the second message played earlier");
    assert_eq!(entries[0].what, What::Midi(first));
    assert!(
        matches!(
            entries[1].what,
            What::Midi(Seen {
                direction: Direction::Output,
                ..
            })
        ),
        "{:?}",
        entries[1].what
    );
}
