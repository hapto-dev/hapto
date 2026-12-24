//! Live values: which of the values that the audio thread wrote each tick
//! takes, when a tick takes the resting value instead, and where a write in
//! place starts.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use hapto_params::{LiveValue, LiveWriter, ParamSet};

fn set() -> Arc<ParamSet> {
    ParamSet::from_decls([]).expect("valid")
}

/// Ticks `set`, and returns what `live` then holds.
fn ticked<T: Copy + PartialEq + Send + 'static>(set: &ParamSet, live: &LiveValue<T>) -> T {
    set.tick_live(true);
    live.get()
}

#[test]
fn a_tick_takes_the_newest_value_written() {
    let set = set();
    let keys = LiveValue::new(0_u32, &set);
    let mut writer = keys.writer();
    assert_eq!(ticked(&set, &keys), 0);
    writer.write(3);
    writer.write(1);
    assert_eq!(keys.get(), 0, "no tick has taken it yet");
    assert_eq!(ticked(&set, &keys), 1);
    assert_eq!(ticked(&set, &keys), 1, "it stays until the next write");
}

/// A value with fields that a write in place may set one at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    keys: [u8; 4],
    pedal: bool,
}

#[test]
fn a_write_in_place_starts_from_the_last_value_written() {
    let set = set();
    let rest = View {
        keys: [0; 4],
        pedal: false,
    };
    let view = LiveValue::new(rest, &set);
    let mut writer = view.writer();
    writer.write_with(|view| {
        assert_eq!(*view, rest, "the first starts from the resting value");
        view.keys = [1, 2, 3, 4];
    });
    assert_eq!(ticked(&set, &view).keys, [1, 2, 3, 4]);
    writer.write_with(|view| view.pedal = true);
    let both = View {
        keys: [1, 2, 3, 4],
        pedal: true,
    };
    assert_eq!(ticked(&set, &view), both, "the keys stay as they were");
    writer.write(View {
        keys: [5; 4],
        pedal: false,
    });
    writer.write_with(|view| view.keys[0] = 9);
    let after_a_write = View {
        keys: [9, 5, 5, 5],
        pedal: false,
    };
    assert_eq!(ticked(&set, &view), after_a_write);
}

#[test]
fn a_tick_takes_the_newest_value_written_in_place() {
    let set = set();
    let keys = LiveValue::new(0_u32, &set);
    let mut writer = keys.writer();
    writer.write_with(|keys| *keys = 3);
    writer.write_with(|keys| *keys += 1);
    assert_eq!(keys.get(), 0, "no tick has taken it yet");
    assert_eq!(ticked(&set, &keys), 4);
    assert_eq!(ticked(&set, &keys), 4, "it stays until the next write");
    writer.write(7);
    writer.write_with(|keys| *keys *= 2);
    assert_eq!(ticked(&set, &keys), 14);
    writer.write_with(|keys| *keys = 1);
    writer.write(5);
    assert_eq!(ticked(&set, &keys), 5);
}

#[test]
fn merge_combines_with_a_value_written_in_place() {
    let set = set();
    let count = LiveValue::new(0_i32, &set);
    let mut writer = count.writer();
    writer.write_with(|count| *count = 1);
    writer.merge(2, |last, value| last * 10 + value);
    assert_eq!(ticked(&set, &count), 12);
    // Once a tick has taken the value, a merge doesn't combine with it.
    writer.write_with(|count| *count = 3);
    assert_eq!(ticked(&set, &count), 3);
    writer.merge(4, |_, _| panic!("no value waits"));
    assert_eq!(ticked(&set, &count), 4);
}

#[test]
fn a_new_writer_s_first_write_in_place_starts_from_the_resting_value() {
    let set = set();
    let keys = LiveValue::new(7_u32, &set);
    let mut old = keys.writer();
    old.write(3);
    assert_eq!(ticked(&set, &keys), 3);
    // The writer that takes its place starts from the resting value, and not
    // from what the one before wrote, which the page still shows.
    let mut new = keys.writer();
    new.write_with(|keys| {
        assert_eq!(*keys, 7);
        *keys += 1;
    });
    assert_eq!(ticked(&set, &keys), 8);
}

#[test]
fn a_write_in_place_after_a_resting_tick_starts_from_the_value_before() {
    let set = set();
    let keys = LiveValue::new(0_u32, &set);
    let mut writer = keys.writer();
    writer.write(5);
    assert_eq!(ticked(&set, &keys), 5);
    set.tick_live(false);
    assert_eq!(keys.get(), 0);
    // When blocks come back, so does the last value written.
    writer.write_with(|keys| *keys += 1);
    assert_eq!(ticked(&set, &keys), 6);
}

#[test]
fn a_write_in_place_that_panics_writes_nothing_and_the_next_starts_from_what_it_left() {
    let set = set();
    let rest = View {
        keys: [0; 4],
        pedal: false,
    };
    let view = LiveValue::new(rest, &set);
    let mut writer = view.writer();
    writer.write_with(|view| view.keys[0] = 1);
    let panicked = panic::catch_unwind(AssertUnwindSafe(|| {
        writer.write_with(|view| {
            view.keys[1] = 2;
            panic!("a fill that panics halfway");
        });
    }));
    assert!(panicked.is_err());
    let first = View {
        keys: [1, 0, 0, 0],
        pedal: false,
    };
    assert_eq!(ticked(&set, &view), first, "nothing was written");
    writer.write_with(|view| view.pedal = true);
    let left = View {
        keys: [1, 2, 0, 0],
        pedal: true,
    };
    assert_eq!(ticked(&set, &view), left);
}

#[test]
fn a_writer_of_a_large_value_is_small() {
    // A processor holds its writers, and an activation moves the processor.
    assert!(size_of::<LiveWriter<[u8; 1 << 20]>>() <= 4 * size_of::<usize>());
}

#[test]
fn a_tick_takes_the_largest_value_written_since_the_one_before() {
    let set = set();
    let level = LiveValue::new(0.0_f32, &set);
    let mut writer = level.writer();
    for peak in [0.25, 0.9, 0.5] {
        writer.write_max(peak);
    }
    assert_eq!(ticked(&set, &level), 0.9);
    // Once taken, the peak is over, so the next write starts again.
    writer.write_max(0.5);
    assert_eq!(ticked(&set, &level), 0.5);
    // Below zero too, as a level in decibels is.
    writer.write_max(-20.0);
    writer.write_max(-60.0);
    assert_eq!(ticked(&set, &level), -20.0);
}

#[test]
fn a_tick_takes_the_largest_of_each_channel() {
    let set = set();
    let level = LiveValue::new([0.0_f32; 2], &set);
    let mut writer = level.writer();
    writer.write_max([0.5, 0.25]);
    writer.write_max([0.125, 0.75]);
    assert_eq!(ticked(&set, &level), [0.5, 0.75]);
    writer.write_max([0.125, 0.25]);
    assert_eq!(ticked(&set, &level), [0.125, 0.25]);
}

#[test]
fn the_largest_of_each_channel_is_what_merge_gives_with_a_maximum() {
    /// What each step does to a writer, between two ticks or at one.
    enum Step {
        Max([f32; 3]),
        Write([f32; 3]),
        InPlace(f32),
        Tick(bool),
    }
    let set = set();
    let levels = LiveValue::new([0.0_f32, -60.0, 1.0], &set);
    let merged = LiveValue::new([0.0_f32, -60.0, 1.0], &set);
    let mut writers = (levels.writer(), merged.writer());
    let steps = [
        Step::Max([0.5, -20.0, 0.0]),
        Step::Max([0.25, -10.0, f32::NAN]),
        Step::Tick(true),
        Step::Max([0.125, f32::NEG_INFINITY, 2.0]),
        Step::Write([0.0, 0.0, 0.0]),
        Step::Max([f32::INFINITY, -1.0, -1.0]),
        Step::Tick(true),
        Step::InPlace(0.75),
        Step::Max([0.5, 0.5, 0.5]),
        Step::Tick(false),
        Step::Max([f32::NAN, 0.25, 0.25]),
        Step::Tick(true),
    ];
    for step in steps {
        match step {
            Step::Max(values) => {
                writers.0.write_max(values);
                let rest = [0.0_f32, -60.0, 1.0];
                let mut finite = values;
                for (value, rest) in finite.iter_mut().zip(rest) {
                    let value_or_rest = if value.is_nan() { rest } else { *value };
                    *value = value_or_rest.clamp(f32::MIN, f32::MAX);
                }
                writers.1.merge(finite, |mut largest, values| {
                    for (largest, value) in largest.iter_mut().zip(values) {
                        *largest = largest.max(value);
                    }
                    largest
                });
            }
            Step::Write(values) => {
                writers.0.write(values);
                writers.1.write(values);
            }
            Step::InPlace(first) => {
                writers.0.write_with(|levels| levels[0] = first);
                writers.1.write_with(|levels| levels[0] = first);
            }
            Step::Tick(playing) => {
                set.tick_live(playing);
                assert_eq!(levels.get(), merged.get());
            }
        }
    }
    assert_eq!(levels.get(), [0.75, 0.5, 0.5]);
    assert_eq!(levels.changes(), merged.changes());
}

#[test]
fn a_value_taken_while_the_next_is_merged_is_shown_twice_and_never_lost() {
    let set = set();
    let level = LiveValue::new(0.0_f32, &set);
    let mut writer = level.writer();
    writer.write_max(0.9);
    // The tick lands between the check for a value that waits and the write
    // of the two combined, which is the only place where they can race.
    writer.merge(0.1, |held, now| {
        assert_eq!(ticked(&set, &level), 0.9);
        held.max(now)
    });
    assert_eq!(ticked(&set, &level), 0.9);
    writer.write_max(0.1);
    assert_eq!(ticked(&set, &level), 0.1);
}

#[test]
fn merge_combines_the_last_value_written_with_the_one_it_is_given() {
    let set = set();
    let count = LiveValue::new(0_i32, &set);
    let mut writer = count.writer();
    writer.merge(1, |_, _| panic!("no value waits"));
    let mut combined = Vec::new();
    for value in [2, 3] {
        writer.merge(value, |last, value| {
            combined.push((last, value));
            last * 10 + value
        });
    }
    assert_eq!(combined, [(1, 2), (12, 3)]);
    assert_eq!(ticked(&set, &count), 123);
}

#[test]
fn a_plain_write_replaces_the_largest_so_far() {
    let set = set();
    let level = LiveValue::new(0.0_f32, &set);
    let mut writer = level.writer();
    writer.write_max(0.9);
    writer.write(0.25);
    writer.write_max(0.5);
    assert_eq!(ticked(&set, &level), 0.5);
}

#[test]
fn only_a_value_that_differs_counts_as_a_change() {
    let set = set();
    let level = LiveValue::new(0.0_f32, &set);
    let mut writer = level.writer();
    for value in [0.0, 0.5, 0.5, 0.5] {
        writer.write(value);
        set.tick_live(true);
        set.tick_live(true);
    }
    assert_eq!(level.changes(), 1);
}

#[test]
fn a_nan_is_the_resting_value_and_counts_as_one_change() {
    let set = set();
    let level = LiveValue::new([0.0_f32; 2], &set);
    let mut writer = level.writer();
    writer.write([0.5, 0.5]);
    assert_eq!(ticked(&set, &level), [0.5, 0.5]);
    for _ in 0..3 {
        writer.write([0.5, f32::NAN]);
        assert_eq!(ticked(&set, &level), [0.0, 0.0]);
    }
    assert_eq!(level.changes(), 2);
}

#[test]
fn the_largest_value_is_a_finite_number_whatever_is_written() {
    let set = set();
    let level = LiveValue::new(0.0_f32, &set);
    let mut writer = level.writer();
    writer.write_max(f32::NAN);
    writer.write_max(0.5);
    writer.write_max(f32::NAN);
    assert_eq!(ticked(&set, &level), 0.5);
    writer.write_max(f32::INFINITY);
    assert_eq!(ticked(&set, &level), f32::MAX);
    writer.write_max(f32::NEG_INFINITY);
    assert_eq!(ticked(&set, &level), f32::MIN);
    writer.write_max(f32::NAN);
    assert_eq!(
        ticked(&set, &level),
        0.0,
        "a NaN alone is the resting value"
    );
    let silent = LiveValue::new(f32::NEG_INFINITY, &set);
    let mut writer = silent.writer();
    writer.write_max(f32::NAN);
    assert_eq!(ticked(&set, &silent), f32::MIN, "an infinite one too");
}

#[test]
fn a_nan_is_its_own_channel_s_resting_value_and_leaves_the_others() {
    let set = set();
    let level = LiveValue::new([-60.0_f32, -40.0], &set);
    let mut writer = level.writer();
    writer.write_max([f32::NAN, -20.0]);
    assert_eq!(ticked(&set, &level), [-60.0, -20.0]);
    writer.write_max([-10.0, f32::NAN]);
    writer.write_max([f32::NAN, f32::NAN]);
    assert_eq!(ticked(&set, &level), [-10.0, -40.0]);
    writer.write_max([f32::INFINITY, f32::NAN]);
    assert_eq!(ticked(&set, &level), [f32::MAX, -40.0]);
}

#[test]
#[should_panic(expected = "isn't equal to itself, as a NaN isn't")]
fn a_resting_value_that_is_a_nan_panics() {
    let _ = LiveValue::new(f32::NAN, &set());
}

#[test]
#[should_panic(expected = "isn't equal to itself, as a NaN isn't")]
fn a_resting_value_from_a_reference_that_is_a_nan_panics() {
    let _ = LiveValue::from_ref(&[0.0, f32::NAN], &set());
}

#[test]
fn a_value_made_from_a_reference_rests_at_a_copy_of_it() {
    let set = set();
    let mut rest = View {
        keys: [7; 4],
        pedal: true,
    };
    let view = LiveValue::from_ref(&rest, &set);
    // The value keeps a copy of its own, which a later change doesn't reach.
    rest.keys = [0; 4];
    assert_ne!(view.get(), rest);
    let made = View {
        keys: [7; 4],
        pedal: true,
    };
    assert_eq!(view.get(), made);
    let mut writer = view.writer();
    writer.write_with(|view| {
        assert_eq!(*view, made, "the writer starts from it too");
        view.pedal = false;
    });
    assert!(!ticked(&set, &view).pedal);
    set.tick_live(false);
    assert_eq!(view.get(), made, "at rest");
    drop(writer);
    assert_eq!(ticked(&set, &view), made, "once the writer is gone");
}

#[test]
fn a_read_by_reference_lends_what_the_last_tick_took() {
    let set = set();
    let keys = LiveValue::new([0_u8; 4], &set);
    let mut writer = keys.writer();
    writer.write([1, 2, 3, 4]);
    assert_eq!(keys.with(|keys| keys[3]), 0, "no tick has taken it yet");
    set.tick_live(true);
    writer.write([5; 4]);
    assert_eq!(keys.with(|keys| *keys), [1, 2, 3, 4]);
    assert_eq!(keys.with(|keys| *keys), keys.get());
    assert_eq!(keys.clone().with(|keys| keys[0]), 1, "each handle reads it");
    // A read on another thread, which has another stack, lends the same
    // place, so it is the value's own and not a copy on the reader's stack.
    let place = |keys: &[u8; 4]| (&raw const *keys).addr();
    let elsewhere = thread::scope(|scope| scope.spawn(|| keys.with(place)).join());
    assert_eq!(keys.with(place), elsewhere.expect("the read"));
}

#[test]
fn a_read_that_panics_leaves_the_value_to_the_next_read_and_tick() {
    let set = set();
    let level = LiveValue::new(0.25_f32, &set);
    let mut writer = level.writer();
    let panicked = panic::catch_unwind(AssertUnwindSafe(|| {
        level.with(|_| panic!("a read that panics"));
    }));
    assert!(panicked.is_err());
    assert_eq!(level.with(|level| *level), 0.25);
    writer.write(0.5);
    assert_eq!(ticked(&set, &level), 0.5);
}

#[test]
fn a_dropped_writer_leaves_the_resting_value() {
    let set = set();
    let keys = LiveValue::new(7_u32, &set);
    let mut writer = keys.writer();
    writer.write(1);
    assert_eq!(ticked(&set, &keys), 1);
    writer.write(2);
    drop(writer);
    assert_eq!(ticked(&set, &keys), 7);
}

#[test]
fn a_new_writer_replaces_the_one_before_which_may_still_write() {
    let set = set();
    let keys = LiveValue::new(0_u32, &set);
    let mut old = keys.writer();
    old.write(1);
    assert_eq!(ticked(&set, &keys), 1);
    // An activation makes the new processor while the old one plays on.
    let mut new = keys.writer();
    old.write(2);
    assert_eq!(ticked(&set, &keys), 0, "neither shows");
    new.write(3);
    old.write(4);
    assert_eq!(ticked(&set, &keys), 3);
    drop(old);
    assert_eq!(ticked(&set, &keys), 3, "the old one's end is no end");
}

#[test]
fn a_value_rests_while_the_host_runs_no_blocks_and_comes_back_when_it_does() {
    let set = set();
    let keys = LiveValue::new(0_u32, &set);
    let mut writer = keys.writer();
    writer.write(5);
    assert_eq!(ticked(&set, &keys), 5);
    set.tick_live(false);
    assert_eq!(keys.get(), 0);
    // A processor that writes only what changed writes nothing here.
    assert_eq!(ticked(&set, &keys), 5);
}

#[test]
fn each_value_of_a_set_is_taken_while_it_has_a_handle() {
    let (set, other) = (set(), set());
    let level = LiveValue::new(0.0_f32, &set);
    let gone = LiveValue::new(0_u8, &set);
    let handle = level.clone();
    let apart = LiveValue::new(0_u8, &other);
    let (mut writer, mut orphan, mut apart_writer) =
        (level.writer(), gone.writer(), apart.writer());
    drop((level, gone));
    writer.write(0.5);
    orphan.write(1);
    apart_writer.write(1);
    assert_eq!(ticked(&set, &handle), 0.5);
    assert_eq!(apart.get(), 0, "another set's tick takes its own");
}

#[test]
fn a_writer_goes_to_the_audio_thread_and_a_value_to_any_other() {
    fn sent<T: Send>() {}
    fn shared<T: Send + Sync>() {}
    sent::<LiveWriter<f32>>();
    shared::<LiveValue<f32>>();
}

/// A value of 64 words that all hold one number, so that a read which is
/// part one value and part another shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Numbered([u64; 64]);

impl Numbered {
    /// Returns the value's number.
    ///
    /// # Panics
    ///
    /// When its words differ, which is a torn read.
    fn number(&self) -> u64 {
        let [first, rest @ ..] = &self.0;
        assert!(rest.iter().all(|word| word == first), "a torn read");
        *first
    }
}

/// Sets its flag as it drops, so that the threads which wait for the flag end
/// when the thread that holds this panics too.
struct Done<'a>(&'a AtomicBool);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[test]
fn a_reader_never_sees_a_torn_or_an_older_value_while_others_write_and_tick() {
    // Few enough for Miri, which runs this test with the three threads.
    let writes: u64 = if cfg!(miri) { 100 } else { 100_000 };
    let set = set();
    let live = LiveValue::from_ref(&Numbered([0; 64]), &set);
    let mut writer = live.writer();
    let ticked = AtomicBool::new(false);
    thread::scope(|scope| {
        let _ticked = Done(&ticked);
        let audio = scope.spawn(|| {
            for number in 1..=writes {
                writer.write_with(|numbered| numbered.0.fill(number));
                thread::yield_now();
            }
        });
        scope.spawn(|| {
            let mut last = 0;
            while !ticked.load(Ordering::Acquire) {
                let seen = live.with(Numbered::number);
                assert!(seen >= last, "{seen} after {last}");
                last = seen;
                thread::yield_now();
            }
        });
        while !audio.is_finished() {
            set.tick_live(true);
        }
        // The last write may land after the last tick, and `is_finished`
        // orders nothing, so the tick's load of the buffer's dirty bit could
        // still read the bit from before that write. The join orders every
        // write before the tick.
        audio.join().expect("the writing thread");
        set.tick_live(true);
    });
    assert_eq!(live.with(Numbered::number), writes);
}

#[test]
fn a_value_read_after_the_change_count_is_at_least_as_new_as_the_count() {
    // A page reads the count and then the value, and keeps the count as the
    // one it has shown. A count that moved before its value was stored would
    // let a page keep the value before it for good.
    let changes: u64 = if cfg!(miri) { 50 } else { 100_000 };
    let set = set();
    let live = LiveValue::from_ref(&Numbered([0; 64]), &set);
    let mut writer = live.writer();
    let ticked = AtomicBool::new(false);
    thread::scope(|scope| {
        let _ticked = Done(&ticked);
        // Several readers, so that one is often between its two reads as the
        // tick lets go of the value.
        for _ in 0..3 {
            scope.spawn(|| {
                while !ticked.load(Ordering::Acquire) {
                    let count = live.changes();
                    let number = live.with(Numbered::number);
                    // Each change raises the number by one, from 0.
                    assert!(number >= count, "a count of {count}, then value {number}");
                }
            });
        }
        for number in 1..=changes {
            writer.write_with(|numbered| numbered.0.fill(number));
            set.tick_live(true);
        }
    });
    assert_eq!(live.changes(), changes);
}

#[test]
fn no_peak_is_lost_while_another_thread_ticks() {
    const WRITES: usize = if cfg!(miri) { 200 } else { 100_000 };
    /// What write `index` writes: a spike now and then, over a low level.
    fn peak(index: usize) -> f32 {
        let spike = index.is_multiple_of(7) || index.is_multiple_of(11);
        if spike { (index % 97) as f32 } else { 0.0 }
    }
    /// One tick: how many writes had ended before it, how many had begun by
    /// its end, and what it took.
    struct Tick {
        ended: usize,
        begun: usize,
        took: f32,
    }
    let set = set();
    let level = LiveValue::new(0.0_f32, &set);
    let mut writer = level.writer();
    let (begun, ended) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let tick = || {
        let ended = ended.load(Ordering::SeqCst);
        let took = ticked(&set, &level);
        let begun = begun.load(Ordering::SeqCst);
        Tick { ended, begun, took }
    };
    let mut ticks = Vec::new();
    std::thread::scope(|scope| {
        let audio = scope.spawn(|| {
            for index in 0..WRITES {
                begun.store(index + 1, Ordering::SeqCst);
                writer.write_max(peak(index));
                ended.store(index + 1, Ordering::SeqCst);
            }
        });
        while !audio.is_finished() {
            ticks.push(tick());
        }
    });
    ticks.push(tick());
    // The first tick that began once a write had ended, or one before it
    // that ended after the write began, took at least what it wrote.
    let mut last = 0;
    for index in 0..WRITES {
        while ticks[last].ended <= index {
            last += 1;
        }
        let shown = ticks[..=last]
            .iter()
            .rev()
            .take_while(|tick| tick.begun > index)
            .any(|tick| tick.took >= peak(index));
        assert!(shown, "write {index}, a peak of {}, was lost", peak(index));
    }
}
