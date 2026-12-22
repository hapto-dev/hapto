//! Values that the audio thread writes, and the tick that takes them for the
//! page and the plugin's main thread.
//!
//! Each value is kept on the heap. The value that the page reads, the resting
//! value, the writer's two copies and the three buffers that carry it between
//! the threads are each an allocation of their own, made on the main thread,
//! and a value is copied from one to another with one `memcpy`. So nothing
//! here holds a value inline in a struct that it moves, and the calls that
//! take or lend a value by reference need no more stack for a larger value.
//! The calls that take or return a value by value compile only for one of
//! `BY_VALUE_LIMIT` bytes or less.
//!
//! A `triple_buffer` of pointers to the three buffers carries each value, so
//! the hand-off between the threads needs no `unsafe`. The one `unsafe` block
//! is in `heap`, which copies a value into a new allocation. Checked in
//! `triple_buffer`'s 9.0.0 source, the version that is pinned exactly:
//!
//! - Each of the audio thread's writes copies the value into the input buffer
//!   (`Input::input_buffer_mut`), and then publishes it (`Input::publish`),
//!   which swaps buffer indices with one `swap(AcqRel)`. It never waits, locks,
//!   allocates or frees, and a value that is `Copy` has nothing to drop. The
//!   swap moves no pointer, so each allocation stays the buffer that it was
//!   made as.
//! - After a publish, the input buffer holds an older value, one that no tick
//!   took or one that the tick has finished reading, and not the one just
//!   written. So the writer keeps its own copy of the last value written,
//!   which [`LiveWriter::write_with`] changes in place and then copies into
//!   the input buffer.
//! - `Input::consumed` loads a dirty bit, relaxed, which the write's swap
//!   sets and the tick's swap clears. The load is never older than the
//!   writer's own swap, so a value that the tick hasn't taken never reads as
//!   taken, and [`LiveWriter::merge`] loses none. One that the tick takes
//!   while `merge` runs may still read as waiting, so `merge` may combine
//!   with it again.
//! - The buffers are freed when both ends have dropped, by whichever drops
//!   last. The writer goes with the processor, off the audio thread.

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

mod heap;
mod refusals;

use std::iter::zip;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use triple_buffer::{Input, Output, triple_buffer};

use self::heap::Heap;
use crate::{ParamSet, audio_thread};

/// The size in bytes of the largest value that a call takes or returns by
/// value.
const BY_VALUE_LIMIT: usize = 16 << 10;

/// A compile-time check of `T`'s size, which each call that takes or returns
/// a `T` by value names.
struct ByValue<T>(PhantomData<T>);

impl<T> ByValue<T> {
    /// Fails the build of a call that names it for a `T` of more than
    /// [`BY_VALUE_LIMIT`]. In a build without optimisation, the caller of
    /// such a call holds a copy of the value on the stack, and `merge`'s
    /// frame holds four more before its closure runs.
    const FITS: () = assert!(
        size_of::<T>() <= BY_VALUE_LIMIT,
        "a live value of more than 16 KiB can't be taken or returned by value, because that \
         copies it through the stack, so make it with `LiveValue::from_ref`, read it with \
         `LiveValue::with` and write it with `LiveWriter::write_with`"
    );

    /// Fails the build as [`FITS`](Self::FITS) does, for the calls that
    /// combine a value with the last one written. They have no form by
    /// reference yet, so the message names none.
    const MERGES: () = assert!(
        size_of::<T>() <= BY_VALUE_LIMIT,
        "a live value of more than 16 KiB can't be merged, because `LiveWriter::merge` and \
         `LiveWriter::write_max` take it by value, which copies it through the stack, and no \
         call merges such a value in place yet"
    );
}

/// A value that a plugin's processor writes and its page shows, such as a
/// level, the keys held down or a spectrum's bins.
///
/// The plugin holds it in the struct of its page's values, and gives each
/// activation's processor a [`writer`](Self::writer) of its own. The page
/// reads it with `useValue`, as it reads a [`Value`], but can't set it.
///
/// Each of the plugin's ticks takes the newest value written, and the page is
/// sent it if it changed. So the page gets one message a tick at most, however
/// often the processor writes. [`get`](Self::get) returns the value that the
/// last tick took.
///
/// The page goes on showing the last value written, so a processor writes a
/// level in every block, even one that a bypass ends early. The plugin also
/// gives it a resting value, such as silence, which a tick takes instead:
///
/// - until the processor writes a value;
/// - while the plugin isn't active, or once the writer is dropped;
/// - once the host has run no block for half a second, as some hosts run none
///   while the transport is stopped.
///
/// A value that isn't equal to itself, as a NaN isn't, counts as the resting
/// value too. JSON has no infinity, so an infinite number reaches the page as
/// null. Write a level as [`LiveWriter::write_max`] takes it, where silence is
/// 0, and let the page turn it into decibels.
///
/// To keep a reading, such as a clip light that stays lit, read it with
/// [`get`](Self::get) at each tick and store what it shows in a [`Value`].
///
/// Hapto keeps the value on the heap, and copies it there with one `memcpy`.
/// So the calls that take or lend it by reference put none of it on the
/// stack, whatever its size. They are [`from_ref`](Self::from_ref),
/// [`with`](Self::with) and [`LiveWriter::write_with`], and they make, read
/// and write a value of more than 16 KiB, such as a large spectrum or a view
/// of every key. [`new`](Self::new), [`get`](Self::get),
/// [`LiveWriter::write`], [`LiveWriter::merge`] and [`LiveWriter::write_max`]
/// take or return the value itself. They don't compile for a value of more
/// than 16 KiB, because a build without optimisation copies it onto the stack
/// several times, and a host may give its threads little. No call merges such
/// a value yet.
///
/// The type's `PartialEq` runs at each tick under the value's locks, which
/// are not reentrant. So one that calls the same value, or ticks its
/// parameter set, deadlocks.
///
/// # Examples
///
/// A stereo level meter, from the plugin, through its processor, to what the
/// page shows:
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// // The plugin makes it, at silence.
/// let set = ParamSet::from_decls([])?;
/// let level = LiveValue::new([0.0, 0.0], &set);
///
/// // The plugin gives the processor its writer as it activates.
/// let mut writer = level.writer();
///
/// // Each block writes its channels' peaks, and two run before the tick.
/// writer.write_max([0.5, 0.25]);
/// writer.write_max([0.125, 0.75]);
///
/// // The tick takes the largest of each.
/// # set.tick_live(true);
/// assert_eq!(level.get(), [0.5, 0.75]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// # Panics
///
/// In a build with `debug_assertions`, [`writer`](Self::writer),
/// [`get`](Self::get) and [`with`](Self::with) panic while the thread holds an
/// [`audio_thread`] mark.
///
/// [`Value`]: crate::Value
#[derive(Debug)]
pub struct LiveValue<T: Copy + Send> {
    live: Arc<Live<T>>,
}

impl<T: Copy + Send> Clone for LiveValue<T> {
    fn clone(&self) -> Self {
        LiveValue {
            live: Arc::clone(&self.live),
        }
    }
}

impl<T: Copy + PartialEq + Send + 'static> LiveValue<T> {
    /// Creates a value that rests at `rest`, tied to `set`, the plugin's
    /// parameter set, whose tick takes it. [`LiveValue`] shows one.
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`LiveValue`]
    /// says. [`from_ref`](Self::from_ref) makes one of any size.
    ///
    /// # Panics
    ///
    /// When `rest` isn't equal to itself, as a NaN isn't, because the value
    /// would then count as changed at every tick.
    pub fn new(rest: T, set: &ParamSet) -> Self {
        let () = ByValue::<T>::FITS;
        Self::from_ref(&rest, set)
    }

    /// Creates a value as [`new`](Self::new) does, and copies the resting
    /// value from `rest` to the heap, so the call puts none of the value on
    /// the stack, whatever its size.
    ///
    /// Give a large resting value as a `static`, such as `SILENT` below, so
    /// that `&SILENT` is the address of one value in static memory and the
    /// value is never built on the stack. A reference to a constant, or to an
    /// array written at the call, such as `&[0.0; 8192]`, points at static
    /// memory too, but Clippy's `large_stack_arrays` and `large_stack_frames`
    /// count such a constant as a local of the function that names it. So a
    /// crate that turns them on, as one that `cargo hapto init` writes does,
    /// gets a warning for each. A call such as `&Spectrum::new()` builds the
    /// value on the stack first, even when `new` is a `const fn`.
    ///
    /// # Examples
    ///
    /// A spectrum of 8,192 bins, 32 KiB, which the page's side reads where it
    /// is kept:
    ///
    /// ```
    /// use hapto_params::{LiveValue, ParamSet};
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq)]
    /// struct Spectrum {
    ///     bins: [f32; 8192],
    /// }
    ///
    /// static SILENT: Spectrum = Spectrum { bins: [0.0; 8192] };
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let spectrum = LiveValue::from_ref(&SILENT, &set);
    ///
    /// // The processor's writer changes the bins in place.
    /// let mut writer = spectrum.writer();
    /// writer.write_with(|spectrum| spectrum.bins[440] = 0.5);
    ///
    /// // After the tick, the plugin reads the loudest bin without a copy.
    /// # set.tick_live(true);
    /// let loudest = spectrum.with(|spectrum| spectrum.bins.iter().copied().fold(0.0, f32::max));
    /// assert_eq!(loudest, 0.5);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    ///
    /// # Panics
    ///
    /// When `rest` isn't equal to itself, as [`new`](Self::new) says.
    pub fn from_ref(rest: &T, set: &ParamSet) -> Self {
        assert!(
            is_itself(rest),
            "a live value's resting value isn't equal to itself, as a NaN isn't, so give it one \
             that is"
        );
        let rest = Heap::from_ref(rest);
        let (_, output) = triple_buffer(&rest);
        let live = Arc::new(Live {
            changes: AtomicU64::new(0),
            kept: Mutex::new(Kept {
                shown: rest.clone(),
                output,
                rest,
            }),
        });
        let ticked: Weak<Live<T>> = Arc::downgrade(&live);
        set.live().add(ticked);
        LiveValue { live }
    }

    /// Returns a writer for one activation's processor. No tick takes what
    /// the writer before it writes from then on, so the processor that the
    /// activation replaces may go on writing until it is dropped. Call it once
    /// for each activation, because a new writer takes the place of the one
    /// before.
    ///
    /// Thread: main.
    pub fn writer(&self) -> LiveWriter<T> {
        let mut kept = self.live.lock("LiveValue::writer");
        let (input, output) = triple_buffer(&kept.rest);
        kept.output = output;
        LiveWriter {
            input,
            rest: kept.rest.clone(),
            held: kept.rest.clone(),
        }
    }

    /// Returns a copy of the value that the last tick took, which the page
    /// shows.
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`LiveValue`]
    /// says. [`with`](Self::with) reads one of any size.
    ///
    /// Thread: any but audio.
    pub fn get(&self) -> T {
        let () = ByValue::<T>::FITS;
        *self.live.lock("LiveValue::get").shown
    }

    /// Calls `read` with the value that the last tick took, where it is kept,
    /// and returns what `read` returns. [`from_ref`](Self::from_ref) shows
    /// one.
    ///
    /// `read` runs under the lock that the tick stores the value under, which
    /// is not reentrant, and a tick holds one more lock while it waits for
    /// that one. So a tick waits until `read` returns, and `read` must do
    /// none of these, each of which can deadlock:
    ///
    /// - call [`get`](Self::get) or `with` on the same value;
    /// - call the same value's [`writer`](Self::writer);
    /// - make a live value with the same parameter set;
    /// - tick that set.
    ///
    /// Thread: any but audio.
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.live.lock("LiveValue::with").shown)
    }

    /// Returns how many ticks have found it changed.
    pub fn changes(&self) -> u64 {
        self.live.changes.load(Ordering::Acquire)
    }
}

/// The audio thread's end of a [`LiveValue`], which a processor keeps and
/// writes once a block.
///
/// Several blocks may run between two ticks, and the method called says which
/// of their values a tick takes:
///
/// - [`write_max`](LiveWriter::write_max): the largest. A level meter needs it,
///   because the newest would miss a peak in an earlier block.
/// - [`write`](Self::write): the newest, as for the keys held down.
/// - [`write_with`](Self::write_with): the newest, changed in place, for a
///   value too large to build on the audio thread's stack.
/// - [`merge`](Self::merge): all of them combined.
///
/// A write copies the value and swaps one atomic, whether or not a page is
/// open. It never waits, locks, allocates or frees.
///
/// The writer keeps its two copies of the value, the resting value and the
/// last value written, on the heap, where [`LiveValue::writer`] puts them. So a
/// processor that holds a writer stays small however large the value is.
///
/// Once it is dropped, a tick takes the resting value. Drop it off the audio
/// thread, as the processor that holds it is.
///
/// # Examples
///
/// A meter of the output's peak and of its RMS level, which takes the largest
/// peak and the newest RMS level:
///
/// ```
/// use hapto_params::LiveWriter;
///
/// #[derive(Debug, Clone, Copy, PartialEq)]
/// struct Level {
///     peak: f32,
///     rms: f32,
/// }
///
/// struct Meter {
///     level: LiveWriter<Level>,
/// }
///
/// impl Meter {
///     /// Called once per block, on the audio thread.
///     fn write(&mut self, peak: f32, rms: f32) {
///         self.level.merge(Level { peak, rms }, |earlier, now| Level {
///             peak: earlier.peak.max(now.peak),
///             ..now
///         });
///     }
/// }
/// #
/// # let set = hapto_params::ParamSet::from_decls([])?;
/// # let level = hapto_params::LiveValue::new(Level { peak: 0.0, rms: 0.0 }, &set);
/// # let mut meter = Meter { level: level.writer() };
/// # meter.write(0.9, 0.5);
/// # meter.write(0.25, 0.125);
/// # set.tick_live(true);
/// # assert_eq!(level.get(), Level { peak: 0.9, rms: 0.125 });
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// # Panics
///
/// In a build with `debug_assertions`, dropping it panics while the thread
/// holds an [`audio_thread`] mark.
#[derive(Debug)]
pub struct LiveWriter<T: Copy + Send> {
    input: Input<Heap<T>>,
    rest: Heap<T>,
    /// The last value written, which `merge` combines with while no tick has
    /// taken it, and which `write_with` changes in place. After a `fill` that
    /// panicked, it holds what `fill` left, which was never written.
    held: Heap<T>,
}

impl<T: Copy + Send> LiveWriter<T> {
    /// Writes `value` for the next tick to take, in place of any that no tick
    /// has taken yet. A level written this way loses a peak from an earlier
    /// block, so a meter uses [`write_max`](LiveWriter::write_max).
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`LiveValue`]
    /// says. [`write_with`](Self::write_with) writes one of any size.
    ///
    /// Thread: audio.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn write(&mut self, value: T) {
        let () = ByValue::<T>::FITS;
        *self.held = value;
        self.publish();
    }

    /// Changes the last value written in place with `fill`, and writes it for
    /// the next tick to take, as [`write`](Self::write) does.
    ///
    /// `fill` gets the last value that this writer wrote, whether or not a
    /// tick has taken it, or the resting value before its first write. So a
    /// `fill` that sets only some fields writes the others as they were, and
    /// one that rebuilds the value must set every field, such as clearing the
    /// keys that came up. A maximum taken in `fill` never falls, so combine
    /// the values written since the last tick with [`merge`](Self::merge) or
    /// [`write_max`](LiveWriter::write_max).
    ///
    /// Use it for a value of more than a few kilobytes, such as a spectrum or
    /// a view of every key, or for one that a block builds field by field. It
    /// is the one way to write a value of more than 16 KiB, as [`LiveValue`]
    /// says. `write` takes its value by value, so the caller may build it on
    /// the audio thread's stack, which a host may keep small. This method
    /// changes the value where the writer keeps it and copies it from there
    /// into the buffer that the tick reads, so the writer puts none of it on
    /// the stack. In a build without optimisation, an assignment of a large
    /// field inside `fill` still goes through the stack, but
    /// `copy_from_slice` doesn't, as the second example shows.
    ///
    /// `fill` runs on the audio thread, so it must not wait, lock, allocate or
    /// free either. If it panics, nothing is written, and the next
    /// `write_with` or `merge` starts from what `fill` left.
    ///
    /// Thread: audio.
    ///
    /// # Examples
    ///
    /// A spectrum of 8,192 bins, 32 KiB, whose bins fall by half in each block
    /// unless the block measures more:
    ///
    /// ```
    /// use std::iter::zip;
    ///
    /// use hapto_params::{LiveValue, LiveWriter, ParamSet};
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq)]
    /// struct Spectrum {
    ///     bins: [f32; 8192],
    /// }
    ///
    /// static SILENT: Spectrum = Spectrum { bins: [0.0; 8192] };
    ///
    /// struct Analyser {
    ///     /// What the block's analysis measured in each bin.
    ///     magnitudes: Vec<f32>,
    ///     spectrum: LiveWriter<Spectrum>,
    /// }
    ///
    /// impl Analyser {
    ///     /// Called once per block, on the audio thread, after the analysis.
    ///     fn show(&mut self) {
    ///         self.spectrum.write_with(|spectrum| {
    ///             for (bin, new) in zip(&mut spectrum.bins, &self.magnitudes) {
    ///                 *bin = new.max(*bin * 0.5);
    ///             }
    ///         });
    ///     }
    /// }
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let spectrum = LiveValue::from_ref(&SILENT, &set);
    /// let mut analyser = Analyser {
    ///     magnitudes: vec![0.0; 8192],
    ///     spectrum: spectrum.writer(),
    /// };
    ///
    /// // One block measures a peak in the first bin, and the next measures
    /// // nothing there.
    /// analyser.magnitudes[0] = 1.0;
    /// analyser.show();
    /// analyser.magnitudes[0] = 0.0;
    /// analyser.show();
    ///
    /// // So the first bin fell by half from the last value written.
    /// # set.tick_live(true);
    /// assert_eq!(spectrum.with(|spectrum| spectrum.bins[0]), 0.5);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    ///
    /// A view of every key that the processor builds in a buffer of its own
    /// and then writes whole. In a build without optimisation,
    /// `*shown = *view` copies the view to the audio thread's stack and from
    /// there to the writer. A slice copy is one `memcpy` in every build:
    ///
    /// ```
    /// use std::slice;
    ///
    /// use hapto_params::{LiveValue, LiveWriter, ParamSet};
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq)]
    /// struct View {
    ///     keys: [[f32; 64]; 128],
    /// }
    ///
    /// /// Called on the audio thread, once `view` is complete.
    /// fn show(writer: &mut LiveWriter<View>, view: &View) {
    ///     writer.write_with(|shown| {
    ///         slice::from_mut(shown).copy_from_slice(slice::from_ref(view));
    ///     });
    /// }
    ///
    /// static AT_REST: View = View { keys: [[0.0; 64]; 128] };
    /// static SOUNDING: View = View { keys: [[0.5; 64]; 128] };
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let view = LiveValue::from_ref(&AT_REST, &set);
    /// let mut writer = view.writer();
    /// show(&mut writer, &SOUNDING);
    /// # set.tick_live(true);
    /// assert!(view.with(|view| *view == SOUNDING));
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn write_with(&mut self, fill: impl FnOnce(&mut T)) {
        fill(&mut self.held);
        self.publish();
    }

    /// Writes `value`, combined with the last value written if no tick has
    /// taken that one yet. `combine` gets the last value and then `value`.
    /// [`LiveWriter`] shows one.
    ///
    /// A value that a tick takes while `combine` runs is combined all the
    /// same, so two ticks may take it. So use a `combine` that gives the same
    /// for a value twice as for once, such as a maximum, and not a sum.
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`LiveValue`]
    /// says, and no call merges such a value yet.
    ///
    /// Thread: audio.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn merge(&mut self, value: T, combine: impl FnOnce(T, T) -> T) {
        let () = ByValue::<T>::MERGES;
        *self.held = if self.input.consumed() {
            value
        } else {
            combine(*self.held, value)
        };
        self.publish();
    }

    /// Copies the last value written into the input buffer, which holds an
    /// older value, and publishes it.
    fn publish(&mut self) {
        self.input.input_buffer_mut().copy_from(&self.held);
        self.input.publish();
    }
}

impl LiveWriter<f32> {
    /// Writes the largest of `value` and those written since a tick last took
    /// one, so a level meter loses no peak. [`LiveValue`] shows one. Write a
    /// gain reduction as a positive number of decibels, so that the largest is
    /// the one to keep.
    ///
    /// A NaN counts as the resting value, and an infinity is written as the
    /// largest finite number, because JSON has none.
    ///
    /// Thread: audio.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn write_max(&mut self, value: f32) {
        self.merge(finite(value, *self.rest), larger);
    }
}

impl<const N: usize> LiveWriter<[f32; N]> {
    /// Writes the largest of each of `values` and those written in its place
    /// since a tick last took them, so a meter of several channels loses no
    /// peak. [`LiveValue`] shows one. Write a gain reduction as a positive
    /// number of decibels, so that the largest is the one to keep.
    ///
    /// A NaN counts as the resting value in its place, so it leaves the other
    /// channels as they are. An infinity is written as the largest finite
    /// number, because JSON has none.
    ///
    /// It doesn't compile for levels of more than 16 KiB, which is 4,096
    /// channels, as [`LiveValue`] says, and no call merges such a value yet.
    ///
    /// Thread: audio.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn write_max(&mut self, values: [f32; N]) {
        let () = ByValue::<[f32; N]>::MERGES;
        // This is `merge` with a maximum, written in place. `merge` passes
        // the arrays by value, which a build without optimisation copies
        // through the stack many times.
        let taken = self.input.consumed();
        let largest: &mut [f32; N] = &mut self.held;
        for ((largest, value), rest) in zip(zip(largest, &values), &*self.rest) {
            let value = finite(*value, *rest);
            *largest = if taken {
                value
            } else {
                larger(*largest, value)
            };
        }
        self.publish();
    }
}

impl<T: Copy + Send> Drop for LiveWriter<T> {
    fn drop(&mut self) {
        audio_thread::assert_not_here("dropping a LiveWriter");
        self.input.input_buffer_mut().copy_from(&self.rest);
        self.input.publish();
    }
}

/// A live value, as its handles share it.
#[derive(Debug)]
struct Live<T: Send> {
    /// How many ticks have found the value changed. A tick moves it after it
    /// unlocks the value, so one read under the lock is at least as new as a
    /// count read before it.
    changes: AtomicU64,
    kept: Mutex<Kept<T>>,
}

/// What a tick takes the value from and leaves it in.
#[derive(Debug)]
struct Kept<T: Send> {
    /// What the last tick took, which the page is bound to.
    shown: Heap<T>,
    /// The tick's end of the newest writer's buffer.
    output: Output<Heap<T>>,
    rest: Heap<T>,
}

impl<T: Send> Live<T> {
    /// Locks the value for `what`, which names the call in the panic that a
    /// debug build raises on the audio thread.
    fn lock(&self, what: &str) -> MutexGuard<'_, Kept<T>> {
        audio_thread::assert_not_here(what);
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A live value as its set ticks it, whatever its type.
trait Ticked: Send + Sync {
    /// Takes the newest value written, or the resting value if `playing`,
    /// which says whether the host runs blocks, is false.
    fn tick(&self, playing: bool);
}

impl<T: Copy + PartialEq + Send> Ticked for Live<T> {
    fn tick(&self, playing: bool) {
        let mut kept = self.lock("a live value's tick");
        let Kept {
            shown,
            output,
            rest,
        } = &mut *kept;
        // The value is compared and copied where the buffer or the lock keeps
        // it, so none of it goes on the stack.
        let newest: &T = if playing { output.read() } else { rest };
        // Most ticks find nothing new, and then compare the value only here.
        if **shown == *newest {
            return;
        }
        // One that isn't equal to itself would count as changed at every
        // tick.
        let value: &T = if is_itself(newest) {
            newest
        } else if **shown == **rest {
            return;
        } else {
            rest
        };
        shown.copy_from(value);
        drop(kept);
        self.changes.fetch_add(1, Ordering::Release);
    }
}

/// The live values made with one parameter set, held weakly.
#[derive(Debug, Default)]
pub(crate) struct LiveValues(Mutex<Vec<Weak<dyn Ticked>>>);

impl LiveValues {
    fn add(&self, live: Weak<dyn Ticked>) {
        self.lock().push(live);
    }

    /// Ticks each value that still has a handle, as [`Ticked::tick`] says.
    pub(crate) fn tick(&self, playing: bool) {
        self.lock().retain(|live| {
            let Some(live) = live.upgrade() else {
                return false;
            };
            live.tick(playing);
            true
        });
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Weak<dyn Ticked>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether `value` is equal to itself, as a NaN isn't.
#[expect(clippy::eq_op, reason = "a NaN isn't equal to itself")]
fn is_itself<T: PartialEq>(value: &T) -> bool {
    value == value
}

/// `value`, with a NaN as `rest` and an infinity as the largest finite number
/// of its sign. It reads `rest` each time, because a branch around that would
/// keep the compiler from handling several channels at once.
fn finite(value: f32, rest: f32) -> f32 {
    let value = if value.is_nan() { rest } else { value };
    value.clamp(f32::MIN, f32::MAX)
}

/// The larger of the two. `value` comes from [`finite`], so it is no NaN, and
/// [`f32::max`] would look for one again.
fn larger(held: f32, value: f32) -> f32 {
    if held > value { held } else { value }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    #[test]
    fn a_tick_lets_go_of_each_value_that_has_no_handle_left() {
        let set = ParamSet::from_decls([]).expect("valid");
        let _kept = LiveValue::new(0_u8, &set);
        let gone = LiveValue::new(0_u8, &set);
        // A writer keeps no value alive.
        let _writer = gone.writer();
        drop(gone);
        assert_eq!(set.live().lock().len(), 2);
        set.tick_live(true);
        assert_eq!(set.live().lock().len(), 1);
    }
}
