//! The [`Queue`] of MIDI packets that wait for another thread.
//!
//! What a plugin's [`MidiSender`](crate::MidiSender) sends waits in one for
//! the next block, and what an Audio Units host hands over between renders
//! waits in one for the next render. For a plugin with a MIDI-CI identity,
//! the MIDI-CI that a block takes out waits in one for the next tick, and the
//! replies and the profiles' changes wait in others for the next block.
//!
//! Each may come on any thread, so the queue takes packets from any number
//! of threads, and one thread at a time takes them out in order. Neither side
//! waits, locks or allocates, because each slot is claimed and published with
//! atomics, in the bounded queue that Dmitry Vyukov describes.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

#[cfg(loom)]
use loom::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// One packet and the frame of the next render or block that it is due at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timed {
    pub(crate) offset: u32,
    pub(crate) words: [u32; 4],
}

/// A slot of the queue.
struct Slot {
    /// The slot's sequence number. It equals a position when a producer may
    /// fill the slot for that position, and is one past it once filled.
    sequence: AtomicUsize,
    offset: AtomicU32,
    words: [AtomicU32; 4],
}

/// The MIDI that waits, `ROOM` packets at most.
///
/// The Audio Units exporter uses the default room, a plugin's
/// [`MidiSender`](crate::MidiSender) as much as a block takes, and MIDI-CI's
/// queues the room that `engine/midi_ci.rs` sets. A loom model uses a small
/// one so that it can fill the queue in a few steps.
pub(crate) struct Queue<const ROOM: usize = 4096> {
    slots: Box<[Slot]>,
    /// The next position a producer claims.
    tail: AtomicUsize,
    /// The next position the consumer takes.
    head: AtomicUsize,
    /// Packets that [`push`](Self::push) dropped because the queue was full.
    dropped: AtomicU32,
}

impl<const ROOM: usize> Queue<ROOM> {
    pub(crate) fn new() -> Self {
        // With one slot, a filled slot's sequence number would be the one
        // that the next push waits for, so the push would write over a
        // packet that no drain has taken.
        const { assert!(ROOM >= 2, "a queue needs room for two packets") };
        let slots = (0..ROOM)
            .map(|position| Slot {
                sequence: AtomicUsize::new(position),
                offset: AtomicU32::new(0),
                words: Default::default(),
            })
            .collect();
        Queue {
            slots,
            tail: AtomicUsize::new(0),
            head: AtomicUsize::new(0),
            dropped: AtomicU32::new(0),
        }
    }

    /// The slot that `position` uses.
    #[expect(
        clippy::indexing_slicing,
        clippy::arithmetic_side_effects,
        reason = "`new`, which builds every queue, checks that `ROOM` is above zero, and a position modulo `ROOM` is below the queue's `ROOM` slots"
    )]
    fn slot(&self, position: usize) -> &Slot {
        &self.slots[position % ROOM]
    }

    /// Adds a packet, or drops and counts it if the queue is full. Any
    /// thread.
    #[cfg_attr(
        not(any(hapto_au, test)),
        expect(
            dead_code,
            reason = "only the Audio Units exporter pushes one packet at a time"
        )
    )]
    pub(crate) fn push(&self, packet: Timed) {
        if !self.push_whole(&[packet]) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Adds all of `packets` so that no drain takes some without the rest, or
    /// adds none and returns `false` if the queue has no room for them all.
    /// Any thread.
    pub(crate) fn push_whole(&self, packets: &[Timed]) -> bool {
        self.push_whole_leaving(packets, 0)
    }

    /// Adds all of `packets` as [`push_whole`](Self::push_whole) does, but adds
    /// none and returns `false` unless `free` more slots stay free, for the
    /// pushes that may take them.
    pub(crate) fn push_whole_leaving(&self, packets: &[Timed], free: usize) -> bool {
        let Some(first) = self.claim(packets.len(), free) else {
            return false;
        };
        // The first packet is published last. A drain stops at a slot that
        // isn't published yet, so one that finds the first finds the rest.
        for (index, packet) in packets.iter().enumerate().rev() {
            let position = first.wrapping_add(index);
            let slot = self.slot(position);
            slot.offset.store(packet.offset, Ordering::Relaxed);
            for (word, value) in slot.words.iter().zip(packet.words) {
                word.store(value, Ordering::Relaxed);
            }
            slot.sequence
                .store(position.wrapping_add(1), Ordering::Release);
        }
        true
    }

    /// Claims `count` slots in a row for a producer to fill, and returns the
    /// first one's position, or `None` if that many and `free` more aren't
    /// free.
    fn claim(&self, count: usize, free: usize) -> Option<usize> {
        let needed = count.saturating_add(free);
        if needed > ROOM {
            return None;
        }
        let mut position = self.tail.load(Ordering::Relaxed);
        loop {
            // The drain frees the slots in order, so when the last of them is
            // free, so are the ones before it.
            let last = position.wrapping_add(needed.saturating_sub(1));
            // How far the slot's sequence number is from its position. Both
            // wrap, so the difference is read as signed.
            let ahead = self
                .slot(last)
                .sequence
                .load(Ordering::Acquire)
                .wrapping_sub(last)
                .cast_signed();
            if ahead == 0 {
                match self.tail.compare_exchange_weak(
                    position,
                    position.wrapping_add(count),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return Some(position),
                    Err(now) => position = now,
                }
            } else if ahead < 0 {
                // The slot still holds a packet from a lap ago, so the queue
                // is full.
                return None;
            } else {
                position = self.tail.load(Ordering::Relaxed);
            }
        }
    }

    /// Takes the packets that wait, in the order they came, and returns how
    /// many [`push`](Self::push) dropped since the last call.
    ///
    /// One thread at a time calls it. That is the thread that holds the
    /// render's buffers or the processor, or the main thread for the MIDI-CI
    /// that a block took out.
    pub(crate) fn drain(&self, each: impl FnMut(Timed)) -> u32 {
        self.drain_while(|_| true, each)
    }

    /// Takes the packets that wait, in the order they came, as
    /// [`drain`](Self::drain) does, but stops at the first packet for which
    /// `wanted` returns `false`. That packet and the rest stay, in order, for
    /// the next drain, so a drain that stops may take a push in part.
    pub(crate) fn drain_while(
        &self,
        mut wanted: impl FnMut(&Timed) -> bool,
        mut each: impl FnMut(Timed),
    ) -> u32 {
        let mut position = self.head.load(Ordering::Relaxed);
        // Read once, so a producer that keeps pushing can't keep the drain
        // from returning. The tail moves past all of a push at once, so a
        // drain that `wanted` doesn't stop takes no push in part.
        let end = self.tail.load(Ordering::Relaxed);
        while position != end {
            let Some(packet) = self.read(position) else {
                break;
            };
            // Before the slot is freed, so a packet that stays is never
            // written over.
            if !wanted(&packet) {
                break;
            }
            self.release(position);
            position = position.wrapping_add(1);
            each(packet);
        }
        self.head.store(position, Ordering::Relaxed);
        self.dropped.swap(0, Ordering::Relaxed)
    }

    /// Returns the packet at `position`, or `None` while no producer has
    /// published it. For the one thread that drains.
    fn read(&self, position: usize) -> Option<Timed> {
        let slot = self.slot(position);
        if slot.sequence.load(Ordering::Acquire) != position.wrapping_add(1) {
            return None;
        }
        Some(Timed {
            offset: slot.offset.load(Ordering::Relaxed),
            words: slot
                .words
                .each_ref()
                .map(|word| word.load(Ordering::Relaxed)),
        })
    }

    /// Frees the slot at `position` for a producer's push a lap later.
    fn release(&self, position: usize) {
        self.slot(position)
            .sequence
            .store(position.wrapping_add(ROOM), Ordering::Release);
    }

    /// Drops every waiting packet and resets the dropped count, as
    /// [`drain`](Self::drain) does.
    pub(crate) fn clear(&self) {
        self.drain(|_| {});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(offset: u32) -> Timed {
        Timed {
            offset,
            words: [0x2090_3C64, offset, 0, 0],
        }
    }

    #[test]
    fn packets_come_out_in_order_and_past_the_room_are_counted() {
        const ROOM: usize = 8;
        let queue = Queue::<ROOM>::new();
        for offset in 0..3 {
            queue.push(packet(offset));
        }
        let mut taken = Vec::new();
        assert_eq!(queue.drain(|packet| taken.push(packet)), 0);
        assert_eq!(taken, [packet(0), packet(1), packet(2)]);
        for offset in 0..ROOM as u32 + 5 {
            queue.push(packet(offset));
        }
        let mut count = 0;
        assert_eq!(queue.drain(|_| count += 1), 5);
        assert_eq!(count, ROOM);
    }

    #[test]
    fn a_cleared_queue_holds_nothing_and_counts_afresh() {
        let queue = Queue::<2>::new();
        for offset in 0..3 {
            queue.push(packet(offset));
        }
        queue.clear();
        let mut taken = Vec::new();
        assert_eq!(queue.drain(|packet| taken.push(packet)), 0);
        assert!(taken.is_empty());
    }

    #[test]
    fn producers_on_many_threads_lose_nothing_that_fits() {
        const EACH: u32 = if cfg!(miri) { 50 } else { 500 };
        let queue: Queue = Queue::new();
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let queue = &queue;
                scope.spawn(move || {
                    for offset in 0..EACH {
                        queue.push(packet(thread * 1000 + offset));
                    }
                });
            }
        });
        let mut offsets = Vec::new();
        assert_eq!(queue.drain(|packet| offsets.push(packet.offset)), 0);
        offsets.sort_unstable();
        let mut expected: Vec<u32> = (0..4)
            .flat_map(|thread| (0..EACH).map(move |offset| thread * 1000 + offset))
            .collect();
        expected.sort_unstable();
        assert_eq!(offsets, expected);
    }

    /// Takes what waits in `queue`.
    fn taken<const ROOM: usize>(queue: &Queue<ROOM>) -> Vec<Timed> {
        let mut taken = Vec::new();
        queue.drain(|packet| taken.push(packet));
        taken
    }

    #[test]
    fn packets_pushed_whole_go_in_together_or_not_at_all() {
        let queue = Queue::<4>::new();
        let packets: Vec<Timed> = (0..6).map(packet).collect();
        assert!(queue.push_whole(&packets[..3]));
        assert!(!queue.push_whole(&packets[3..5]), "room for one more");
        assert!(!queue.push_whole(&packets[..5]), "more than it ever holds");
        assert!(queue.push_whole(&packets[3..4]), "which fills it");
        assert_eq!(taken(&queue), packets[..4]);
        assert_eq!(queue.drain(|_| {}), 0, "only `push` counts");
    }

    #[test]
    fn a_push_that_leaves_slots_free_finds_no_room_in_them() {
        let queue = Queue::<4>::new();
        let packets: Vec<Timed> = (0..4).map(packet).collect();
        assert!(!queue.push_whole_leaving(&packets, 1), "never holds five");
        // The second time round, the slots start at the third.
        for lap in 0..2 {
            assert!(queue.push_whole_leaving(&packets[..2], 1), "lap {lap}");
            assert!(!queue.push_whole_leaving(&packets[2..], 1), "lap {lap}");
            assert!(queue.push_whole_leaving(&packets[2..3], 1), "lap {lap}");
            assert!(!queue.push_whole_leaving(&packets[3..], 1), "lap {lap}");
            assert!(queue.push_whole(&packets[3..]), "lap {lap}: the last slot");
            assert_eq!(taken(&queue), packets, "lap {lap}");
            queue.push(packet(8));
            queue.push(packet(9));
            queue.clear();
        }
    }

    #[test]
    fn packets_pushed_whole_go_round_the_end_of_the_slots() {
        let queue = Queue::<4>::new();
        let packets: Vec<Timed> = (0..4).map(packet).collect();
        // The next push starts at the third slot.
        assert!(queue.push_whole(&packets[..2]));
        queue.clear();
        assert!(queue.push_whole(&packets));
        assert_eq!(taken(&queue), packets);
    }

    #[test]
    fn a_drain_that_stops_leaves_the_rest_in_order_and_their_slots_taken() {
        let queue = Queue::<4>::new();
        let packets: Vec<Timed> = (0..4).map(packet).collect();
        assert!(queue.push_whole(&packets[..3]));
        let mut first = Vec::new();
        queue.drain_while(|packet| packet.offset < 1, |packet| first.push(packet));
        assert_eq!(first, packets[..1], "a push taken in part");
        // Two slots are free, and the two packets that stayed hold theirs.
        assert!(!queue.push_whole(&packets[..3]));
        assert!(queue.push_whole(&packets[3..]));
        let mut none = Vec::new();
        queue.drain_while(|_| false, |packet| none.push(packet));
        assert!(none.is_empty());
        assert_eq!(taken(&queue), packets[1..]);
    }

    #[test]
    fn a_drain_while_leaves_the_packet_that_it_refuses_and_those_after_it() {
        let queue = Queue::<4>::new();
        let packets: Vec<Timed> = (0..3).map(packet).collect();
        assert!(queue.push_whole(&packets));
        let mut first = Vec::new();
        queue.drain_while(
            |packet| {
                first.push(*packet);
                packet.offset == 0
            },
            |_| {},
        );
        assert_eq!(first, packets[..2], "the second, read and refused");
        // Room for one more beside the two that stay.
        assert!(queue.push_whole(&[packet(3), packet(4)]));
        assert!(!queue.push_whole(&[packet(5)]), "full");
        assert_eq!(taken(&queue), [packet(1), packet(2), packet(3), packet(4)]);
    }

    #[test]
    fn a_drain_stops_at_what_was_pushed_before_it_began() {
        let queue = Queue::<4>::new();
        let packets: Vec<Timed> = (0..4).map(packet).collect();
        queue.push(packet(9));
        let mut first = Vec::new();
        queue.drain(|packet| {
            first.push(packet);
            assert!(queue.push_whole(&packets), "the slot it took is free");
        });
        assert_eq!(first, [packet(9)], "none of the four pushed meanwhile");
        assert_eq!(taken(&queue), packets);
    }
}
