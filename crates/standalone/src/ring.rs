//! A ring of MIDI packets between the audio thread and the main thread,
//! with one producer and one consumer.
//!
//! Its slots are atomics, so neither side waits, locks or allocates, and no
//! `unsafe` is needed. The dev host's log runs from the audio thread to the
//! main thread, and its MIDI-CI tab's ring from the main thread to the audio
//! thread. The keyboard has one each way. Two audio threads never use one
//! ring at once, because the app drops a stream before it starts the next.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// One message: when its block started on the MIDI devices' clock, in
/// nanoseconds, its frame in the block, whether it went into the plugin, and
/// its packet. The dev host's log fills each field, and a ring that carries
/// packets alone reads only `words`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) at: u64,
    pub(crate) frame: u32,
    pub(crate) incoming: bool,
    pub(crate) words: [u32; 4],
}

/// One slot of the ring, which holds an [`Entry`].
#[derive(Debug, Default)]
struct Slot {
    at: AtomicU64,
    frame: AtomicU32,
    incoming: AtomicBool,
    words: [AtomicU32; 4],
}

/// The ring.
#[derive(Debug)]
pub(crate) struct Ring {
    slots: Box<[Slot]>,
    /// The slot count minus one. The count is a power of two.
    mask: usize,
    /// Entries pushed so far, wrapping. Only the producer stores it.
    head: AtomicUsize,
    /// Entries popped so far, wrapping. Only the consumer stores it.
    tail: AtomicUsize,
}

impl Ring {
    /// Makes a ring that holds at least `room` entries. Allocates.
    pub(crate) fn with_room(room: usize) -> Ring {
        let count = room.max(1).next_power_of_two();
        Ring {
            slots: (0..count).map(|_| Slot::default()).collect(),
            mask: count - 1,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Adds `entry`, or returns `false` if the ring is full.
    ///
    /// Thread: the producer's. Allocates nothing.
    pub(crate) fn push(&self, entry: Entry) -> bool {
        self.push_whole(&[entry])
    }

    /// Adds all of `entries`, or none and returns `false` if the ring lacks
    /// room for them all. One store of the head adds them, so the consumer
    /// never finds only part of them in the ring.
    ///
    /// Thread: the producer's. Allocates nothing.
    pub(crate) fn push_whole(&self, entries: &[Entry]) -> bool {
        let head = self.head.load(Ordering::Relaxed);
        // The consumer's store of `tail` follows its last read of a slot, so
        // a slot that it freed is never written while it is read.
        let tail = self.tail.load(Ordering::Acquire);
        let free = self.slots.len().saturating_sub(head.wrapping_sub(tail));
        if entries.len() > free {
            return false;
        }
        for (index, entry) in entries.iter().enumerate() {
            let Some(slot) = self.slots.get(head.wrapping_add(index) & self.mask) else {
                return false;
            };
            slot.at.store(entry.at, Ordering::Relaxed);
            slot.frame.store(entry.frame, Ordering::Relaxed);
            slot.incoming.store(entry.incoming, Ordering::Relaxed);
            for (word, value) in slot.words.iter().zip(entry.words) {
                word.store(value, Ordering::Relaxed);
            }
        }
        // The slots' writes happen before the consumer sees the new head.
        self.head
            .store(head.wrapping_add(entries.len()), Ordering::Release);
        true
    }

    /// Returns how many entries wait for the consumer.
    ///
    /// Thread: any. Allocates nothing.
    pub(crate) fn waiting(&self) -> usize {
        let tail = self.tail.load(Ordering::Acquire);
        let head = self.head.load(Ordering::Acquire);
        head.wrapping_sub(tail)
    }

    /// Takes the oldest entry, or returns `None` if the ring is empty.
    ///
    /// Thread: the consumer's. Allocates nothing.
    pub(crate) fn pop(&self) -> Option<Entry> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if tail == head {
            return None;
        }
        let slot = self.slots.get(tail & self.mask)?;
        let entry = Entry {
            at: slot.at.load(Ordering::Relaxed),
            frame: slot.frame.load(Ordering::Relaxed),
            incoming: slot.incoming.load(Ordering::Relaxed),
            words: slot
                .words
                .each_ref()
                .map(|word| word.load(Ordering::Relaxed)),
        };
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Some(entry)
    }
}
