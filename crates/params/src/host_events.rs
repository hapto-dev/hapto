//! What edits tell the host, from the UI thread to the format exporter's
//! drain, and the parameter writes made on the audio thread that the drain
//! tells the host as bursts.
//!
//! Each parameter has one atomic word of flags and one value cell, so the
//! queue holds at most one entry per parameter, never fills, and never leaves
//! the host with a begin and no end. The drain neither locks nor allocates, so
//! CLAP can drain it on the audio thread and VST3 on the UI thread.
//!
//! A load drops the value that it replaces, so a drain that comes after the
//! load never tells the host a value that the load has overwritten. An edit's
//! store and its entry here, and a load's drop and its store, each happen
//! under the `RestoreClock`'s lock, so one of the two comes wholly before the
//! other.
//!
//! A write from the audio thread that the host hears, a relayed write, keeps
//! the change count that it published, and sets a flag in the parameter's
//! word. The write that sets the flag also puts the parameter's id in a ring,
//! which holds each id at most once and so never fills. The drain takes the
//! ids from the ring, so it finds what the audio thread wrote without scanning
//! every parameter, and tells the host the store's value when the newest
//! write to it was a relayed one.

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

use std::sync::Arc;

#[cfg(loom)]
use loom::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::set::cell;
use crate::{HostEvent, ParamId, ParamSet, audio_thread};

/// How many main-thread ticks with no new value end a relayed burst, about a
/// second at Hapto's 60 ticks a second. A controller turned slowly, a step
/// every quarter of a second, stays one gesture.
pub const RELAY_IDLE_TICKS: u32 = 60;

/// A gesture the host has been told of is open now.
const OPEN: u32 = 1;
/// A gesture opened since the last drain.
const OPENED: u32 = 1 << 1;
/// A value was written since the last drain.
const VALUE: u32 = 1 << 2;
/// A relayed write waits in the ring for the drain.
const RELAY: u32 = 1 << 3;
/// The host hears a relayed burst of the parameter now, so a shell whose host
/// sends each told value back ignores the host's writes of it meanwhile.
const TELLING: u32 = 1 << 4;

/// The producer side, inside the parameter set.
#[derive(Debug)]
pub(crate) struct HostQueue {
    flags: Box<[AtomicU32]>,
    values: Box<[AtomicU32]>,
    /// Some flag was set since the last drain, so an idle drain is one swap
    /// that finds it clear.
    dirty: AtomicBool,
    rescan: AtomicBool,
    /// A parameter the set does not list was written as an edit, which no
    /// entry here tells the host.
    unlisted: AtomicBool,
    /// Whether a [`HostEventDrain`] is alive: there is one per set, so a
    /// second take gives `None` until it drops.
    drain_alive: AtomicBool,
    /// The change count of each parameter's newest relayed write, the largest
    /// of them, so two writers on two threads leave the newer one's.
    relayed: Box<[AtomicU64]>,
    /// The ids of the parameters whose relayed write waits, each one more
    /// than its id, in the order that they were first written, or 0 where
    /// none is. One slot per parameter, and an id is in it only while its
    /// flag says so, so it never fills.
    ring: Box<[AtomicU32]>,
    /// The writers' next place in the ring, counted from the start.
    ring_tail: AtomicUsize,
    /// The drain's next place in the ring, counted as the tail is. Only the
    /// one drain alive reads and writes it, and a later drain goes on from
    /// it.
    ring_head: AtomicUsize,
}

impl HostQueue {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            flags: (0..len).map(|_| AtomicU32::new(0)).collect(),
            values: (0..len).map(|_| AtomicU32::new(0)).collect(),
            dirty: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            unlisted: AtomicBool::new(false),
            drain_alive: AtomicBool::new(false),
            relayed: (0..len).map(|_| AtomicU64::new(0)).collect(),
            ring: (0..len).map(|_| AtomicU32::new(0)).collect(),
            ring_tail: AtomicUsize::new(0),
            ring_head: AtomicUsize::new(0),
        }
    }

    /// The host hears a begin before the gesture's first value.
    pub(crate) fn begin(&self, id: ParamId) {
        cell(&self.flags, id).fetch_or(OPEN | OPENED, Ordering::Release);
        self.mark_dirty();
    }

    /// `value` is the snapped value, in real units. The caller holds off
    /// loads, as [`drop_replaced`](Self::drop_replaced) says.
    pub(crate) fn value(&self, id: ParamId, value: f32) {
        cell(&self.values, id).store(value.to_bits(), Ordering::Relaxed);
        cell(&self.flags, id).fetch_or(VALUE, Ordering::Release);
        self.mark_dirty();
    }

    /// Drops the value that waits for the drain, and the begin that waits with
    /// it, if a load is about to replace the value with another, `loaded`.
    /// The drain still hands out a begin for a gesture that is open when it
    /// runs or that writes again, and an end for each begin that it has handed
    /// out.
    ///
    /// The caller holds off other loads and edits
    /// ([`RestoreReader::hold_loads`](crate::RestoreReader::hold_loads)) from
    /// this call until it has stored `loaded`. So the value that waits here is
    /// older than the load, and an edit made after the load waits as usual.
    pub(crate) fn drop_replaced(&self, id: ParamId, loaded: f32) {
        // All relaxed. An edit writes the cell and its flag under the same
        // lock, and a drain that has read the load's change count, which the
        // caller publishes with a release after this, finds the value dropped.
        let flags = cell(&self.flags, id);
        if flags.load(Ordering::Relaxed) & VALUE == 0 {
            return;
        }
        let waiting = f32::from_bits(cell(&self.values, id).load(Ordering::Relaxed));
        if waiting != loaded {
            flags.fetch_and(!(OPENED | VALUE), Ordering::Relaxed);
        }
    }

    /// The host hears an end after the gesture's last value.
    pub(crate) fn end(&self, id: ParamId) {
        cell(&self.flags, id).fetch_and(!OPEN, Ordering::Release);
        self.mark_dirty();
    }

    /// A read-modify-write, not a store, as the drain's swap is. Loom 0.7.2
    /// can lose a plain store racing an RMW on the same atomic
    /// and report an outcome the memory model forbids.
    ///
    /// Release here, with acquire on the drain's swap, makes the flags set
    /// before the mark happen before the drain's reads of them. A drain that
    /// clears the mark therefore sees every flag behind it. Without them its
    /// read of a flag could come first in that flag's order, and the event
    /// would wait until a later write marks the queue again.
    fn mark_dirty(&self) {
        self.dirty.swap(true, Ordering::Release);
    }

    /// A sync asks the host to re-read every value. Called after the
    /// sync's store, so a reader that takes the request sees the value.
    pub(crate) fn request_rescan(&self) {
        self.rescan.store(true, Ordering::Release);
    }

    pub(crate) fn take_rescan(&self) -> bool {
        self.rescan.swap(false, Ordering::AcqRel)
    }

    /// An edit wrote a parameter the set does not list. Called after the
    /// edit's store, as a rescan is asked for, so a reader that takes the
    /// mark and then saves writes the value.
    pub(crate) fn mark_unlisted(&self) {
        self.unlisted.store(true, Ordering::Release);
    }

    pub(crate) fn take_unlisted(&self) -> bool {
        self.unlisted.swap(false, Ordering::AcqRel)
    }

    /// Keeps `changes`, the count that a write of the parameter published,
    /// for the host to hear that write at the next drain, and puts the
    /// parameter in the ring unless it waits there already. Wait-free and
    /// allocation-free, from any thread, the audio thread included.
    ///
    /// The count's store comes before the flag's release, and the drain
    /// clears the flag before it reads the count. So a write that finds the
    /// flag set is still read by the drain that clears it.
    pub(crate) fn relay(&self, id: ParamId, changes: u64) {
        cell(&self.relayed, id).fetch_max(changes, Ordering::AcqRel);
        let before = cell(&self.flags, id).fetch_or(RELAY, Ordering::AcqRel);
        if before & RELAY != 0 {
            return;
        }
        // Acquire and release, so that with two writers each ticket comes
        // after the flag that its writer set, and a ring of one slot for each
        // parameter has room for every ticket that no drain has taken.
        let ticket = self.ring_tail.fetch_add(1, Ordering::AcqRel);
        if let Some(slot) = ticket
            .checked_rem(self.ring.len())
            .and_then(|at| self.ring.get(at))
        {
            // A read-modify-write, not a store, as `mark_dirty` explains.
            slot.swap(id.raw().wrapping_add(1), Ordering::Release);
        }
    }

    /// Whether the host hears a relayed burst of the parameter now.
    pub(crate) fn telling(&self, id: ParamId) -> bool {
        cell(&self.flags, id).load(Ordering::Acquire) & TELLING != 0
    }

    /// Marks whether the host hears a relayed burst of the parameter now.
    fn set_telling(&self, id: ParamId, telling: bool) {
        let flags = cell(&self.flags, id);
        if telling {
            flags.fetch_or(TELLING, Ordering::AcqRel);
        } else {
            flags.fetch_and(!TELLING, Ordering::AcqRel);
        }
    }

    /// Whether a gesture is open on the parameter.
    fn held(&self, id: ParamId) -> bool {
        cell(&self.flags, id).load(Ordering::Acquire) & OPEN != 0
    }

    /// Where the writers' next place in the ring is now, which bounds what a
    /// drain takes, so it takes each parameter at most once.
    fn ring_end(&self) -> usize {
        self.ring_tail.load(Ordering::Relaxed)
    }

    /// Takes the parameter at the head of the ring and the change count of its
    /// newest relayed write, or `None` once the head is at `end`, while the
    /// ring is empty, or while the next writer has taken its place and not yet
    /// filled it.
    fn take_relayed(&self, end: usize) -> Option<(ParamId, u64)> {
        let head = self.ring_head.load(Ordering::Relaxed);
        if head == end {
            return None;
        }
        let slot = head
            .checked_rem(self.ring.len())
            .and_then(|at| self.ring.get(at))?;
        // A load first, so a quiet tick writes nothing.
        if slot.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let raw = slot.swap(0, Ordering::Acquire);
        let id = ParamId::from_raw(raw.checked_sub(1)?);
        self.ring_head
            .store(head.wrapping_add(1), Ordering::Relaxed);
        // Cleared before the value is read, so a write after this puts the
        // parameter in the ring again.
        cell(&self.flags, id).fetch_and(!RELAY, Ordering::AcqRel);
        let changes = cell(&self.relayed, id).load(Ordering::Acquire);
        Some((id, changes))
    }
}

/// Where a relayed burst stands for one parameter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Burst {
    /// No relayed write is recent.
    #[default]
    None,
    /// The host hears each value, inside a gesture that the burst began.
    Telling,
    /// The user held the parameter when the burst began, or took hold of it
    /// since, so the host hears nothing more of it.
    Skipped,
}

/// One parameter's relayed burst, while it lasts.
#[derive(Debug, Clone, Copy, Default)]
struct Relayed {
    burst: Burst,
    /// Ticks since the burst's last value.
    quiet: u32,
    /// Whether a value came since the last tick.
    fresh: bool,
}

/// The format exporter's drain of what edits tell the host. One per
/// [`ParamSet`].
///
/// Each parameter reaches the host as balanced, non-overlapping begin and end
/// pairs with values only inside them, whatever happened between two drains:
/// values coalesce to the latest, and a gesture that closed and reopened
/// between two drains stays one bracket. Before dropping the drain,
/// [`finish`](Self::finish) it, so the host hears an end for every bracket it
/// heard begin.
///
/// # Panics
///
/// In a build with `debug_assertions`, dropping it panics while the thread
/// holds an [`audio_thread`] mark, or while the host
/// has heard a begin with no end: [`finish`](Self::finish) it first.
///
/// # Examples
///
/// ```
/// use hapto_params::{HostEvent, Kind, ParamDecl, ParamSet};
///
/// let set = ParamSet::from_decls([
///     ParamDecl::new("gain", "Gain", Kind::continuous(-60.0, 12.0, 0.1, None), 0.0),
/// ])?;
/// let gain = set.id("gain").expect("declared above");
/// let ui = set.take_ui().expect("the first UI handle");
///
/// let mut drain = set.take_host_event_drain().expect("the first drain");
/// assert!(set.take_host_event_drain().is_none()); // one per set
///
/// let drag = ui.begin(gain);
/// drag.write(-6.0);
/// let mut heard = Vec::new();
/// drain.drain(|event| heard.push(event));
/// assert_eq!(heard.len(), 2); // a begin and the value; the drag has not ended
///
/// // The host stops listening mid-drag: it still hears the end.
/// drain.finish(|event| heard.push(event));
/// assert_eq!(heard.last(), Some(&HostEvent::End(gain)));
/// drop(drag);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug)]
pub struct HostEventDrain {
    set: Arc<ParamSet>,
    /// Which parameters the host has heard a begin for and no end.
    host_open: Box<[bool]>,
    /// Each parameter's relayed burst.
    relayed: Box<[Relayed]>,
    /// The parameters with a relayed burst, so a tick ages only those. Its
    /// room is the set's length, so it never grows.
    bursts: Vec<ParamId>,
}

impl HostEventDrain {
    pub(crate) fn new(set: &Arc<ParamSet>) -> Option<Self> {
        let queue = set.host();
        if queue.drain_alive.swap(true, Ordering::AcqRel) {
            return None;
        }
        // What happened before this drain existed is stale for its host.
        // A gesture open now still reaches it as a begin at the first drain,
        // which scans every parameter even if an earlier drain took the
        // dirty mark. The relayed writes waiting are taken and dropped, which
        // leaves the ring and the flags in step.
        for flags in &queue.flags {
            flags.fetch_and(OPEN | RELAY, Ordering::AcqRel);
        }
        let end = queue.ring_end();
        while queue.take_relayed(end).is_some() {}
        queue.mark_dirty();
        Some(Self {
            set: Arc::clone(set),
            host_open: vec![false; set.len()].into_boxed_slice(),
            relayed: vec![Relayed::default(); set.len()].into_boxed_slice(),
            bursts: Vec::with_capacity(set.len()),
        })
    }

    /// Hands every event since the last drain to `emit`, per parameter in
    /// order: a begin, the latest value, an end. It is wait-free and allocates
    /// nothing itself, so it may run on the audio thread if `emit` neither
    /// blocks nor allocates.
    ///
    /// It hands out the relayed writes too
    /// ([`AudioParams::edit`](crate::AudioParams::edit)): each burst of them
    /// reaches the host as one gesture, a begin and then the newest value at
    /// each drain, and [`tick`](Self::tick) ends it. A relayed write that a
    /// later write replaced, such as the user's or a sync, is dropped. The
    /// host hears nothing of a burst that begins while a gesture
    /// is open on the parameter, or of the rest of one when a gesture opens,
    /// and the gesture's own end ends the bracket.
    ///
    /// The host never hears an edit's value that a load has replaced
    /// ([`Load::restore`](crate::Load::restore)), unless the load is on another
    /// thread and this has already taken the value. It hears nothing of a
    /// gesture that wrote only such values since the last drain and has closed,
    /// or only its end if it has heard the begin. An edit made after the load
    /// is handed out as any other.
    ///
    /// If `emit` panics, the edits' events it has not yet returned from stay
    /// queued: the next drain hands them out, so the host still hears a
    /// balanced bracket. [`HostEventDrain`] shows it called.
    pub fn drain(&mut self, mut emit: impl FnMut(HostEvent)) {
        self.drain_edits(&mut emit);
        self.drain_relayed(&mut emit);
    }

    /// Counts one main-thread tick for each relayed burst, and ends a burst,
    /// with the host's end, at the [`RELAY_IDLE_TICKS`]th tick since its last
    /// value. The engine calls it once per tick, after
    /// [`drain`](Self::drain), which may run more often. A burst never ends
    /// while nothing calls it.
    pub fn tick(&mut self, mut emit: impl FnMut(HostEvent)) {
        let queue = self.set.host();
        let (states, host_open) = (&mut self.relayed, &mut self.host_open);
        self.bursts.retain(|&id| {
            let (Some(relayed), Some(host_open)) =
                (states.get_mut(id.index()), host_open.get_mut(id.index()))
            else {
                return false;
            };
            if std::mem::take(&mut relayed.fresh) {
                return true;
            }
            relayed.quiet = relayed.quiet.saturating_add(1);
            if relayed.quiet < RELAY_IDLE_TICKS {
                return true;
            }
            if relayed.burst == Burst::Telling {
                queue.set_telling(id, false);
                emit(HostEvent::End(id));
                *host_open = false;
            }
            *relayed = Relayed::default();
            false
        });
    }

    /// Ends every relayed burst at once, with the host's end for each one
    /// that it heard begin, as when nothing will tick the instance again.
    pub fn end_bursts(&mut self, mut emit: impl FnMut(HostEvent)) {
        let queue = self.set.host();
        for id in self.bursts.drain(..) {
            let (Some(relayed), Some(host_open)) = (
                self.relayed.get_mut(id.index()),
                self.host_open.get_mut(id.index()),
            ) else {
                continue;
            };
            if relayed.burst == Burst::Telling {
                queue.set_telling(id, false);
                if !queue.held(id) {
                    emit(HostEvent::End(id));
                    *host_open = false;
                }
            }
            *relayed = Relayed::default();
        }
    }

    /// The edits' part of [`drain`](Self::drain), which runs only when an
    /// edit marked the queue.
    fn drain_edits(&mut self, emit: &mut impl FnMut(HostEvent)) {
        let queue = self.set.host();
        if !queue.dirty.swap(false, Ordering::Acquire) {
            return;
        }
        let mut unwind = Requeue {
            queue,
            index: 0,
            unemitted: 0,
            armed: true,
        };
        let cells = queue.flags.iter().zip(&queue.values);
        let open_and_relayed = self.host_open.iter_mut().zip(self.relayed.iter_mut());
        for (index, ((host_open, relayed), (flag, stored))) in
            open_and_relayed.zip(cells).enumerate()
        {
            let id = ParamId::from_index(index);
            unwind.index = index;
            if !*host_open {
                // Relaxed, because the take below acquires what it hands out.
                // A flag set after this load marks the queue again, so the
                // next drain finds it.
                if flag.load(Ordering::Relaxed) & (OPEN | OPENED | VALUE) == 0 {
                    continue;
                }
                emit(HostEvent::Begin(id));
                *host_open = true;
            }
            // Taken only once the host has heard the begin, because a load may
            // drop the value until then, even from inside that call.
            let flags = flag.fetch_and(OPEN | RELAY | TELLING, Ordering::AcqRel);
            // A gesture that opens stops the host hearing a relayed burst,
            // and the gesture's own end ends the bracket. A value alone is a
            // gesture's too, whose opening a load dropped with the value
            // before it.
            if relayed.burst == Burst::Telling && flags & (OPEN | OPENED | VALUE) != 0 {
                relayed.burst = Burst::Skipped;
                flag.fetch_and(!TELLING, Ordering::AcqRel);
            }
            if flags & VALUE != 0 {
                unwind.unemitted = VALUE;
                let real = f32::from_bits(stored.load(Ordering::Relaxed));
                emit(HostEvent::Value {
                    id,
                    normalized: self.set.decl(id).kind.normalize(real),
                });
                unwind.unemitted = 0;
            }
            if flags & OPEN == 0 && relayed.burst != Burst::Telling {
                emit(HostEvent::End(id));
                *host_open = false;
            }
        }
        unwind.armed = false;
    }

    /// The relayed part of [`drain`](Self::drain): the values that the audio
    /// thread wrote since the last drain.
    ///
    /// It runs after the edits' part, which has opened the host's bracket for
    /// every gesture open now and stopped telling the host each burst that one
    /// met. So a burst that's telling never meets a gesture.
    fn drain_relayed(&mut self, emit: &mut impl FnMut(HostEvent)) {
        let queue = self.set.host();
        // A parameter written again while this runs waits for the next drain.
        let end = queue.ring_end();
        while let Some((id, changes)) = queue.take_relayed(end) {
            // Another write came after it, such as the user's or a sync, and
            // a host that sends a told value back would undo that one.
            let reading = self.set.read(id);
            if reading.changes != changes {
                continue;
            }
            let value = reading.value;
            let (Some(relayed), Some(host_open)) = (
                self.relayed.get_mut(id.index()),
                self.host_open.get_mut(id.index()),
            ) else {
                continue;
            };
            if relayed.burst == Burst::None {
                // The user may hold it after a finish ended the host's
                // bracket.
                if *host_open || queue.held(id) {
                    relayed.burst = Burst::Skipped;
                } else {
                    emit(HostEvent::Begin(id));
                    *host_open = true;
                    relayed.burst = Burst::Telling;
                    queue.set_telling(id, true);
                }
                self.bursts.push(id);
            }
            // Looked at again, because a load may replace the value from inside
            // the host's begin.
            if relayed.burst == Burst::Telling && self.set.read(id).changes == changes {
                emit(HostEvent::Value {
                    id,
                    normalized: self.set.decl(id).kind.normalize(value),
                });
            }
            relayed.quiet = 0;
            relayed.fresh = true;
        }
    }
}

/// Puts back what a drain took but has not finished handing out, if the
/// drain unwinds. The parameter it was on keeps its unemitted flags, and the
/// queue is marked dirty so the parameters after it are scanned again.
struct Requeue<'a> {
    queue: &'a HostQueue,
    index: usize,
    unemitted: u32,
    armed: bool,
}

impl Drop for Requeue<'_> {
    fn drop(&mut self) {
        if self.armed {
            if let Some(flag) = self.queue.flags.get(self.index)
                && self.unemitted != 0
            {
                flag.fetch_or(self.unemitted, Ordering::Release);
            }
            self.queue.mark_dirty();
        }
    }
}

impl HostEventDrain {
    /// Drains, then ends every bracket the host still has open.
    ///
    /// The exporter calls it when the host stops listening (a CLAP deactivate,
    /// a VST3 disconnect), so the host never holds a begin with no end.
    /// [`HostEventDrain`] shows it after a drag the host stopped hearing.
    pub fn finish(&mut self, mut emit: impl FnMut(HostEvent)) {
        self.drain(&mut emit);
        let queue = self.set.host();
        for id in self.bursts.drain(..) {
            if let Some(relayed) = self.relayed.get_mut(id.index()) {
                *relayed = Relayed::default();
            }
            queue.set_telling(id, false);
        }
        for (index, host_open) in self.host_open.iter_mut().enumerate() {
            if *host_open {
                emit(HostEvent::End(ParamId::from_index(index)));
                *host_open = false;
            }
        }
    }
}

impl Drop for HostEventDrain {
    fn drop(&mut self) {
        audio_thread::assert_not_here("dropping a HostEventDrain");
        debug_assert!(
            std::thread::panicking() || self.host_open.iter().all(|open| !open),
            "a host event drain dropped with a bracket open; call finish first"
        );
        self.set.host().drain_alive.store(false, Ordering::Release);
    }
}

#[cfg(all(test, loom))]
mod loom_models {
    use std::sync::Arc;

    use crate::{HostEvent, Kind, ParamDecl, ParamId, ParamSetBuilder};

    /// The parameters' host event queue: a gesture on the UI thread races
    /// the exporter's drain. Whatever the interleaving, the host hears one
    /// balanced bracket with values only inside it, ending on the gesture's
    /// last value.
    #[test]
    fn loom_a_drain_racing_a_gesture_hears_one_balanced_bracket() {
        loom::model(|| {
            let mut builder = ParamSetBuilder::new();
            builder
                .add(ParamDecl::new("p", "p", Kind::Bool, 0.0))
                .expect("valid");
            let set = builder.build();
            let mut drain = set.take_host_event_drain().expect("the first drain");
            let producer = Arc::clone(&set);
            let thread = loom::thread::spawn(move || {
                let id = ParamId::from_index(0);
                producer.host().begin(id);
                producer.host().value(id, 1.0);
                producer.host().end(id);
            });
            let mut events = Vec::new();
            drain.drain(|event| events.push(event));
            thread.join().expect("the UI thread");
            drain.drain(|event| events.push(event));
            // Both drains have heard everything, so finishing closes nothing.
            drain.finish(|event| panic!("finish closed a bracket the drains left open: {event:?}"));

            let mut open = false;
            for event in &events {
                match event {
                    HostEvent::Begin(_) => {
                        assert!(!open, "a begin inside a bracket: {events:?}");
                        open = true;
                    }
                    HostEvent::Value { .. } => assert!(open, "a value outside: {events:?}"),
                    HostEvent::End(_) => {
                        assert!(open, "an end with no begin: {events:?}");
                        open = false;
                    }
                }
            }
            let last = events.iter().rev().find_map(|event| match event {
                HostEvent::Value { normalized, .. } => Some(*normalized),
                _ => None,
            });
            assert_eq!(last, Some(1.0), "{events:?}");
            assert!(!open);
        });
    }

    /// The audio thread edits three parameters, one of them twice, while the
    /// main thread drains, and an edit of the third has marked the queue, so
    /// the drain's first part scans every parameter as the relay runs.
    /// Whatever the interleaving, no drain hears a parameter twice, the drains
    /// hear each one's newest value, and the ring is empty after them.
    #[test]
    fn loom_a_relay_racing_a_drain_is_heard_with_each_newest_value() {
        loom::model(|| {
            let set = set_of(&["p", "q", "r"]);
            let [p, q, r] = [0, 1, 2].map(ParamId::from_index);
            let mut drain = set.take_host_event_drain().expect("the first drain");
            set.host().value(r, 1.0);
            let audio = set.audio();
            let thread = loom::thread::spawn(move || {
                audio.edit(p, 1.0);
                audio.edit(q, 3.0);
                audio.edit(q, 4.0);
                audio.edit(r, 5.0);
            });
            let mut first = Vec::new();
            drain.drain(|event| first.push(event));
            assert!(values(&first, 1) <= 1, "q once a drain: {first:?}");
            thread.join().expect("the audio thread");
            let mut events = first;
            drain.drain(|event| events.push(event));
            assert!(ring_empty(&set), "{events:?}");
            let newest = (last(&events, 0), last(&events, 1), last(&events, 2));
            assert_eq!(newest, (Some(0.1), Some(0.4), Some(0.5)), "{events:?}");
            drain.finish(|_| {});
        });
    }

    /// Two threads edit one parameter of two at once, with a ring of two
    /// places, after the main thread edited the other. Whatever the
    /// interleaving, the ring loses neither parameter, and the drain hears
    /// each one's newest value. The main thread drains after both, which
    /// keeps the model to a few seconds.
    #[test]
    fn loom_two_writers_lose_no_parameter_in_a_ring_of_two() {
        loom::model(|| {
            let set = set_of(&["p", "q"]);
            let [p, q] = [0, 1].map(ParamId::from_index);
            let mut drain = set.take_host_event_drain().expect("the first drain");
            set.audio().edit(p, 1.0);
            let (first, second) = (set.audio(), set.audio());
            let one = loom::thread::spawn(move || {
                first.edit(q, 2.0);
            });
            let two = loom::thread::spawn(move || {
                second.edit(q, 3.0);
            });
            one.join().expect("the first writer");
            two.join().expect("the second writer");
            let mut events = Vec::new();
            drain.drain(|event| events.push(event));
            assert!(ring_empty(&set), "{events:?}");
            let stored = |id: ParamId| Some(f64::from(set.value(id)) / 10.0);
            let newest = (last(&events, 0), last(&events, 1));
            assert_eq!(newest, (stored(p), stored(q)), "{events:?}");
            drain.finish(|_| {});
        });
    }

    /// The audio thread edits a parameter twice while the main thread makes
    /// the drain, after an edit that came before it. Whatever the
    /// interleaving, the ring is in step with the flags afterwards: the drain
    /// empties it, and a later edit is heard.
    #[test]
    fn loom_a_drain_made_while_the_audio_thread_edits_leaves_the_ring_in_step() {
        loom::model(|| {
            let set = set_of(&["p"]);
            let p = ParamId::from_index(0);
            set.audio().edit(p, 1.0);
            let audio = set.audio();
            let thread = loom::thread::spawn(move || {
                audio.edit(p, 2.0);
                audio.edit(p, 3.0);
            });
            let mut drain = set.take_host_event_drain().expect("the first drain");
            thread.join().expect("the audio thread");
            let mut events = Vec::new();
            drain.drain(|event| events.push(event));
            assert!(ring_empty(&set), "{events:?}");
            set.audio().edit(p, 9.0);
            drain.drain(|event| events.push(event));
            assert_eq!(last(&events, 0), Some(0.9), "{events:?}");
            drain.finish(|_| {});
        });
    }

    /// The user clicks a parameter on the UI thread while a load writes it on
    /// another. Whatever the interleaving, the drain after both tells the
    /// click if the parameter holds it, and nothing of it if the load came
    /// last.
    #[test]
    fn loom_a_click_racing_a_load_is_told_only_if_it_came_last() {
        loom::model(|| an_edit_races_a_load(|ui, p| ui.write(p, 5.0)));
    }

    /// The same for the plugin's own edit.
    #[test]
    fn loom_the_plugin_s_edit_racing_a_load_is_told_only_if_it_came_last() {
        loom::model(|| an_edit_races_a_load(|ui, p| ui.edit().write(p, 5.0)));
    }

    /// Runs `edit`, which writes 5, while a load on another thread writes 3.
    fn an_edit_races_a_load(edit: fn(&crate::UiParams, ParamId) -> bool) {
        let set = set_of(&["p"]);
        let p = ParamId::from_index(0);
        let ui = set.take_ui().expect("the first UI handle");
        let mut drain = set.take_host_event_drain().expect("the first drain");
        let program = set.program();
        let thread = loom::thread::spawn(move || program.load().restore(p, 3.0));
        assert!(edit(&ui, p));
        thread.join().expect("the loading thread");
        let mut events = Vec::new();
        drain.drain(|event| events.push(event));
        let edited = (set.value(p) == 5.0).then_some(0.5);
        assert_eq!(last(&events, 0), edited, "{events:?}");
        drain.finish(|event| panic!("a gesture left open: {event:?}"));
    }

    /// A load on another thread replaces an edit while the main thread
    /// drains, and the user edits again after it. Whatever the interleaving,
    /// the host hears whole gestures and the later edit last, and a drain that
    /// starts after the load tells nothing of the first edit.
    #[test]
    fn loom_a_load_racing_a_drain_leaves_whole_gestures() {
        loom::model(|| {
            let set = set_of(&["p"]);
            let p = ParamId::from_index(0);
            let ui = set.take_ui().expect("the first UI handle");
            let mut drain = set.take_host_event_drain().expect("the first drain");
            assert!(ui.write(p, 5.0));
            let program = set.program();
            let thread = loom::thread::spawn(move || program.load().restore(p, 3.0));
            // The edit is the first change, and the load the second.
            let loaded = set.read(p).changes == 2;
            let mut events = Vec::new();
            drain.drain(|event| events.push(event));
            if loaded {
                assert_eq!(events, [], "the load came before the drain");
            }
            thread.join().expect("the loading thread");
            assert!(ui.write(p, 7.0));
            drain.drain(|event| events.push(event));
            let mut open = false;
            for event in &events {
                let begins = matches!(event, HostEvent::Begin(_));
                assert_ne!(open, begins, "{events:?}");
                open = !matches!(event, HostEvent::End(_));
            }
            assert_eq!(last(&events, 0), Some(0.7), "{events:?}");
            drain.finish(|event| panic!("a gesture left open: {event:?}"));
        });
    }

    /// A set of parameters from 0 to 10, at 0, under `keys`.
    fn set_of(keys: &[&'static str]) -> Arc<crate::ParamSet> {
        let mut builder = ParamSetBuilder::new();
        for &key in keys {
            let kind = Kind::continuous(0.0, 10.0, 0.0, None);
            builder
                .add(ParamDecl::new(key, key, kind, 0.0))
                .expect("valid");
        }
        builder.build()
    }

    /// How many values of the parameter at `index` are in `events`.
    fn values(events: &[HostEvent], index: usize) -> usize {
        let of = |event: &&HostEvent| matches!(event, HostEvent::Value { id, .. } if id.index() == index);
        events.iter().filter(of).count()
    }

    /// The last value of the parameter at `index` in `events`.
    fn last(events: &[HostEvent], index: usize) -> Option<f64> {
        events.iter().rev().find_map(|event| match event {
            HostEvent::Value { id, normalized } if id.index() == index => Some(*normalized),
            _ => None,
        })
    }

    /// Whether the ring holds nothing that a drain could take.
    fn ring_empty(set: &crate::ParamSet) -> bool {
        let queue = set.host();
        let end = queue.ring_end();
        queue.take_relayed(end).is_none() && queue.ring_head.load(super::Ordering::Relaxed) == end
    }
}
