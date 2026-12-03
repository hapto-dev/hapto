//! The MIDI that the host hands the component between renders, waiting for
//! the next render.
//!
//! A host may hand MIDI over on the render thread or on any other, so the
//! queue takes packets from any number of threads, and the thread that holds
//! the render's buffers takes them all out. Neither side waits, locks or
//! allocates, because each slot is claimed and published with atomics, in
//! the bounded queue that Dmitry Vyukov describes.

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

/// One packet and the frame of the next render that it is due at.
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

/// The MIDI waiting for the next render, `ROOM` packets at most. Past that a
/// packet is dropped and counted.
///
/// The Audio Units exporter uses the default room. A loom model uses a small
/// one so that it can fill the queue in a few steps.
pub(crate) struct Queue<const ROOM: usize = 4096> {
    slots: Box<[Slot]>,
    /// The next position a producer claims.
    tail: AtomicUsize,
    /// The next position the consumer takes.
    head: AtomicUsize,
    /// Packets dropped because the queue was full.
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
    pub(crate) fn push(&self, packet: Timed) {
        let mut position = self.tail.load(Ordering::Relaxed);
        loop {
            let slot = self.slot(position);
            // How far the slot's sequence number is from this position. Both
            // wrap, so the difference is read as signed.
            let ahead = slot
                .sequence
                .load(Ordering::Acquire)
                .wrapping_sub(position)
                .cast_signed();
            if ahead == 0 {
                match self.tail.compare_exchange_weak(
                    position,
                    position.wrapping_add(1),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        slot.offset.store(packet.offset, Ordering::Relaxed);
                        for (word, value) in slot.words.iter().zip(packet.words) {
                            word.store(value, Ordering::Relaxed);
                        }
                        slot.sequence
                            .store(position.wrapping_add(1), Ordering::Release);
                        return;
                    }
                    Err(now) => position = now,
                }
            } else if ahead < 0 {
                // The slot still holds a packet from a lap ago, so the queue
                // is full.
                self.dropped.fetch_add(1, Ordering::Relaxed);
                return;
            } else {
                position = self.tail.load(Ordering::Relaxed);
            }
        }
    }

    /// Takes every packet that waits, in the order it came, and returns how
    /// many were dropped since the last call. Only the thread that holds the
    /// render's buffers calls it, so there is one consumer at a time.
    pub(crate) fn drain(&self, mut each: impl FnMut(Timed)) -> u32 {
        let mut position = self.head.load(Ordering::Relaxed);
        loop {
            let slot = self.slot(position);
            if slot.sequence.load(Ordering::Acquire) != position.wrapping_add(1) {
                break;
            }
            let packet = Timed {
                offset: slot.offset.load(Ordering::Relaxed),
                words: slot
                    .words
                    .each_ref()
                    .map(|word| word.load(Ordering::Relaxed)),
            };
            slot.sequence
                .store(position.wrapping_add(ROOM), Ordering::Release);
            position = position.wrapping_add(1);
            each(packet);
        }
        self.head.store(position, Ordering::Relaxed);
        self.dropped.swap(0, Ordering::Relaxed)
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
        let queue: Queue = Queue::new();
        std::thread::scope(|scope| {
            for thread in 0..4 {
                let queue = &queue;
                scope.spawn(move || {
                    for offset in 0..500 {
                        queue.push(packet(thread * 1000 + offset));
                    }
                });
            }
        });
        let mut offsets = Vec::new();
        assert_eq!(queue.drain(|packet| offsets.push(packet.offset)), 0);
        offsets.sort_unstable();
        let mut expected: Vec<u32> = (0..4)
            .flat_map(|thread| (0..500).map(move |offset| thread * 1000 + offset))
            .collect();
        expected.sort_unstable();
        assert_eq!(offsets, expected);
    }
}
