//! A write in place of a live value needs no room on the stack for the
//! value. A stack overflow ends the whole process, so this test has a binary
//! of its own.

use hapto_params::{LiveValue, ParamSet};

#[test]
fn a_write_in_place_needs_no_room_for_the_value_on_the_stack() {
    /// A value of 1 MiB, four times the stack of the thread that writes it.
    #[derive(Clone, Copy, PartialEq)]
    struct Large([u8; 1 << 20]);
    // A debug build copies the value through its stack many times as it
    // makes the value and its writer, so they are made on a thread with room.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let set = ParamSet::from_decls([]).expect("valid");
            let large = LiveValue::new(Large([0; 1 << 20]), &set);
            let mut writer = large.writer();
            // A copy of the value on the writing thread's stack overflows it,
            // which ends the test binary with that thread's name. `black_box`
            // hides where the closure writes, so an optimised build of a write
            // that copies the value to the stack keeps that copy.
            let write = || {
                writer.write_with(|large| std::hint::black_box(large).0[1] = 1);
            };
            std::thread::scope(|scope| {
                std::thread::Builder::new()
                    .name("a write in place on a stack of 256 KiB".into())
                    .stack_size(256 << 10)
                    .spawn_scoped(scope, write)
                    .expect("a thread")
                    .join()
                    .expect("the write");
            });
            set.tick_live(true);
            assert_eq!(large.get().0[..3], [0, 1, 0]);
        })
        .expect("a thread")
        .join()
        .expect("the test");
}
