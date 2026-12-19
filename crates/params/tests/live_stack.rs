//! A live value's write in place and its tick put none of the value on the
//! stack. A stack overflow ends the whole process, so these tests have a
//! binary of their own.

use std::hint::black_box;

use hapto_params::{LiveValue, ParamSet};

/// A value of 1 MiB, four times the stack of the thread that writes or ticks
/// it.
#[derive(Clone, Copy)]
struct Large([u8; 1 << 20]);

/// `black_box` hides how the bytes are read, so an optimised build of a tick
/// that compares through a copy of the value keeps that copy.
impl PartialEq for Large {
    fn eq(&self, other: &Self) -> bool {
        black_box(&self.0) == black_box(&other.0)
    }
}

static REST: Large = Large([0; 1 << 20]);

/// Runs `step` on a thread named `name` with a stack of 256 KiB. A copy of the
/// value on its stack overflows it, which ends the test binary with that
/// thread's name.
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

/// Returns the first three bytes of what the last tick took. `black_box`
/// hides how much of the value is read, so an optimised build of a read that
/// copies the value keeps that copy.
fn shown(large: &LiveValue<Large>) -> [u8; 3] {
    large.with(|large| {
        let bytes = &black_box(large).0;
        [bytes[0], bytes[1], bytes[2]]
    })
}

#[test]
fn a_write_in_place_needs_no_room_for_the_value_on_the_stack() {
    let set = ParamSet::from_decls([]).expect("valid");
    let large = LiveValue::from_ref(&REST, &set);
    let mut writer = large.writer();
    // `black_box` hides where the closure writes, so an optimised build of a
    // write that copies the value to the stack keeps that copy.
    on_a_small_stack("a write in place on a stack of 256 KiB", || {
        writer.write_with(|large| black_box(large).0[1] = 1);
    });
    set.tick_live(true);
    assert_eq!(shown(&large), [0, 1, 0]);
}

#[test]
fn a_tick_needs_no_room_for_the_value_on_the_stack() {
    let set = ParamSet::from_decls([]).expect("valid");
    let large = LiveValue::from_ref(&REST, &set);
    let mut writer = large.writer();
    writer.write_with(|large| large.0[1] = 1);
    on_a_small_stack("a tick on a stack of 256 KiB", || set.tick_live(true));
    assert_eq!(shown(&large), [0, 1, 0]);
    // While the host runs no blocks, the tick takes the resting value.
    on_a_small_stack("a resting tick on a stack of 256 KiB", || {
        set.tick_live(false);
    });
    assert_eq!(shown(&large), [0, 0, 0]);
}
