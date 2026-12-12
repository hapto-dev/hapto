//! The ring between the audio thread and the main thread: order, a full
//! ring, a whole push, and entries across threads.

use super::{Entry, Ring};

fn entry(number: u32) -> Entry {
    Entry {
        at: u64::from(number) * 1000,
        frame: number,
        incoming: number.is_multiple_of(2),
        words: [number, number + 1, number + 2, number + 3],
    }
}

#[test]
fn entries_come_out_in_the_order_they_went_in() {
    let ring = Ring::with_room(4);
    for number in 0..3 {
        assert!(ring.push(entry(number)));
    }
    assert_eq!(ring.pop(), Some(entry(0)));
    assert_eq!(ring.pop(), Some(entry(1)));
    assert_eq!(ring.pop(), Some(entry(2)));
    assert_eq!(ring.pop(), None, "the ring is empty");
}

#[test]
fn a_full_ring_refuses_an_entry_until_one_is_taken() {
    let ring = Ring::with_room(3);
    // Room for 3 rounds up to 4.
    for number in 0..4 {
        assert!(ring.push(entry(number)), "entry {number} fits");
    }
    assert!(!ring.push(entry(4)), "a fifth finds no room");
    assert_eq!(ring.pop(), Some(entry(0)));
    assert!(ring.push(entry(5)), "a slot that was taken is free again");
    let rest: Vec<Entry> = std::iter::from_fn(|| ring.pop()).collect();
    assert_eq!(rest, [entry(1), entry(2), entry(3), entry(5)]);
}

#[test]
fn a_whole_push_adds_every_entry_or_none() {
    let ring = Ring::with_room(4);
    assert!(ring.push(entry(0)));
    assert!(
        !ring.push_whole(&[entry(1), entry(2), entry(3), entry(4)]),
        "4 don't fit in 3"
    );
    assert_eq!(ring.waiting(), 1, "none of them went in");
    assert!(ring.push_whole(&[entry(1), entry(2), entry(3)]));
    assert_eq!(ring.waiting(), 4);
    let all: Vec<Entry> = std::iter::from_fn(|| ring.pop()).collect();
    assert_eq!(all, [entry(0), entry(1), entry(2), entry(3)]);
    assert_eq!(ring.waiting(), 0);
}

#[test]
fn entries_pushed_on_one_thread_arrive_whole_and_in_order_on_another() {
    let ring = Ring::with_room(64);
    let count = 10_000;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut number = 0;
            while number < count {
                if ring.push(entry(number)) {
                    number += 1;
                }
            }
        });
        let mut next = 0;
        while next < count {
            if let Some(taken) = ring.pop() {
                assert_eq!(taken, entry(next));
                next += 1;
            }
        }
    });
}
