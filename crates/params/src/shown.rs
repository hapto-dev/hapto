//! The values that the host shows and doesn't record: a learned controller's,
//! while learn doesn't tell the host of them as edits, the plugin's own syncs
//! from the audio thread, and a tied controller's that the host sends to its
//! parameter itself. They follow from MIDI that the host records itself.
//!
//! The write puts its parameter in a ring, and the exporter takes the
//! parameters that wait with [`ParamSet::show_values`], at the end of a block
//! or at the main thread's tick, whichever its format can show a value in.
//! Each one is shown with the value that the store holds then, so however
//! often a parameter moved, the host hears of it once. For an exporter that
//! can show a value only in a block, the tick counts how long values have
//! waited, and once no block has taken them for [`LATE_TICKS`] ticks, it asks
//! the host to re-read every value instead.
//!
//! A host may write each value that it is shown back to the plugin a little
//! later, in order. By then the parameter may have moved on, and the old value
//! would step it back. So the values that each parameter was shown with last
//! are remembered for [`ECHO_TICKS`] ticks, and [`ParamSet::take_echo`] finds
//! a write that only repeats one of them.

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
use loom::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::ring::Ring;
use crate::set::{ParamCell, cell};
use crate::{Origin, ParamId, ParamSet};

/// How many ticks values wait for a block to show them before the host is
/// asked to re-read every value: half a second at Hapto's 60 ticks a second,
/// which is longer than any block that a host plays live.
const LATE_TICKS: u32 = 30;

/// How many ticks a shown value is remembered: half a second at Hapto's 60
/// ticks a second. Cubase 16 writes a value back within 30 ms.
const ECHO_TICKS: u32 = 30;

/// How many shown values of each parameter are remembered. In 30 ms, blocks
/// of 64 frames show 23 values of one parameter at 48 kHz, and 45 at 96 kHz.
const ECHOES: usize = if cfg!(loom) { 2 } else { 64 };

/// The values on their way to the host, and those that it may write back.
#[derive(Debug)]
pub(crate) struct Shown {
    /// The parameters that wait, each one while its cell says so.
    ring: Ring,
    /// Set while a thread takes from the ring. A block and a tick may both
    /// want to, and the second one leaves instead of waiting.
    taking: AtomicBool,
    /// Whether everything that waited has been taken since the last tick.
    taken: AtomicBool,
    echoes: Echoes,
}

impl Shown {
    pub(crate) fn new(len: usize) -> Self {
        Shown {
            ring: Ring::new(len),
            taking: AtomicBool::new(false),
            taken: AtomicBool::new(false),
            echoes: Echoes::new(len),
        }
    }

    /// Has the host shown the value that `cell`, the parameter `id`, holds.
    /// The caller has just stored it. It is wait-free and allocates nothing,
    /// on any thread.
    pub(crate) fn wait(&self, cell: &ParamCell, id: ParamId) {
        if !cell.wait() {
            self.ring.push(id);
        }
    }
}

/// The parameters that wait, for the one thread that takes them.
struct Waiting<'a> {
    set: &'a ParamSet,
    /// Where the ring ended when the taking began, so each parameter comes
    /// once.
    end: usize,
}

impl<'a> Waiting<'a> {
    /// Returns the parameters of `set` that wait, or `None` if there are none
    /// or another thread is taking them.
    fn take(set: &'a ParamSet) -> Option<Waiting<'a>> {
        let shown = set.shown();
        if shown.ring.is_empty() || shown.taking.swap(true, Ordering::Acquire) {
            return None;
        }
        Some(Waiting {
            set,
            end: shown.ring.end(),
        })
    }
}

impl Iterator for Waiting<'_> {
    type Item = ParamId;

    fn next(&mut self) -> Option<ParamId> {
        let id = self.set.shown().ring.take(self.end)?;
        // Before the value is read, so a write after this puts the parameter
        // in the ring again.
        self.set.cell(id).stop_waiting();
        Some(id)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        // A read-modify-write, not a store. Loom 0.7.2 can lose a plain store
        // racing one on the same atomic.
        self.set.shown().taking.swap(false, Ordering::Release);
    }
}

impl ParamSet {
    /// Hands `show` each parameter that waits to be shown to the host, with
    /// its value as the host's 0 to 1.
    ///
    /// `show` passes the value to the host in the way that its format has for
    /// one that the host should show and not record, and returns whether it
    /// could. A value that it couldn't pass waits again, with those after it.
    ///
    /// A parameter that the host is in a gesture on, or that has an edit of
    /// the user's that the host hasn't heard yet, waits until that is over,
    /// because the host would record a value inside the gesture. A gesture
    /// that opens on another thread while `show` runs is the only one that
    /// a value can land in. A value that the user, the host or a load has
    /// replaced since isn't shown.
    ///
    /// It is wait-free and allocates nothing itself. While one thread is in
    /// it, a call on another returns at once.
    ///
    /// Thread: any, the audio thread included.
    #[doc(hidden)]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn show_values(&self, mut show: impl FnMut(ParamId, f64) -> bool) {
        let shown = self.shown();
        let Some(waiting) = Waiting::take(self) else {
            return;
        };
        for id in waiting {
            if self.host().is_editing(id) {
                shown.wait(self.cell(id), id);
                continue;
            }
            let reading = self.read(id);
            if !matches!(
                reading.origin,
                Origin::Learn | Origin::Program | Origin::Mapped
            ) {
                continue;
            }
            let normalized = self.decl(id).kind.normalize(reading.value);
            // Before the host has the value, because it may write it back at
            // once.
            let echo = shown.echoes.keep(id, normalized);
            if !show(id, normalized) {
                shown.echoes.drop_newest(id, echo);
                shown.wait(self.cell(id), id);
                return;
            }
        }
        shown.taken.store(true, Ordering::Relaxed);
    }

    /// Takes each parameter that waits to be shown to the host and shows none,
    /// for a host that reads the values itself. None counts as shown, so a
    /// later write of the same value lands.
    ///
    /// It is wait-free and allocates nothing.
    ///
    /// Thread: any, the audio thread included.
    #[doc(hidden)]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn skip_values(&self) {
        if let Some(waiting) = Waiting::take(self) {
            waiting.for_each(drop);
            self.shown().taken.store(true, Ordering::Relaxed);
        }
    }

    /// Returns whether a host's write of `normalized` only repeats one of the
    /// last values that the host was shown for the parameter, in the last half
    /// second. It forgets that one, so that the same write a second time is
    /// the user's.
    ///
    /// Only for a write that comes the way the host sends such a value back.
    /// Where a user's own edit comes the same way, one to a value that the
    /// host was shown and hasn't sent back is lost once.
    ///
    /// Thread: any.
    #[doc(hidden)]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn take_echo(&self, id: ParamId, normalized: f64) -> bool {
        self.shown().echoes.take(id, normalized)
    }
}

/// The values that the host was shown lately and hasn't written back, the
/// last [`ECHOES`] of each parameter.
#[derive(Debug)]
struct Echoes {
    /// Each parameter's [`ECHOES`] places in turn. A place holds a value and
    /// the tick that it was shown at, as [`packed`] makes them one word, or 0
    /// for none.
    kept: Box<[AtomicU64]>,
    /// The next place of each parameter to keep a value at, counted from the
    /// start. Only the thread that shows values writes it.
    next: Box<[AtomicU32]>,
    /// How many ticks there have been. Only the main thread's tick writes it.
    now: AtomicU32,
}

impl Echoes {
    fn new(len: usize) -> Self {
        let places = len.saturating_mul(ECHOES);
        Echoes {
            kept: (0..places).map(|_| AtomicU64::new(0)).collect(),
            next: (0..len).map(|_| AtomicU32::new(0)).collect(),
            now: AtomicU32::new(0),
        }
    }

    /// Keeps the value, in the place of the parameter's oldest one, and
    /// returns the word that holds it.
    fn keep(&self, id: ParamId, normalized: f64) -> u64 {
        let echo = packed(self.now.load(Ordering::Relaxed), normalized);
        let next = cell(&self.next, id);
        let place = next.load(Ordering::Relaxed);
        if let Some(slot) = self.slot(id, place) {
            slot.swap(echo, Ordering::Relaxed);
        }
        next.store(place.wrapping_add(1), Ordering::Relaxed);
        echo
    }

    /// Forgets the value that [`keep`](Self::keep) kept last for the
    /// parameter as the word `echo`, because the host didn't get it.
    fn drop_newest(&self, id: ParamId, echo: u64) {
        let next = cell(&self.next, id);
        let newest = next.load(Ordering::Relaxed).wrapping_sub(1);
        if let Some(slot) = self.slot(id, newest) {
            // It fails if a write has taken the value, which is then gone too.
            let _ = slot.compare_exchange(echo, 0, Ordering::Relaxed, Ordering::Relaxed);
        }
        next.store(newest, Ordering::Relaxed);
    }

    /// Takes the oldest of the parameter's values that is `normalized` and
    /// was shown in the last [`ECHO_TICKS`] ticks, and returns whether there
    /// was one.
    ///
    /// Relaxed loads are enough. A host that writes a value back has it from
    /// the call that showed it, which came after everything written here for
    /// it.
    fn take(&self, id: ParamId, normalized: f64) -> bool {
        let now = self.now.load(Ordering::Relaxed);
        let oldest = cell(&self.next, id).load(Ordering::Relaxed);
        (0..ECHOES as u32)
            .filter_map(|after| self.slot(id, oldest.wrapping_add(after)))
            .any(|slot| {
                let echo = slot.load(Ordering::Relaxed);
                shown_at(echo, normalized).is_some_and(|tick| now.wrapping_sub(tick) <= ECHO_TICKS)
                    && slot
                        .compare_exchange(echo, 0, Ordering::Relaxed, Ordering::Relaxed)
                        .is_ok()
            })
    }

    fn slot(&self, id: ParamId, place: u32) -> Option<&AtomicU64> {
        let first = id.index().checked_mul(ECHOES)?;
        let place = (place as usize).checked_rem(ECHOES)?;
        self.kept.get(first.checked_add(place)?)
    }
}

/// Returns a value and the tick that it was shown at as one word, which is
/// never 0.
fn packed(tick: u32, normalized: f64) -> u64 {
    u64::from(tick) << 32 | u64::from(value_bits(normalized))
}

/// Returns the tick that `echo` was shown at if it holds the value
/// `normalized`.
fn shown_at(echo: u64, normalized: f64) -> Option<u32> {
    (echo as u32 == value_bits(normalized)).then_some((echo >> 32) as u32)
}

/// Returns the bits of a value from 0 to 1, which are never 0 here.
///
/// It is a 32-bit float, because a host may keep it as one between the time
/// that it's shown and the time that it writes it back.
fn value_bits(normalized: f64) -> u32 {
    (normalized as f32).to_bits().wrapping_add(1)
}

/// What the main thread's tick counts for the shown values.
#[derive(Debug, Default)]
pub(crate) struct ShownTicks {
    /// How many ticks values have waited with nothing taking them.
    waited: u32,
}

impl ShownTicks {
    /// Counts a tick.
    pub(crate) fn tick(&mut self, shown: &Shown) {
        shown.echoes.now.fetch_add(1, Ordering::Relaxed);
        if shown.ring.is_empty() || shown.taken.swap(false, Ordering::Relaxed) {
            self.waited = 0;
        } else {
            self.waited = self.waited.saturating_add(1);
        }
    }

    /// Returns whether values have waited for [`LATE_TICKS`] ticks with
    /// nothing taking them, and drops them, because the host then re-reads
    /// every value.
    pub(crate) fn take_late(&mut self, set: &ParamSet) -> bool {
        if self.waited < LATE_TICKS {
            return false;
        }
        let Some(waiting) = Waiting::take(set) else {
            return false;
        };
        waiting.for_each(drop);
        self.waited = 0;
        true
    }
}

#[cfg(all(test, loom))]
mod loom_models {
    use std::sync::Arc;

    use loom::sync::atomic::{AtomicBool, Ordering};

    use crate::{HostEvent, Kind, ParamDecl, ParamId, ParamSet, ParamSetBuilder};

    /// The audio thread syncs a parameter twice while another thread shows
    /// the host what waits. Whatever the interleaving, the host has the newest
    /// value once both are done, and nothing waits after that.
    #[test]
    fn loom_a_sync_racing_a_show_is_shown_with_its_newest_value() {
        loom::model(|| {
            let set = set_of(&["p"]);
            let p = ParamId::from_index(0);
            let audio = set.audio();
            let thread = loom::thread::spawn(move || {
                audio.sync(p, 1.0);
                audio.sync(p, 2.0);
            });
            let mut values = shown(&set);
            assert!(values.len() <= 1, "once a pass: {values:?}");
            thread.join().expect("the audio thread");
            values.extend(shown(&set));
            assert_eq!(values.last(), Some(&(0, 0.2)), "{values:?}");
            assert_eq!(shown(&set), []);
        });
    }

    /// Two threads show the host what waits at the same time, as a block and
    /// a tick may. Whatever the interleaving, each value is shown once, and
    /// each is known when the host writes it back.
    #[test]
    fn loom_two_threads_that_show_at_once_lose_and_repeat_nothing() {
        loom::model(|| {
            let set = set_of(&["p", "q"]);
            let audio = set.audio();
            let (p, q) = (ParamId::from_index(0), ParamId::from_index(1));
            audio.sync(p, 1.0);
            audio.sync(q, 2.0);
            let other = Arc::clone(&set);
            let thread = loom::thread::spawn(move || shown(&other));
            let mut values = shown(&set);
            values.extend(thread.join().expect("the other thread"));
            values.sort_by_key(|(index, _)| *index);
            assert_eq!(values, [(0, 0.1), (1, 0.2)]);
            assert!(super::Waiting::take(&set).is_none(), "nothing waits");
            assert!(set.take_echo(p, 0.1) && set.take_echo(q, 0.2));
        });
    }

    /// A thread shows one value and another thread the next one, as a block
    /// and a tick may. Whatever the interleaving, both are known when the host
    /// writes them back.
    #[test]
    fn loom_two_threads_that_show_in_turn_remember_both_values() {
        loom::model(|| {
            let set = set_of(&["p"]);
            let p = ParamId::from_index(0);
            set.audio().sync(p, 1.0);
            let other = Arc::clone(&set);
            let thread = loom::thread::spawn(move || shown(&other));
            let mut values = shown(&set);
            set.audio().sync(p, 2.0);
            values.extend(shown(&set));
            values.extend(thread.join().expect("the other thread"));
            values.extend(shown(&set));
            assert!(values.contains(&(0, 0.2)), "{values:?}");
            for (_, value) in values {
                assert!(set.take_echo(p, value), "{value} was shown");
            }
            set.audio().sync(p, 3.0);
            assert_eq!(shown(&set), [(0, 0.3)], "the ring is in step");
        });
    }

    /// The user lets go of a parameter that MIDI moved, and the main thread
    /// tells the host of the end while a block shows what waits. Whatever the
    /// interleaving, the host has heard the end before the value.
    #[test]
    fn loom_a_block_racing_the_end_of_a_gesture_shows_nothing_inside_it() {
        loom::model(|| {
            let set = set_of(&["p"]);
            let p = ParamId::from_index(0);
            let mut drain = set.take_host_event_drain().expect("the first drain");
            set.host().begin(p);
            drain.drain(|_| {});
            set.audio().sync(p, 1.0);
            set.host().end(p);
            let ended = Arc::new(AtomicBool::new(false));
            let block = {
                let (set, ended) = (Arc::clone(&set), Arc::clone(&ended));
                loom::thread::spawn(move || {
                    set.show_values(|_, _| {
                        assert!(ended.load(Ordering::Relaxed), "inside the gesture");
                        true
                    });
                })
            };
            drain.drain(|event| {
                if event == HostEvent::End(p) {
                    ended.store(true, Ordering::Relaxed);
                }
            });
            block.join().expect("the audio thread");
            assert!(!set.host().is_editing(p));
            drain.finish(|_| {});
        });
    }

    /// A host that writes a value back as soon as it has it, on another
    /// thread, while the main thread ticks. Whatever the interleaving, the
    /// write is known as an echo, and only once.
    #[test]
    fn loom_a_value_written_back_at_once_is_known_as_an_echo() {
        loom::model(|| {
            let set = set_of(&["p"]);
            let p = ParamId::from_index(0);
            set.audio().sync(p, 1.0);
            let had = Arc::new(AtomicBool::new(false));
            let host = {
                let (set, had) = (Arc::clone(&set), Arc::clone(&had));
                loom::thread::spawn(move || {
                    let had = had.load(Ordering::Acquire);
                    let echo = set.take_echo(p, 0.1);
                    assert!(echo || !had, "the host had the value");
                    echo
                })
            };
            let ticks = Arc::clone(&set);
            let main = loom::thread::spawn(move || {
                super::ShownTicks::default().tick(ticks.shown());
            });
            set.show_values(|_, _| {
                had.store(true, Ordering::Release);
                true
            });
            let echo = host.join().expect("the host's thread");
            main.join().expect("the main thread");
            assert_eq!(set.take_echo(p, 0.1), !echo, "once");
        });
    }

    /// Shows what waits, and returns each parameter's index and value.
    fn shown(set: &ParamSet) -> Vec<(usize, f64)> {
        let mut values = Vec::new();
        set.show_values(|id, normalized| {
            values.push((id.index(), normalized));
            true
        });
        values
    }

    /// A set of parameters from 0 to 10, at 0, under `keys`.
    fn set_of(keys: &[&'static str]) -> Arc<ParamSet> {
        let mut builder = ParamSetBuilder::new();
        for &key in keys {
            let kind = Kind::continuous(0.0, 10.0, 0.0, None);
            builder
                .add(ParamDecl::new(key, key, kind, 0.0))
                .expect("valid");
        }
        builder.build()
    }
}
