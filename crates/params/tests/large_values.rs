//! A live value's calls by reference need no more stack for a larger value,
//! and a call that takes or returns the value by value fits the same stack at
//! the largest size that it compiles for. A stack overflow ends the whole
//! process, so these tests have a binary of their own.

use std::hint::black_box;

use hapto_params::{LiveValue, ParamSet};

/// A megabyte, four times the stack that each test runs on.
const LARGE: usize = 1 << 20;

/// A value of 1 MiB.
#[derive(Clone, Copy)]
struct Large([u8; LARGE]);

/// `black_box` hides how the bytes are read, so an optimised build that
/// compares through a copy of the value keeps that copy.
impl PartialEq for Large {
    fn eq(&self, other: &Self) -> bool {
        black_box(&self.0) == black_box(&other.0)
    }
}

/// Returns byte `index` of `large`. `black_box` hides how much of the value
/// is read, so an optimised build that lends a copy of the value keeps that
/// copy.
fn byte(large: &Large, index: usize) -> u8 {
    black_box(large).0[index]
}

static REST: Large = Large([0; LARGE]);

/// Levels of 16 KiB, the largest value that a call takes or returns by value.
type Levels = [f32; 4096];

/// Runs `step` on a thread named `name` with a stack of 256 KiB, which ends
/// the test binary with that name if it overflows.
fn on_a_small_stack(name: &str, step: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name.into())
            .stack_size(256 << 10)
            .spawn_scoped(scope, step)
            .expect("a thread")
            .join()
            .expect(name);
    });
}

#[test]
fn every_call_by_reference_runs_a_megabyte_on_a_stack_of_256_kib() {
    on_a_small_stack("a live value of 1 MiB", || {
        let set = ParamSet::from_decls([]).expect("valid");
        let large = LiveValue::from_ref(&REST, &set);
        let page = large.clone();
        let mut writer = large.writer();
        writer.write_with(|large| black_box(large).0[1] = 1);
        set.tick_live(true);
        assert_eq!(page.with(|large| byte(large, 1)), 1);
        assert_eq!(large.changes(), 1);
        set.tick_live(false);
        assert_eq!(page.with(|large| byte(large, 1)), 0, "at rest");
        writer.write_with(|large| black_box(large).0[2] = 2);
        set.tick_live(true);
        assert_eq!(page.with(|large| (byte(large, 1), byte(large, 2))), (1, 2));
        // The next activation's writer starts from the resting value, and
        // the one before it drops once its processor does.
        let mut next = large.writer();
        drop(writer);
        next.write_with(|large| black_box(large).0[3] = 3);
        set.tick_live(true);
        assert_eq!(page.with(|large| (byte(large, 2), byte(large, 3))), (0, 3));
        drop(next);
        set.tick_live(true);
        assert_eq!(page.with(|large| byte(large, 3)), 0, "the writer is gone");
        assert_eq!(large.changes(), 5);
        drop((large, page));
        set.tick_live(true);
    });
}

/// Runs `step` in a frame of its own. A build without optimisation keeps a
/// slot for every large temporary that a function names, all at once, so the
/// steps of one test would otherwise add up in its frame.
#[inline(never)]
fn alone<R>(step: impl FnOnce() -> R) -> R {
    step()
}

/// Returns levels that are all `level`, from a frame of its own.
#[inline(never)]
fn levels(level: f32) -> Levels {
    [level; 4096]
}

#[test]
fn a_live_value_at_the_limit_is_passed_by_value_on_a_stack_of_256_kib() {
    on_a_small_stack("a live value of 16 KiB by value", || {
        let set = ParamSet::from_decls([]).expect("valid");
        let live = alone(|| LiveValue::new(levels(0.0), &set));
        let mut writer = live.writer();
        alone(|| writer.write(levels(0.25)));
        alone(|| writer.merge(levels(0.5), |earlier, _| earlier));
        alone(|| writer.write_max(levels(0.125)));
        set.tick_live(true);
        assert_eq!(alone(|| live.get()[4095]), 0.25);
    });
}
