//! A ring of the parameters that wait for another thread, which the audio
//! thread fills without waiting or allocating.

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

use crate::ParamId;

/// The ids of the parameters that wait, in the order that they were put in.
///
/// It has at least one slot for each parameter. The owner keeps a flag for
/// each one that says whether it waits here, sets the flag before
/// [`push`](Self::push), and clears it after [`take`](Self::take). So the
/// ring holds each id at most once and never fills. Any thread may push, and
/// one thread at a time takes.
#[derive(Debug)]
pub(crate) struct Ring {
    /// Each id is stored as one more than its value, and 0 is an empty slot.
    /// Their number is a power of two, so a place finds its slot without a
    /// division.
    slots: Box<[AtomicU32]>,
    /// The next place to push to, counted from the start.
    tail: AtomicUsize,
    /// The next place to take from, counted as the tail is. Only the thread
    /// that takes writes it.
    head: AtomicUsize,
}

impl Ring {
    pub(crate) fn new(len: usize) -> Self {
        let slots = len.next_power_of_two();
        Ring {
            slots: (0..slots).map(|_| AtomicU32::new(0)).collect(),
            tail: AtomicUsize::new(0),
            head: AtomicUsize::new(0),
        }
    }

    /// Puts `id` in, whose flag the caller has just set. It is wait-free and
    /// allocates nothing, on any thread.
    pub(crate) fn push(&self, id: ParamId) {
        // Acquire and release, so that with two writers each ticket comes
        // after the flag that its writer set, and a ring of a slot for each
        // parameter has room for every ticket that has not been taken.
        let ticket = self.tail.fetch_add(1, Ordering::AcqRel);
        if let Some(slot) = self.slot(ticket) {
            // A read-modify-write, not a store. Loom 0.7.2 can lose a plain
            // store racing one on the same atomic.
            slot.swap(id.raw().wrapping_add(1), Ordering::Release);
        }
    }

    /// Returns the next place to push to, which bounds what one pass of the
    /// thread that takes finds, so it takes each parameter at most once.
    pub(crate) fn end(&self) -> usize {
        self.tail.load(Ordering::Relaxed)
    }

    /// Returns whether nothing waits.
    pub(crate) fn is_empty(&self) -> bool {
        self.head.load(Ordering::Relaxed) == self.end()
    }

    /// Takes the first id, or `None` once everything before `end` is taken,
    /// or while the next writer has taken its place and not yet filled it.
    pub(crate) fn take(&self, end: usize) -> Option<ParamId> {
        let head = self.head.load(Ordering::Relaxed);
        if head == end {
            return None;
        }
        let slot = self.slot(head)?;
        // A load first, so a quiet tick writes nothing.
        if slot.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let raw = slot.swap(0, Ordering::Acquire);
        let id = ParamId::from_raw(raw.checked_sub(1)?);
        self.head.store(head.wrapping_add(1), Ordering::Relaxed);
        Some(id)
    }

    fn slot(&self, place: usize) -> Option<&AtomicU32> {
        // The number of slots is never 0, so nothing wraps.
        let mask = self.slots.len().wrapping_sub(1);
        self.slots.get(place & mask)
    }
}
