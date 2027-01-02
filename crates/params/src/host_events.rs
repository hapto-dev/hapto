//! What edits tell the host, from the UI thread to the format exporter's
//! drain, and the parameter writes made on the audio thread that the drain
//! tells the host as bursts.
//!
//! Each parameter has one atomic word of flags and one value cell, so the
//! queue holds at most one entry per parameter, never fills, and never drops
//! a begin or an end. Neither side locks or allocates, so CLAP can drain it on
//! the audio thread and VST3 on the UI thread.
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
use loom::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::ring::Ring;
use crate::set::cell;
use crate::shown::ShownTicks;
use crate::{HostEvent, ParamId, ParamSet, audio_thread};

/// How many main-thread ticks with no new value end a relayed burst, about a
/// second at Hapto's 60 ticks a second. A controller turned slowly, a step
/// every quarter of a second, stays one gesture.
pub const RELAY_IDLE_TICKS: u32 = 60;

/// How many ticks pass between two times that the host hears that MIDI changed
/// what a save writes, about a second at Hapto's 60 ticks a second. A
/// controller may move at every tick, and a host may save the plugin's whole
/// state or add an undo step each time.
const MIDI_CHANGE_TICKS: u32 = 60;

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
/// The host is in a gesture on the parameter: it has heard a begin, or is
/// about to, and no end.
const HEARS: u32 = 1 << 5;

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
    /// MIDI changed what a save writes, and no entry here tells the host.
    midi_change: AtomicBool,
    /// Whether a [`HostEventDrain`] is alive: there is one per set, so a
    /// second take gives `None` until it drops.
    drain_alive: AtomicBool,
    /// The change count of each parameter's newest relayed write, the largest
    /// of them, so two writers on two threads leave the newer one's.
    relayed: Box<[AtomicU64]>,
    /// The parameters whose relayed write waits, each one while its
    /// [`RELAY`] flag is set. Only the one drain alive takes from it, and a
    /// later drain goes on from there.
    ring: Ring,
}

impl HostQueue {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            flags: (0..len).map(|_| AtomicU32::new(0)).collect(),
            values: (0..len).map(|_| AtomicU32::new(0)).collect(),
            dirty: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            unlisted: AtomicBool::new(false),
            midi_change: AtomicBool::new(false),
            drain_alive: AtomicBool::new(false),
            relayed: (0..len).map(|_| AtomicU64::new(0)).collect(),
            ring: Ring::new(len),
        }
    }

    /// The host hears a begin before the gesture's first value.
    pub(crate) fn begin(&self, id: ParamId) {
        cell(&self.flags, id).fetch_or(OPEN | OPENED, Ordering::Release);
        self.mark_dirty();
    }

    /// `value` is the snapped value, in real units.
    pub(crate) fn value(&self, id: ParamId, value: f32) {
        cell(&self.values, id).store(value.to_bits(), Ordering::Relaxed);
        cell(&self.flags, id).fetch_or(VALUE, Ordering::Release);
        self.mark_dirty();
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
    /// would wait until a later write marks the queue again. Loom cannot see
    /// this: its read-modify-writes always read the newest value.
    fn mark_dirty(&self) {
        self.dirty.swap(true, Ordering::Release);
    }

    /// A [`ProgramParams::sync`](crate::ProgramParams::sync) asks the host
    /// to re-read every value. Called after the sync's store, so a reader
    /// that takes the request sees the value.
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

    /// MIDI changed what a save writes, and the host hears no edit of it.
    /// Called after the store, as [`mark_unlisted`](Self::mark_unlisted) is.
    pub(crate) fn mark_midi_change(&self) {
        self.midi_change.store(true, Ordering::Release);
    }

    pub(crate) fn take_midi_change(&self) -> bool {
        self.midi_change.swap(false, Ordering::AcqRel)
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
        if before & RELAY == 0 {
            self.ring.push(id);
        }
    }

    /// Whether the host hears a relayed burst of the parameter now.
    pub(crate) fn telling(&self, id: ParamId) -> bool {
        cell(&self.flags, id).load(Ordering::Acquire) & TELLING != 0
    }

    /// Marks whether the host hears a relayed burst of the parameter now.
    fn set_telling(&self, id: ParamId, telling: bool) {
        self.mark(id, TELLING, telling);
    }

    /// Marks whether the host is in a gesture on the parameter: before it
    /// hears the begin, and after it has heard the end.
    fn set_hears(&self, id: ParamId, hears: bool) {
        self.mark(id, HEARS, hears);
    }

    fn mark(&self, id: ParamId, flag: u32, set: bool) {
        let flags = cell(&self.flags, id);
        if set {
            flags.fetch_or(flag, Ordering::AcqRel);
        } else {
            flags.fetch_and(!flag, Ordering::AcqRel);
        }
    }

    /// Whether the host is in a gesture on the parameter, the user's or a
    /// relayed burst, or has yet to hear of one of the user's.
    ///
    /// An edit from the audio thread that waits for the tick doesn't count,
    /// because an edit in every block would then hold back a value for good.
    pub(crate) fn is_editing(&self, id: ParamId) -> bool {
        cell(&self.flags, id).load(Ordering::Acquire) & (OPEN | OPENED | HEARS) != 0
    }

    /// Whether a gesture is open on the parameter.
    fn held(&self, id: ParamId) -> bool {
        cell(&self.flags, id).load(Ordering::Acquire) & OPEN != 0
    }

    /// Takes the first parameter whose relayed write waits and the change
    /// count of its newest one, or `None` as [`Ring::take`] does.
    fn take_relayed(&self, end: usize) -> Option<(ParamId, u64)> {
        let id = self.ring.take(end)?;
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
    /// What each tick counts for the values that the host is shown.
    shown: ShownTicks,
    /// How many ticks are left before the host may hear again of what MIDI
    /// changed.
    midi_change_rest: u32,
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
        let end = queue.ring.end();
        while queue.take_relayed(end).is_some() {}
        queue.mark_dirty();
        Some(Self {
            set: Arc::clone(set),
            host_open: vec![false; set.len()].into_boxed_slice(),
            relayed: vec![Relayed::default(); set.len()].into_boxed_slice(),
            bursts: Vec::with_capacity(set.len()),
            shown: ShownTicks::default(),
            midi_change_rest: 0,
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
    /// while nothing calls it. It also counts how long the values that the
    /// host should be shown have waited.
    pub fn tick(&mut self, mut emit: impl FnMut(HostEvent)) {
        self.shown.tick(self.set.shown());
        self.midi_change_rest = self.midi_change_rest.saturating_sub(1);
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
                queue.set_hears(id, false);
            }
            *relayed = Relayed::default();
            false
        });
    }

    /// Returns whether the host must re-read every value, because values that
    /// it should be shown ([`ParamSet::show_values`]) have waited for half a
    /// second with nothing to show them. It drops them, because the
    /// re-read covers them.
    #[doc(hidden)]
    pub fn take_late(&mut self) -> bool {
        self.shown.take_late(&self.set)
    }

    /// Returns whether the host should hear now that MIDI changed what a save
    /// writes: at the tick after the change, and at most once in
    /// [`MIDI_CHANGE_TICKS`] ticks.
    #[doc(hidden)]
    pub fn take_midi_change(&mut self) -> bool {
        let due = self.midi_change_rest == 0 && self.set.host().take_midi_change();
        if due {
            self.midi_change_rest = MIDI_CHANGE_TICKS;
        }
        due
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
                    queue.set_hears(id, false);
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
            // Marked before the gesture's own flags are taken, so another
            // thread always finds one of them until the host has heard the
            // end. A flag that this misses marks the queue again.
            if !*host_open {
                if flag.load(Ordering::Acquire) & (OPEN | OPENED | VALUE) == 0 {
                    continue;
                }
                flag.fetch_or(HEARS, Ordering::AcqRel);
            }
            let flags = flag.fetch_and(!(OPENED | VALUE), Ordering::AcqRel);
            let (open, opened, value) = (
                (flags & OPEN) != 0,
                (flags & OPENED) != 0,
                (flags & VALUE) != 0,
            );
            unwind.index = index;
            unwind.unemitted = flags & (OPENED | VALUE);
            let id = ParamId::from_index(index);
            // A gesture that opens stops the host hearing a relayed burst,
            // and the gesture's own end ends the bracket.
            if relayed.burst == Burst::Telling && (opened || open) {
                relayed.burst = Burst::Skipped;
                flag.fetch_and(!TELLING, Ordering::AcqRel);
            }
            if !*host_open && (opened || open || value) {
                emit(HostEvent::Begin(id));
                *host_open = true;
                unwind.unemitted &= !OPENED;
            }
            if value {
                let real = f32::from_bits(stored.load(Ordering::Relaxed));
                emit(HostEvent::Value {
                    id,
                    normalized: self.set.decl(id).kind.normalize(real),
                });
                unwind.unemitted &= !VALUE;
            }
            if *host_open && !open && relayed.burst != Burst::Telling {
                emit(HostEvent::End(id));
                *host_open = false;
            }
            if !*host_open {
                flag.fetch_and(!HEARS, Ordering::AcqRel);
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
        let end = queue.ring.end();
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
                    let hears = Hears::new(queue, id);
                    emit(HostEvent::Begin(id));
                    hears.keep();
                    *host_open = true;
                    relayed.burst = Burst::Telling;
                    queue.set_telling(id, true);
                }
                self.bursts.push(id);
            }
            if relayed.burst == Burst::Telling {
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

/// The mark that the host is in a gesture on a parameter, which goes again if
/// the host panics as it hears the begin.
struct Hears<'a> {
    queue: &'a HostQueue,
    id: ParamId,
    armed: bool,
}

impl<'a> Hears<'a> {
    fn new(queue: &'a HostQueue, id: ParamId) -> Self {
        queue.set_hears(id, true);
        Hears {
            queue,
            id,
            armed: true,
        }
    }

    fn keep(mut self) {
        self.armed = false;
    }
}

impl Drop for Hears<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.queue.set_hears(self.id, false);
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
                let id = ParamId::from_index(index);
                emit(HostEvent::End(id));
                *host_open = false;
                queue.set_hears(id, false);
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
    /// last value, and the parameter counts as edited until the host has
    /// heard the end.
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
            let ended = matches!(events.last(), None | Some(HostEvent::End(_)));
            assert!(
                ended || set.host().is_editing(ParamId::from_index(0)),
                "the host is in a gesture that the queue calls over: {events:?}"
            );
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
    ///
    /// Loom preempts a thread at most four times in one run. With no such
    /// bound it explores two hundred times as many interleavings, and what the
    /// threads read in them is the same as with a bound of three or more.
    #[test]
    fn loom_a_relay_racing_a_drain_is_heard_with_each_newest_value() {
        let mut model = loom::model::Builder::new();
        model.preemption_bound = Some(4);
        model.check(|| {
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
        queue.take_relayed(queue.ring.end()).is_none() && queue.ring.is_empty()
    }
}
