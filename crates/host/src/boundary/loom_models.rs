use loom::cell::UnsafeCell;
use loom::sync::Arc;
use loom::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::queue::{Queue, Timed};
use super::{AudioSlot, MainThread, Refused};

/// A processor whose state loom tracks.
struct Held(UnsafeCell<u32>);

/// Unbound main-thread state as two threads' calls take it. A tick tries
/// once. Another call waits for it by trying again, as `lend_or_wait`
/// does. That call then borrows it again inside its own loan and drops
/// the outer loan first, as calls nested out of order would. Whatever
/// the interleaving, the two never touch it at once. The tick is refused
/// only because the other call has it, and the waiting call always gets
/// it. Once both are done, it is free.
#[test]
fn loom_unbound_state_is_lent_to_one_thread_at_a_time() {
    loom::model(|| {
        // SAFETY: a `u32` moves between threads freely.
        let main = Arc::new(unsafe { MainThread::unbound(UnsafeCell::new(0u32), &Duration::ZERO) });
        let other = Arc::clone(&main);
        let tick = loom::thread::spawn(move || match other.lend() {
            Ok(state) => {
                // SAFETY: the loan is the only holder.
                state.with_mut(|value| unsafe { *value += 1 });
                true
            }
            Err(refused) => {
                assert_eq!(refused, Refused::Lent, "never bound");
                false
            }
        });
        let outer = loop {
            match main.lend() {
                Ok(outer) => break outer,
                Err(refused) => {
                    assert_eq!(refused, Refused::Lent, "never bound");
                    loom::thread::yield_now();
                }
            }
        };
        let inner = main.lend().expect("lent again on its own thread");
        drop(outer);
        // SAFETY: the inner loan still holds it.
        inner.with_mut(|value| unsafe { *value += 10 });
        drop(inner);
        let ticked = tick.join().expect("the tick's thread");
        let state = main.lend().expect("free once both are done");
        // SAFETY: the loan is the only holder.
        let value = state.with(|value| unsafe { *value });
        assert_eq!(value, 10 + u32::from(ticked));
    });
}

/// State whose drop reads it, so loom sees a drop that races a loan, and
/// counts the drops.
struct Noted(UnsafeCell<u32>, Arc<AtomicUsize>);

impl Drop for Noted {
    fn drop(&mut self) {
        // SAFETY: `&mut self`, so no loan is left.
        let value = self.0.with(|value| unsafe { *value });
        assert!(value <= 11, "only the two loans wrote it");
        self.1.fetch_add(1, Ordering::Relaxed);
    }
}

/// Unbound main-thread state that two threads share, each taking a loan
/// and then letting go of its share. Whichever thread lets go last drops
/// the state there, the spawned one included. Whatever the interleaving,
/// the drop comes after both loans, never during one, and once.
#[test]
fn loom_unbound_state_drops_on_the_thread_that_lets_it_go_last() {
    loom::model(|| {
        let drops = Arc::new(AtomicUsize::new(0));
        let noted = Noted(UnsafeCell::new(0), Arc::clone(&drops));
        // SAFETY: a `u32` and an `Arc` move between threads freely.
        let main = Arc::new(unsafe { MainThread::unbound(noted, &Duration::ZERO) });
        let other = Arc::clone(&main);
        let thread = loom::thread::spawn(move || {
            if let Ok(state) = other.lend() {
                // SAFETY: the loan is the only holder.
                state.0.with_mut(|value| unsafe { *value += 1 });
            }
            // The last share, in some interleavings: the state drops here.
            drop(other);
        });
        if let Ok(state) = main.lend() {
            // SAFETY: the loan is the only holder.
            state.0.with_mut(|value| unsafe { *value += 10 });
        }
        drop(main);
        thread.join().expect("the other thread");
        assert_eq!(drops.load(Ordering::Relaxed), 1, "dropped once");
    });
}

/// The audio slot: a block's `try_hold` on the audio thread races an
/// activation's `hold` and replace on the main thread. Whatever the
/// interleaving, the two never hold it at once. The block's work lands
/// whole in the old processor, which the main thread gets back, or in
/// the new one. Or it lands nowhere, when the block found the slot held.
#[test]
fn loom_a_block_racing_an_activation_sees_one_whole_processor() {
    loom::model(|| {
        let slot = Arc::new(AudioSlot::new(Some(Held(UnsafeCell::new(1)))));
        let audio = Arc::clone(&slot);
        let block = loom::thread::spawn(move || {
            if let Some(mut held) = audio.try_hold()
                && let Some(processor) = held.as_mut()
            {
                // SAFETY: the guard is the only holder.
                processor.0.with_mut(|state| unsafe { *state += 10 });
            }
        });
        let old = slot.hold().replace(Held(UnsafeCell::new(2)));
        block.join().expect("the audio thread");

        let old = old.expect("the first processor");
        // SAFETY: the block let go before the main thread held it.
        let old = old.0.with(|state| unsafe { *state });
        let mut next = slot.try_hold().expect("free once both let go");
        let next = next.as_mut().expect("the new processor");
        // SAFETY: the guard is the only holder.
        let new = next.0.with(|state| unsafe { *state });
        assert!(
            matches!((old, new), (1, 2) | (11, 2) | (1, 12)),
            "old {old}, new {new}"
        );
    });
}

/// The room of the model's MIDI queue, small so that it fills in a few steps.
const ROOM: usize = 2;

/// The packet that producer `producer` pushes as its `index`th, with its
/// tag in the offset and in every word, so a torn packet shows.
fn tagged(producer: u32, index: u32) -> Timed {
    let tag = producer * 10 + index;
    Timed {
        offset: tag,
        words: [tag; 4],
    }
}

/// The MIDI queue, with room for two packets. This thread pushes two packets
/// and another pushes one, while the audio thread drains it once, and it is
/// drained again once all three are done. Whatever the interleaving, the first
/// packets that fit the room come out, every packet comes out whole and once,
/// this thread's packets come out in the order it pushed them, and each one
/// that found the queue full is counted as dropped. Then a queue filled past
/// its room on one thread counts the packet that found no room.
///
/// This thread pushes after it starts the others, so loom's first run drains
/// after every push, and its search then moves the drain earlier. Loom keeps
/// only the last access to each atomic, so a drain that ran first would be
/// hidden by the producer's own load of the slot before its store, and loom
/// would find no race to try.
///
/// Loom preempts a thread at most four times in one run. With no such bound it
/// explores thirty times as many interleavings, almost all of them repeats, and
/// still misses some, mostly ones where the other thread's packet goes in
/// first. Bounds of five to seven reach nothing that four doesn't. With loom's
/// own `Arc` the bounded search misses those too, and the `Arc` isn't under
/// test, so the queue is in the standard library's.
#[test]
fn loom_the_midi_queue_hands_each_packet_that_fits_over_once_and_in_order() {
    let mut model = loom::model::Builder::new();
    model.preemption_bound = Some(4);
    model.check(|| {
        let queue = std::sync::Arc::new(Queue::<ROOM>::new());
        let other = {
            let queue = std::sync::Arc::clone(&queue);
            loom::thread::spawn(move || queue.push(tagged(2, 1)))
        };
        let render = {
            let queue = std::sync::Arc::clone(&queue);
            loom::thread::spawn(move || {
                let mut taken = Vec::new();
                let dropped = queue.drain(|packet| taken.push(packet));
                (taken, dropped)
            })
        };
        for index in 1..=2 {
            queue.push(tagged(1, index));
        }
        other.join().expect("the other producer's thread");
        let (mut taken, mut dropped) = render.join().expect("the render thread");
        dropped += queue.drain(|packet| taken.push(packet));

        let tags: Vec<u32> = taken.iter().map(|packet| packet.offset).collect();
        for packet in &taken {
            let tag = packet.offset;
            assert!(
                [11, 12, 21].contains(&tag),
                "a packet that no thread pushed: {taken:?}"
            );
            assert_eq!(packet.words, [tag; 4], "torn: {taken:?}");
        }
        let first: Vec<u32> = tags.iter().copied().filter(|tag| tag / 10 == 1).collect();
        assert!(
            first.windows(2).all(|pair| pair[0] < pair[1]),
            "out of order or twice: {tags:?}"
        );
        assert!(
            tags.iter().filter(|&&tag| tag == 21).count() <= 1,
            "twice: {tags:?}"
        );
        assert!(taken.len() >= ROOM, "the room always fits: {tags:?}");
        assert_eq!(
            taken.len() + dropped as usize,
            3,
            "{tags:?} taken and {dropped} counted"
        );

        for index in 0..=ROOM as u32 {
            queue.push(tagged(3, index));
        }
        let mut count = 0;
        assert_eq!(queue.drain(|_| count += 1), 1, "one past the room");
        assert_eq!(count, ROOM);
    });
}

/// Asserts that `taken`, what one drain took, holds all of the pair that
/// producer 1 pushed whole, side by side and in order, or none of it, and that
/// every packet is whole.
fn assert_pair_is_whole(taken: &[Timed]) {
    for packet in taken {
        assert_eq!(packet.words, [packet.offset; 4], "torn: {taken:?}");
    }
    let tags: Vec<u32> = taken.iter().map(|packet| packet.offset).collect();
    let first = tags.iter().position(|&tag| tag == 11);
    let second = tags.iter().position(|&tag| tag == 12);
    assert_eq!(second, first.map(|index| index + 1), "split: {tags:?}");
}

/// The MIDI queue with room for three packets, whose slots have all held one
/// before. This thread pushes two packets whole and another pushes one, while
/// the audio thread drains it once, and it is drained again once all three are
/// done. Whatever the interleaving, all three come out once, and no drain takes
/// one of the two without the other or with the third between them.
///
/// This thread pushes last, as in the model above.
#[test]
fn loom_packets_pushed_whole_come_out_of_one_drain_side_by_side() {
    loom::model(|| {
        let queue = Arc::new(Queue::<3>::new());
        for index in 0..3 {
            queue.push(tagged(3, index));
        }
        queue.clear();
        let other = {
            let queue = Arc::clone(&queue);
            loom::thread::spawn(move || queue.push(tagged(2, 1)))
        };
        let audio = {
            let queue = Arc::clone(&queue);
            loom::thread::spawn(move || {
                let mut taken = Vec::new();
                queue.drain(|packet| taken.push(packet));
                taken
            })
        };
        let pair = [tagged(1, 1), tagged(1, 2)];
        assert!(queue.push_whole(&pair), "room for all three");
        other.join().expect("the other producer's thread");
        let taken = audio.join().expect("the audio thread");
        let mut rest = Vec::new();
        let dropped = queue.drain(|packet| rest.push(packet));

        assert_pair_is_whole(&taken);
        assert_pair_is_whole(&rest);
        let mut tags: Vec<u32> = taken
            .iter()
            .chain(&rest)
            .map(|packet| packet.offset)
            .collect();
        tags.sort_unstable();
        assert_eq!((tags, dropped), (vec![11, 12, 21], 0));
    });
}

/// The MIDI queue with room for three packets, one of which waits. Two threads
/// each push a packet that must leave a slot free. Whatever the interleaving,
/// one of the two finds room and the other none, and the slot that they leave
/// takes a push that may have it.
#[test]
fn loom_pushes_that_leave_a_slot_free_never_take_it_between_them() {
    loom::model(|| {
        let queue = Arc::new(Queue::<3>::new());
        queue.push(tagged(3, 1));
        let other = {
            let queue = Arc::clone(&queue);
            loom::thread::spawn(move || queue.push_whole_leaving(&[tagged(2, 1)], 1))
        };
        let pushed = queue.push_whole_leaving(&[tagged(1, 1)], 1);
        let other_pushed = other.join().expect("the other producer's thread");
        assert_ne!(pushed, other_pushed, "one of the two");
        assert!(queue.push_whole(&[tagged(3, 2)]), "the slot left free");

        let mut tags = Vec::new();
        queue.drain(|packet| tags.push(packet.offset));
        assert_eq!(tags, [31, if pushed { 11 } else { 21 }, 32]);
    });
}

/// The MIDI queue with room for two packets, full. One thread pushes two
/// packets whole while the audio thread drains the queue, and it is drained
/// again once both are done. Whatever the interleaving, the two that waited
/// come out first. Then both of the others come out if the push found room for
/// them, and neither does if it found none.
#[test]
fn loom_packets_pushed_whole_into_a_full_queue_go_in_together_or_not_at_all() {
    loom::model(|| {
        let queue = Arc::new(Queue::<ROOM>::new());
        for index in 1..=2 {
            queue.push(tagged(3, index));
        }
        let audio = {
            let queue = Arc::clone(&queue);
            loom::thread::spawn(move || {
                let mut taken = Vec::new();
                queue.drain(|packet| taken.push(packet));
                taken
            })
        };
        let producer = {
            let queue = Arc::clone(&queue);
            loom::thread::spawn(move || queue.push_whole(&[tagged(1, 1), tagged(1, 2)]))
        };
        let mut taken = audio.join().expect("the audio thread");
        let pushed = producer.join().expect("the producer's thread");
        queue.drain(|packet| taken.push(packet));

        assert_pair_is_whole(&taken);
        let tags: Vec<u32> = taken.iter().map(|packet| packet.offset).collect();
        let expected: &[u32] = if pushed { &[31, 32, 11, 12] } else { &[31, 32] };
        assert_eq!(tags, expected);
    });
}
