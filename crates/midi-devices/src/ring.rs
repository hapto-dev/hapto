//! A ring of timestamped entries with one producer and one consumer, between
//! a device's thread and the audio thread.
//!
//! Its slots are atomics, so neither side waits, locks or allocates, and no
//! `unsafe` is needed. An input's device pushes and the audio thread takes,
//! and an output's audio thread pushes and its device takes.
//!
//! Each entry carries a [`Mark`], so the consumer reads what happened between
//! two entries at its place in the stream:
//!
//! - a loss, when the producer dropped one or more entries just before it
//!   for lack of room;
//! - a new device, when the producer was [renewed](Producer::renew) since
//!   the entry before;
//! - a close, an entry that holds no packet and says that the device closed.
//!
//! A loss with no entry after it shows once the ring is empty, through
//! [`Consumer::take_loss_at_end`]. While entries still wait ahead of it,
//! [`Consumer::has_loss_at_end`] says that it is there and takes nothing.

// A panic on the audio path ends the app's audio, so indexing, unwrap,
// expect, panic and unchecked arithmetic are denied. A provably safe site
// gives its reason in an `#[expect]`.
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
use loom::sync::Arc;
#[cfg(loom)]
use loom::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
#[cfg(not(loom))]
use std::sync::Arc;
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::Instant;

/// One entry: its timestamp, its packet and its mark.
struct Slot {
    at: AtomicU64,
    words: [AtomicU32; 4],
    /// The entry's [`Mark`], packed.
    mark: AtomicU64,
}

struct Ring {
    slots: Box<[Slot]>,
    /// The slot count minus one. The count is a power of two.
    mask: usize,
    /// Entries written so far, wrapping. Only the producer stores it.
    head: AtomicUsize,
    /// Entries taken so far, wrapping. Only the consumer stores it.
    tail: AtomicUsize,
    /// Entries dropped for lack of room, counted only by the producer.
    no_room: AtomicU64,
    /// Messages that the consumer dropped itself, which only it counts.
    consumer_dropped: AtomicU64,
    /// Messages that the consumer dropped because MIDI 1.0 has no message
    /// for them, which only it counts.
    untranslated: AtomicU64,
    /// Whether a device takes from the ring now. An output's producer pushes
    /// only then.
    reading: AtomicBool,
}

impl Ring {
    fn dropped(&self) -> u64 {
        let no_room = self.no_room.load(Ordering::Relaxed);
        no_room.saturating_add(self.consumer_dropped.load(Ordering::Relaxed))
    }
}

/// What an entry says about the stream up to it: the device that pushed it,
/// how many entries the producer had dropped by then, and whether it is a
/// close.
///
/// Two entries' marks differ only where something happened between them,
/// which [`lost_since`](Self::lost_since) and
/// [`renewed_since`](Self::renewed_since) tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Mark {
    /// The device's number among those that have pushed, in 31 bits.
    generation: u32,
    /// The entries that the producer had dropped, wrapping.
    drops: u32,
    /// Whether the entry says that its device closed, and holds no packet.
    close: bool,
}

impl Mark {
    /// The bits that a generation takes, below the close's.
    const GENERATIONS: u32 = u32::MAX >> 1;
    const CLOSE: u32 = !Self::GENERATIONS;

    fn pack(self) -> u64 {
        let close = if self.close { Self::CLOSE } else { 0 };
        let high = self.generation & Self::GENERATIONS | close;
        u64::from(high).wrapping_shl(32) | u64::from(self.drops)
    }

    fn unpack(packed: u64) -> Mark {
        let high = packed.wrapping_shr(32) as u32;
        Mark {
            generation: high & Self::GENERATIONS,
            drops: packed as u32,
            close: high & Self::CLOSE != 0,
        }
    }

    /// Returns whether the producer dropped an entry after the one marked
    /// `before` and before this one.
    pub(crate) fn lost_since(self, before: Mark) -> bool {
        self.drops != before.drops
    }

    /// Returns whether a new device took the producer after the entry
    /// marked `before` and before this one.
    pub(crate) fn renewed_since(self, before: Mark) -> bool {
        self.generation != before.generation
    }

    /// Returns whether the entry says that its device closed, and so holds
    /// no packet.
    pub(crate) fn is_close(self) -> bool {
        self.close
    }
}

/// An entry as the consumer reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    /// When it came, or when it is due.
    pub(crate) at: Instant,
    /// The packet, or zeros for a close.
    pub(crate) words: [u32; 4],
    pub(crate) mark: Mark,
}

/// Makes a ring with room for at least `room` entries, and at least one.
pub(crate) fn ring(room: usize) -> (Producer, Consumer) {
    let count = room.max(1).next_power_of_two();
    let slots = (0..count)
        .map(|_| Slot {
            at: AtomicU64::new(0),
            words: std::array::from_fn(|_| AtomicU32::new(0)),
            mark: AtomicU64::new(0),
        })
        .collect();
    let ring = Arc::new(Ring {
        slots,
        mask: count.saturating_sub(1),
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        no_room: AtomicU64::new(0),
        consumer_dropped: AtomicU64::new(0),
        untranslated: AtomicU64::new(0),
        reading: AtomicBool::new(false),
    });
    let producer = Producer {
        ring: Arc::clone(&ring),
        mark: Mark::default(),
    };
    let consumer = Consumer {
        ring,
        last: Mark::default(),
    };
    (producer, consumer)
}

/// The pushing end, used by an input's device or an output's audio thread.
pub(crate) struct Producer {
    ring: Arc<Ring>,
    /// The mark of the next entry: the device that pushes now and the
    /// entries dropped so far.
    mark: Mark,
}

impl Producer {
    /// Adds a packet stamped `at`, or drops and counts it if the ring is full.
    ///
    /// Thread: the producer's. Allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn push(&mut self, at: Instant, words: [u32; 4]) {
        self.enter(at, words, false);
    }

    /// Adds an entry stamped `at` that says the device closed, after every
    /// packet it pushed, or drops and counts it if the ring is full, which
    /// the consumer then reads as a loss.
    ///
    /// Thread: the producer's, once the device pushes no more.
    pub(crate) fn close(&mut self, at: Instant) {
        self.enter(at, [0; 4], true);
    }

    fn enter(&mut self, at: Instant, words: [u32; 4], close: bool) {
        let ring = &*self.ring;
        let head = ring.head.load(Ordering::Relaxed);
        // Acquire, so the consumer has finished reading every slot below the
        // tail it stored, and writing one can't tear its read.
        let tail = ring.tail.load(Ordering::Acquire);
        let Some(slot) = ring.slots.get(head & ring.mask) else {
            return;
        };
        if head.wrapping_sub(tail) > ring.mask {
            // Release, so a consumer that reads the new count and then finds
            // the ring empty has read every entry pushed before the drop.
            ring.no_room.fetch_add(1, Ordering::Release);
            self.mark.drops = self.mark.drops.wrapping_add(1);
            return;
        }
        slot.at.store(at.nanos(), Ordering::Relaxed);
        for (word, &value) in slot.words.iter().zip(&words) {
            word.store(value, Ordering::Relaxed);
        }
        let mark = Mark { close, ..self.mark };
        slot.mark.store(mark.pack(), Ordering::Relaxed);
        // Release, so a consumer that sees the new head also sees the slot.
        ring.head.store(head.wrapping_add(1), Ordering::Release);
    }

    /// Returns how many entries the ring has room for.
    #[cfg(any(hapto_backend, test))]
    pub(crate) fn capacity(&self) -> usize {
        self.ring.slots.len()
    }

    /// Returns how many entries wait to be taken, or more if the consumer
    /// takes some meanwhile.
    ///
    /// Thread: the producer's.
    #[cfg(any(hapto_backend, test))]
    pub(crate) fn len(&self) -> usize {
        let ring = &*self.ring;
        // Nothing is read behind the tail here, so it needs no ordering.
        let tail = ring.tail.load(Ordering::Relaxed);
        ring.head.load(Ordering::Relaxed).wrapping_sub(tail)
    }

    /// Marks that a new device pushes from now on, so the consumer reads its
    /// first entry as a new device's.
    ///
    /// Thread: main, before the device gets the producer.
    pub(crate) fn renew(&mut self) {
        self.mark.generation = self.mark.generation.wrapping_add(1) & Mark::GENERATIONS;
    }

    /// Returns whether a device takes from the ring now.
    ///
    /// Thread: the producer's.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn is_read(&self) -> bool {
        self.ring.reading.load(Ordering::Acquire)
    }

    /// Returns how many entries have been dropped, counted as in
    /// [`Consumer::dropped`].
    pub(crate) fn dropped(&self) -> u64 {
        self.ring.dropped()
    }

    /// Returns how many messages the consumer dropped because MIDI 1.0 has no
    /// message for them.
    pub(crate) fn untranslated(&self) -> u64 {
        self.ring.untranslated.load(Ordering::Relaxed)
    }
}

/// The taking end, used by the audio thread for an input and by the device
/// for an output.
pub(crate) struct Consumer {
    ring: Arc<Ring>,
    /// The mark of the last entry taken.
    last: Mark,
}

impl Consumer {
    /// Sets whether a device takes from the ring from now on.
    pub(crate) fn set_reading(&self, reading: bool) {
        // Release, so a producer that sees the flag set sees the ring as the
        // device found it.
        self.ring.reading.store(reading, Ordering::Release);
    }

    /// Marks the ring as read until the returned guard drops.
    ///
    /// A device's thread holds the guard, so the mark lasts until the thread
    /// ends, however it ends, and the writer never pushes into a ring that
    /// nobody reads.
    pub(crate) fn reading(&self) -> Reading {
        self.set_reading(true);
        Reading(Arc::clone(&self.ring))
    }

    /// Discards every waiting entry, because a device doesn't send what was
    /// pushed before it took the ring.
    pub(crate) fn clear(&mut self) {
        let ring = &*self.ring;
        // Acquire and release as in `pop`, for every slot at once.
        let head = ring.head.load(Ordering::Acquire);
        ring.tail.store(head, Ordering::Release);
        // The drops behind the discarded entries are no loss to the device
        // that takes the ring now.
        self.last.drops = ring.no_room.load(Ordering::Acquire) as u32;
    }

    /// Counts a message that the consumer dropped itself, such as one that
    /// the device refused or a SysEx that it couldn't send whole.
    ///
    /// [`dropped`](Self::dropped) includes these.
    #[cfg_attr(
        all(not(hapto_backend), not(test)),
        expect(
            dead_code,
            reason = "only a backend's output counts what it drops, and this system has none"
        )
    )]
    pub(crate) fn count_dropped(&self) {
        self.ring.consumer_dropped.fetch_add(1, Ordering::Relaxed);
    }

    /// Counts `count` messages that the consumer dropped because MIDI 1.0
    /// has no message for them.
    #[cfg_attr(
        all(not(hapto_backend), not(test)),
        expect(
            dead_code,
            reason = "only a backend's output downgrades, and this system has none"
        )
    )]
    pub(crate) fn count_untranslated(&self, count: u32) {
        if count > 0 {
            let untranslated = &self.ring.untranslated;
            untranslated.fetch_add(u64::from(count), Ordering::Relaxed);
        }
    }

    /// Returns the oldest entry not taken yet.
    ///
    /// Thread: the consumer's.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn peek(&self) -> Option<Entry> {
        self.peek_at(0)
    }

    /// Returns the entry `index` places after the oldest, or `None` past the
    /// last.
    ///
    /// Thread: the consumer's.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn peek_at(&self, index: usize) -> Option<Entry> {
        if index >= self.len() {
            return None;
        }
        let ring = &*self.ring;
        let at = ring.tail.load(Ordering::Relaxed).wrapping_add(index);
        let slot = ring.slots.get(at & ring.mask)?;
        Some(Entry {
            at: Instant::from_nanos(slot.at.load(Ordering::Relaxed)),
            words: slot
                .words
                .each_ref()
                .map(|word| word.load(Ordering::Relaxed)),
            mark: Mark::unpack(slot.mark.load(Ordering::Relaxed)),
        })
    }

    /// Takes the entry that [`peek`](Self::peek) returns, or returns `None`
    /// if the ring is empty.
    ///
    /// Thread: the consumer's.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn pop(&mut self) -> Option<Entry> {
        let entry = self.peek()?;
        let ring = &*self.ring;
        let tail = ring.tail.load(Ordering::Relaxed);
        // Release, after the read, because a producer that sees the new tail
        // may reuse the slot.
        ring.tail.store(tail.wrapping_add(1), Ordering::Release);
        self.last = entry.mark;
        Some(entry)
    }

    /// Returns the mark of the last entry taken, which the next entry's mark
    /// is read against.
    ///
    /// Thread: the consumer's.
    pub(crate) fn last(&self) -> Mark {
        self.last
    }

    /// Returns whether the producer dropped entries after the last one taken
    /// and pushed none since, and if so, takes that loss, so it is told once.
    ///
    /// A loss with an entry after it is that entry's mark instead.
    ///
    /// Thread: the consumer's. Allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn take_loss_at_end(&mut self) -> bool {
        // Acquire, before the length, so an empty ring means that every
        // entry pushed before these drops has been taken.
        let drops = self.ring.no_room.load(Ordering::Acquire) as u32;
        if drops == self.last.drops || self.len() > 0 {
            return false;
        }
        self.last.drops = drops;
        true
    }

    /// Returns whether the producer dropped entries after the newest entry
    /// that waits, or after the last one taken when none waits, and takes
    /// nothing.
    ///
    /// The producer may push or drop meanwhile. That never changes how a
    /// loss is told, because only an entry's mark and
    /// [`take_loss_at_end`](Self::take_loss_at_end) tell one, so a wrong
    /// answer costs only timing. A drop during this call can be missed, and
    /// the next call finds it. An entry pushed after the caller last looked
    /// at the ring counts as the newest, so a drop after that entry answers
    /// `true` though the caller never saw the entry.
    ///
    /// Thread: the consumer's. Allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn has_loss_at_end(&self) -> bool {
        // Acquire, before the length, as in `take_loss_at_end`, so every
        // entry pushed before these drops can be read.
        let drops = self.ring.no_room.load(Ordering::Acquire) as u32;
        let newest = self
            .len()
            .checked_sub(1)
            .and_then(|index| self.peek_at(index));
        drops != newest.map_or(self.last, |entry| entry.mark).drops
    }

    /// Returns how many entries wait to be taken.
    ///
    /// Thread: the consumer's.
    pub(crate) fn len(&self) -> usize {
        let ring = &*self.ring;
        let tail = ring.tail.load(Ordering::Relaxed);
        // Acquire pairs with the producer's release of the head, so every
        // entry counted can be read.
        ring.head.load(Ordering::Acquire).wrapping_sub(tail)
    }

    /// Returns how many entries the ring holds at most.
    pub(crate) fn capacity(&self) -> usize {
        self.ring.slots.len()
    }

    /// Returns how many entries found no room, plus how many messages the
    /// consumer dropped itself.
    pub(crate) fn dropped(&self) -> u64 {
        self.ring.dropped()
    }
}

/// The guard that [`Consumer::reading`] returns, which marks the ring as
/// read until it drops.
pub(crate) struct Reading(Arc<Ring>);

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.reading.store(false, Ordering::Release);
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    fn packet(tag: u32) -> [u32; 4] {
        [0x2090_3C00 | tag, 0, 0, 0]
    }

    fn tag(entry: &Entry) -> u32 {
        entry.words[0] & 0x7F
    }

    #[test]
    fn packets_come_out_in_order_and_past_the_room_are_counted() {
        let (mut producer, mut consumer) = ring(3);
        for tag in 0..6 {
            producer.push(Instant::from_nanos(u64::from(tag)), packet(tag));
        }
        // Room for 3 rounds up to 4.
        let mut taken = Vec::new();
        while let Some(entry) = consumer.pop() {
            taken.push((entry.at.nanos(), tag(&entry)));
        }
        assert_eq!(taken, [(0, 0), (1, 1), (2, 2), (3, 3)]);
        assert_eq!(consumer.dropped(), 2);
        // Once taken, the room is free again, round the end of the slots.
        for tag in 10..14 {
            producer.push(Instant::from_nanos(u64::from(tag)), packet(tag));
        }
        let mut again = 0;
        while consumer.peek().is_some() {
            consumer.pop();
            again += 1;
        }
        assert_eq!((again, consumer.dropped()), (4, 2));
    }

    #[test]
    fn what_found_no_room_is_counted_apart_from_what_the_consumer_dropped() {
        let (mut producer, consumer) = ring(1);
        producer.push(Instant::from_nanos(0), packet(0));
        producer.push(Instant::from_nanos(1), packet(1));
        consumer.count_dropped();
        consumer.count_untranslated(3);
        assert_eq!((consumer.dropped(), producer.dropped()), (2, 2));
        assert_eq!(producer.untranslated(), 3, "counted apart");
    }

    #[test]
    fn the_entry_after_a_loss_is_marked_and_the_others_are_not() {
        let (mut producer, mut consumer) = ring(2);
        for tag in 0..4 {
            producer.push(Instant::from_nanos(u64::from(tag)), packet(tag));
        }
        // 2 and 3 found no room.
        let first = consumer.pop().expect("0");
        assert!(!first.mark.lost_since(Mark::default()));
        producer.push(Instant::from_nanos(4), packet(4));
        let before = consumer.last();
        let second = consumer.pop().expect("1");
        assert!(!second.mark.lost_since(before), "1 came before the loss");
        let before = consumer.last();
        let third = consumer.pop().expect("4");
        assert_eq!(tag(&third), 4);
        assert!(third.mark.lost_since(before), "2 and 3 were lost before 4");
        assert!(!consumer.take_loss_at_end(), "told at 4 already");
    }

    #[test]
    fn a_loss_with_nothing_after_it_is_told_once_the_ring_is_empty() {
        let (mut producer, mut consumer) = ring(1);
        producer.push(Instant::from_nanos(0), packet(0));
        producer.push(Instant::from_nanos(1), packet(1));
        assert!(!consumer.take_loss_at_end(), "0 waits ahead of the loss");
        consumer.pop();
        assert!(consumer.take_loss_at_end());
        assert!(!consumer.take_loss_at_end(), "once");
        // The next entry carries the same count, so it reads as no loss.
        producer.push(Instant::from_nanos(2), packet(2));
        let before = consumer.last();
        let next = consumer.pop().expect("2");
        assert!(!next.mark.lost_since(before));
    }

    #[test]
    fn a_new_devices_first_entry_and_a_close_are_marked_at_their_places() {
        let (mut producer, mut consumer) = ring(8);
        producer.push(Instant::from_nanos(0), packet(0));
        producer.close(Instant::from_nanos(1));
        producer.renew();
        producer.push(Instant::from_nanos(2), packet(2));
        let old = consumer.pop().expect("the old device's packet");
        let close = consumer.pop().expect("its close");
        assert!(close.mark.is_close() && !close.mark.renewed_since(old.mark));
        assert_eq!((close.at.nanos(), close.words), (1, [0; 4]));
        let new = consumer.pop().expect("the new device's packet");
        assert!(new.mark.renewed_since(close.mark) && !new.mark.is_close());
        assert_eq!(tag(&new), 2);
    }

    #[test]
    fn a_mark_packs_every_generation_count_and_close() {
        let marks = [
            Mark::default(),
            Mark {
                generation: Mark::GENERATIONS,
                drops: u32::MAX,
                close: true,
            },
            Mark {
                generation: 5,
                drops: 7,
                close: false,
            },
        ];
        for mark in marks {
            assert_eq!(Mark::unpack(mark.pack()), mark);
        }
    }

    #[test]
    fn a_peek_reaches_every_entry_waiting_and_no_further() {
        let (mut producer, consumer) = ring(4);
        for tag in 0..3 {
            producer.push(Instant::from_nanos(u64::from(tag)), packet(tag));
        }
        let tags: Vec<u32> = (0..5)
            .filter_map(|index| consumer.peek_at(index))
            .map(|entry| tag(&entry))
            .collect();
        assert_eq!(tags, [0, 1, 2]);
        assert_eq!((consumer.len(), consumer.capacity()), (3, 4));
    }

    #[test]
    fn a_clear_takes_every_entry_waiting_and_reading_is_told_across() {
        let (mut producer, mut consumer) = ring(4);
        assert!(!producer.is_read());
        consumer.set_reading(true);
        assert!(producer.is_read());
        for tag in 0..3 {
            producer.push(Instant::from_nanos(u64::from(tag)), packet(tag));
        }
        consumer.clear();
        assert_eq!(consumer.len(), 0);
        consumer.count_dropped();
        assert_eq!(consumer.dropped(), 1);
        producer.push(Instant::from_nanos(9), packet(9));
        assert_eq!(consumer.peek().map(|entry| entry.at.nanos()), Some(9));
    }

    #[test]
    fn the_drops_behind_a_clear_are_no_loss_to_the_next_device() {
        let (mut producer, mut consumer) = ring(1);
        producer.push(Instant::from_nanos(0), packet(0));
        producer.push(Instant::from_nanos(1), packet(1));
        consumer.clear();
        assert!(!consumer.take_loss_at_end());
        producer.push(Instant::from_nanos(2), packet(2));
        let before = consumer.last();
        let next = consumer.pop().expect("2");
        assert!(!next.mark.lost_since(before));
    }

    #[test]
    fn a_ring_is_read_while_its_guard_lives_however_its_thread_ends() {
        let (producer, consumer) = ring(2);
        let reading = consumer.reading();
        assert!(producer.is_read());
        drop(reading);
        assert!(!producer.is_read());
        let failed = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _reading = consumer.reading();
                    panic!("the device's thread fails");
                })
                .join()
        });
        assert!(failed.is_err());
        assert!(!producer.is_read(), "let go as the thread unwound");
    }

    #[test]
    fn a_pop_with_nothing_there_takes_nothing() {
        let (mut producer, mut consumer) = ring(2);
        consumer.pop();
        producer.push(Instant::from_nanos(7), packet(1));
        assert_eq!(consumer.peek().map(|entry| entry.at.nanos()), Some(7));
    }
}

#[cfg(all(test, loom))]
mod loom_models {
    use super::*;

    // Both sides of each model run on threads of their own, as a device's
    // and the audio thread do. Loom ran a model whose own thread read while
    // a spawned one pushed in one interleaving only, so it raced nothing.

    /// In every interleaving of pushes and takes, the audio thread takes a
    /// prefix of what was pushed, in order and whole, and the rest is counted
    /// as dropped.
    #[test]
    fn loom_the_audio_thread_takes_what_the_device_pushed_in_order_and_whole() {
        loom::model(|| {
            let (mut producer, mut consumer) = ring(2);
            let device = loom::thread::spawn(move || {
                for tag in 1..=3_u32 {
                    producer.push(Instant::from_nanos(u64::from(tag)), [tag, tag, tag, tag]);
                }
            });
            let audio = loom::thread::spawn(move || {
                let mut taken = Vec::new();
                for _ in 0..3 {
                    if let Some(entry) = consumer.peek() {
                        let [first, ..] = entry.words;
                        assert_eq!(entry.words, [first; 4], "a packet is never torn");
                        assert_eq!(entry.at.nanos(), u64::from(first));
                        taken.push(first);
                        consumer.pop();
                    }
                }
                (consumer, taken)
            });
            device.join().expect("the device's thread");
            let (mut consumer, mut taken) = audio.join().expect("the audio thread");
            while let Some(entry) = consumer.pop() {
                taken.push(entry.words[0]);
            }
            assert!(taken.windows(2).all(|pair| pair[0] < pair[1]), "{taken:?}");
            let dropped = usize::try_from(consumer.dropped()).expect("small");
            assert_eq!(taken.len() + dropped, 3);
        });
    }

    /// A clear racing the audio thread's pushes leaves whole packets, in the
    /// order they were pushed.
    #[test]
    fn loom_a_clear_racing_a_push_leaves_whole_packets_in_order() {
        loom::model(|| {
            let (mut producer, mut consumer) = ring(4);
            let audio = loom::thread::spawn(move || {
                for tag in 1..=2_u32 {
                    producer.push(Instant::from_nanos(u64::from(tag)), [tag; 4]);
                }
            });
            let device = loom::thread::spawn(move || {
                consumer.clear();
                consumer
            });
            audio.join().expect("the audio thread");
            let mut consumer = device.join().expect("the device's thread");
            let mut left = Vec::new();
            while let Some(entry) = consumer.pop() {
                let [first, ..] = entry.words;
                assert_eq!(entry.words, [first; 4], "a packet is never torn");
                assert_eq!(entry.at.nanos(), u64::from(first));
                left.push(first);
            }
            assert!(left.windows(2).all(|pair| pair[0] < pair[1]), "{left:?}");
            assert!(left.len() <= 2);
        });
    }

    /// While the device pushes more, every entry of a held SysEx that `len`
    /// counts reads whole and in order by index.
    #[test]
    fn loom_every_packet_the_length_counts_reads_whole_by_its_place() {
        loom::model(|| {
            let (mut producer, consumer) = ring(4);
            let device = loom::thread::spawn(move || {
                for tag in 1..=2_u32 {
                    producer.push(Instant::from_nanos(u64::from(tag)), [tag; 4]);
                }
            });
            let audio = loom::thread::spawn(move || {
                let counted = consumer.len();
                for index in 0..counted {
                    let entry = consumer.peek_at(index).expect("counted");
                    assert_eq!(entry.words, [u32::try_from(index + 1).expect("small"); 4]);
                }
            });
            device.join().expect("the device's thread");
            audio.join().expect("the audio thread");
        });
    }

    /// A reader that finds a new device's packet reads the new device's mark
    /// with it, so it starts the device's translation over first.
    #[test]
    fn loom_a_packet_a_new_device_pushed_comes_with_its_generation() {
        loom::model(|| {
            let (mut producer, consumer) = ring(2);
            let device = loom::thread::spawn(move || {
                producer.renew();
                producer.push(Instant::from_nanos(1), [1; 4]);
            });
            let audio = loom::thread::spawn(move || {
                if let Some(entry) = consumer.peek() {
                    assert!(entry.mark.renewed_since(Mark::default()));
                    assert_eq!(entry.words, [1; 4]);
                }
            });
            device.join().expect("the device's thread");
            audio.join().expect("the audio thread");
        });
    }

    /// In every interleaving, each loss is read once, at its place: on the
    /// first entry pushed after the entries that found no room, or once the
    /// ring is empty if none came after, and a close is read after every
    /// packet that its device pushed.
    #[test]
    fn loom_a_mark_is_read_with_the_entry_it_belongs_to() {
        loom::model(|| {
            let (mut producer, mut consumer) = ring(1);
            let device = loom::thread::spawn(move || {
                for tag in 1..=2_u32 {
                    producer.push(Instant::from_nanos(u64::from(tag)), [tag; 4]);
                }
                producer.close(Instant::from_nanos(3));
            });
            let audio = loom::thread::spawn(move || {
                let mut read = Vec::new();
                for _ in 0..2 {
                    take(&mut consumer, &mut read);
                }
                (consumer, read)
            });
            device.join().expect("the device's thread");
            let (mut consumer, mut read) = audio.join().expect("the audio thread");
            while take(&mut consumer, &mut read) {}
            // A loss is told, before an entry or at the end, exactly when an
            // entry is missing there.
            let (mut expected, mut told) = (1, false);
            for &event in &read {
                match event {
                    Some((tag, lost)) => {
                        assert_eq!(lost || told, tag != expected, "{read:?}");
                        (expected, told) = (tag + 1, false);
                    }
                    None => told = true,
                }
            }
            assert_eq!(told, expected != 4, "{read:?}");
            let entries = read.iter().flatten().count();
            let dropped = usize::try_from(consumer.dropped()).expect("small");
            assert_eq!(entries + dropped, 3, "{read:?}");
        });
    }

    /// Takes the next entry into `read`, as its tag (3 for a close) and
    /// whether a loss came before it, or with none waiting, a loss at the
    /// end as `None`. Returns whether an entry was there.
    fn take(consumer: &mut Consumer, read: &mut Vec<Option<(u32, bool)>>) -> bool {
        let before = consumer.last();
        if let Some(entry) = consumer.pop() {
            let tag = if entry.mark.is_close() {
                3
            } else {
                entry.words[0]
            };
            read.push(Some((tag, entry.mark.lost_since(before))));
            return true;
        }
        if consumer.take_loss_at_end() {
            read.push(None);
        }
        false
    }
}
