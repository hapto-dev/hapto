//! The last value that a controller gave its target, and how many Program
//! Changes came before it.
//!
//! A Program Change loads its preset on the main thread, at the tick after
//! its block. A controller that follows the Program Change has written its
//! target by then, and the preset would replace the later message's value. So
//! the audio thread keeps the last value of each target here, and once the
//! preset has loaded, the main thread writes again those that follow the
//! Program Change.
//!
//! Something else may have written the target after the controller, such as
//! the user or the host's automation. The main thread looks for that just
//! before the load, which hides it, and then leaves the older value alone.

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
use loom::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicU64, Ordering};

/// Set in a stamp from before the audio thread writes the target until it has
/// written it.
const WRITING: u64 = 1;

/// The step between the numbers of two values, above [`WRITING`].
const NEXT: u64 = 1 << 1;

/// Where a stamp's count of Program Changes starts, above the value's number.
const COUNT_SHIFT: u32 = 21;

/// The last value that a controller gave one target. The audio thread keeps
/// it, and the main thread reads it.
///
/// Learn keeps one for each target that it maps, and the engine one for each
/// controller that a plugin ties to a parameter.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct LastWrite {
    bits: AtomicU64,
    /// Names the value: how many Program Changes came before it, then a
    /// number that moves with each value, then [`WRITING`].
    stamp: AtomicU64,
    /// The stamp of a value that something else has written over since. Only
    /// the main thread reads and writes it.
    replaced: AtomicU64,
}

impl LastWrite {
    /// Keeps `value` as one that follows `program_changes` Program Changes,
    /// and calls `write`, which writes it to the target. Wait-free.
    ///
    /// Thread: audio.
    pub fn keep(&self, value: f64, program_changes: u64, write: impl FnOnce()) {
        let number = self
            .stamp
            .load(Ordering::Relaxed)
            .wrapping_add(NEXT)
            .wrapping_shl(u64::BITS - COUNT_SHIFT)
            .wrapping_shr(u64::BITS - COUNT_SHIFT)
            & !WRITING;
        let stamp = program_changes.wrapping_shl(COUNT_SHIFT) | number;
        self.bits.store(value.to_bits(), Ordering::Relaxed);
        // Before the write, because `write_again` relies on that order.
        self.stamp.swap(stamp | WRITING, Ordering::AcqRel);
        write();
        // Release, so the main thread that reads this sees the target written.
        self.stamp.swap(stamp, Ordering::Release);
    }

    /// Forgets the last value if `newer` says that something else has written
    /// the target since. `newer` gets the value and looks at the target.
    ///
    /// While the audio thread is still writing the target, the value is the
    /// newest one, and `newer` isn't asked. A value that a block keeps after
    /// this isn't forgotten.
    ///
    /// Thread: main, just before the load that would hide the newer write.
    pub fn forget_if(&self, newer: impl FnOnce(f64) -> bool) {
        let stamp = self.stamp.fetch_add(0, Ordering::AcqRel);
        // A block may keep a value between the two reads. The bits are then
        // the new value's, but only the old value's stamp is forgotten.
        let value = f64::from_bits(self.bits.load(Ordering::Relaxed));
        if stamp & WRITING == 0 && newer(value) {
            self.replaced.store(stamp, Ordering::Relaxed);
        }
    }

    /// Hands the last value to `write`, which writes it to the target, if it
    /// follows the Program Change that was the `program_change`th and isn't
    /// forgotten.
    ///
    /// A block may write a newer value meanwhile. The loop then writes that
    /// one too, so an older value never replaces a newer one for good. Both
    /// sides use a read-modify-write on `stamp`, so one of them sees the
    /// other: either this reads the newer value, or the block's write comes
    /// after this one's.
    ///
    /// Thread: main.
    pub fn write_again(&self, program_change: u64, mut write: impl FnMut(f64)) {
        let mut written = self.replaced.load(Ordering::Relaxed);
        loop {
            let stamp = self.stamp.fetch_add(0, Ordering::AcqRel) & !WRITING;
            if stamp == written || stamp.wrapping_shr(COUNT_SHIFT) < program_change {
                return;
            }
            write(f64::from_bits(self.bits.load(Ordering::Relaxed)));
            written = stamp;
        }
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::{COUNT_SHIFT, LastWrite};

    /// Returns what `last` hands out for the `program_change`th.
    fn again(last: &LastWrite, program_change: u64) -> Vec<f64> {
        let mut written = Vec::new();
        last.write_again(program_change, |value| written.push(value));
        written
    }

    #[test]
    fn only_a_value_that_follows_the_program_change_is_written_again() {
        let last = LastWrite::default();
        assert_eq!(again(&last, 1), [0.0; 0], "never written");
        last.keep(0.25, 0, || {});
        assert_eq!(again(&last, 1), [0.0; 0], "before the first one");
        last.keep(0.5, 1, || {});
        last.keep(0.75, 1, || {});
        assert_eq!(again(&last, 1), [0.75], "the last value, once");
        assert_eq!(again(&last, 2), [0.0; 0], "before the second one");
        last.keep(0.0, 2, || {});
        assert_eq!(again(&last, 1), [0.0], "after both");
    }

    #[test]
    fn a_value_that_comes_during_the_write_is_written_after_it() {
        let last = LastWrite::default();
        last.keep(0.25, 1, || {});
        let mut written = Vec::new();
        last.write_again(1, |value| {
            if written.is_empty() {
                last.keep(0.5, 1, || {});
            }
            written.push(value);
        });
        assert_eq!(written, [0.25, 0.5]);
    }

    #[test]
    fn a_value_that_something_else_wrote_over_is_forgotten_and_a_later_one_is_not() {
        let last = LastWrite::default();
        last.keep(0.25, 1, || {});
        last.forget_if(|value| {
            assert_eq!(value, 0.25);
            false
        });
        assert_eq!(again(&last, 1), [0.25], "still the newest");
        last.forget_if(|_| true);
        assert_eq!(again(&last, 1), [0.0; 0], "forgotten");
        // The same value once more, after the same Program Change.
        last.keep(0.25, 1, || {});
        assert_eq!(again(&last, 1), [0.25], "a later message");
        // A block that keeps one while the main thread looks.
        last.forget_if(|_| {
            last.keep(0.25, 1, || {});
            true
        });
        assert_eq!(again(&last, 1), [0.25], "the one from that block");
    }

    #[test]
    fn a_value_on_its_way_to_the_target_is_the_newest() {
        let last = LastWrite::default();
        last.keep(0.25, 1, || {
            last.forget_if(|_| panic!("the target isn't written yet"));
        });
        assert_eq!(again(&last, 1), [0.25]);
    }

    /// The number goes round, and leaves the count alone.
    #[test]
    fn the_count_survives_as_many_values_as_the_number_holds() {
        let last = LastWrite::default();
        for _ in 0..=1 << (COUNT_SHIFT - 1) {
            last.keep(0.5, 7, || {});
        }
        assert_eq!(again(&last, 7), [0.5]);
        assert_eq!(again(&last, 8), [0.0; 0]);
    }
}

#[cfg(all(test, loom))]
mod loom_models {
    use std::sync::Arc;

    use loom::sync::atomic::{AtomicU64, Ordering};

    use super::LastWrite;

    /// What the target holds from the host's automation and from the preset.
    const HOST: u64 = 8;
    const PRESET: u64 = 9;

    /// A block's controller moves a target twice while the main thread writes
    /// the target's last value again after a preset's load. Whatever the
    /// interleaving, the target ends at the newest value. If the block wrote
    /// the target before it kept the value, the main thread could write the
    /// older value over the newer one and find nothing new.
    #[test]
    fn loom_writing_again_never_leaves_an_older_value_in_the_target() {
        loom::model(|| {
            let last = Arc::new(LastWrite::default());
            let target = Arc::new(AtomicU64::new(PRESET));
            last.keep(1.0, 1, || {});
            let audio = (Arc::clone(&last), Arc::clone(&target));
            let thread = loom::thread::spawn(move || {
                let (last, target) = audio;
                for value in [2, 3] {
                    last.keep(value as f64, 1, || target.store(value, Ordering::Relaxed));
                }
            });
            last.write_again(1, |value| target.store(value as u64, Ordering::Relaxed));
            thread.join().expect("the audio thread");
            assert_eq!(target.load(Ordering::Relaxed), 3);
        });
    }

    /// A block's controller moves a target, which holds the host's older
    /// value, while the main thread looks for a newer write, loads the preset
    /// and writes the controller's value again. Whatever the interleaving, the
    /// target ends at the controller's value. Without the mark that the block
    /// is still writing, the main thread could take the host's older value for
    /// a newer one and forget the controller's.
    #[test]
    fn loom_an_older_write_never_makes_the_main_thread_forget_the_newest_value() {
        loom::model(|| {
            let last = Arc::new(LastWrite::default());
            let target = Arc::new(AtomicU64::new(HOST));
            let audio = (Arc::clone(&last), Arc::clone(&target));
            let thread = loom::thread::spawn(move || {
                let (last, target) = audio;
                last.keep(1.0, 1, || target.store(1, Ordering::Relaxed));
            });
            last.forget_if(|value| target.load(Ordering::Relaxed) != value as u64);
            target.store(PRESET, Ordering::Relaxed);
            last.write_again(1, |value| target.store(value as u64, Ordering::Relaxed));
            thread.join().expect("the audio thread");
            assert_eq!(target.load(Ordering::Relaxed), 1);
        });
    }
}
