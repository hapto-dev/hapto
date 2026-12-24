//! A plain value of 8 KiB, the largest that `Value::new` makes, fits a stack
//! of 512 KiB on every path that undo takes it through, half of what the main
//! thread of a Windows program usually has. A stack overflow ends the whole
//! process, so this test has a binary of its own.

use hapto_params::{ParamSet, Value};
use hapto_undo::{Bound, History};

/// A value at the limit.
type Large = [u8; 8 << 10];

/// Returns a value whose bytes are all `byte`, from a frame of its own. A
/// build without optimisation keeps a slot for every large temporary that a
/// function names, all at once, so the test's own frame would otherwise hold
/// one for each value that it writes.
#[inline(never)]
fn large(byte: u8) -> Large {
    [byte; 8 << 10]
}

/// Runs `step` on a thread named `name` with a stack of 512 KiB, which ends
/// the test binary with that name if it overflows.
fn on_a_small_stack(name: &str, step: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name.into())
            .stack_size(512 << 10)
            .spawn_scoped(scope, step)
            .expect("a thread")
            .join()
            .expect(name);
    });
}

#[test]
fn a_plain_value_at_the_limit_goes_through_undo_on_a_stack_of_512_kib() {
    on_a_small_stack("a plain value of 8 KiB", || {
        let set = ParamSet::from_decls([]).expect("valid");
        let ui = set.take_ui().expect("the first UI handle");
        let history = History::new(&ui, Bound::default()).expect("the first history");
        let writer = set.clock().writer();
        let value = Value::new(large(0), &set);
        history
            .enroll(&value, "Large")
            .expect("the first enrolment");

        value.set(large(1));
        history.tick();
        // A restore during the gesture, which goes on from what it wrote.
        let drag = value.begin();
        drag.set(large(2));
        {
            let _applying = writer.applying();
            value.set(large(3));
        }
        drag.set(large(4));
        drop(drag);
        assert!(value.set_if_changed(large(5)));
        assert!(!value.set_if_changed(large(5)));
        history.tick();
        assert_eq!(value.read().value[0], 5);

        assert_eq!(history.len(), 3);
        assert_eq!(history.undo(), Ok(true));
        assert_eq!(value.get()[0], 4);
        assert_eq!(history.undo(), Ok(true));
        assert_eq!(value.get()[0], 3, "the gesture, from the restore in it");
        assert_eq!(history.undo(), Ok(true));
        assert_eq!(value.get()[0], 0);
        assert_eq!(history.redo(), Ok(true));
        assert_eq!(value.get()[0], 1);
        assert_eq!(history.redo(), Ok(true));
        assert_eq!(value.get()[0], 4);

        // A whole restore, which clears the history at its next step.
        writer.stored();
        {
            let _applying = writer.applying();
            value.set(large(6));
        }
        writer.completed();
        history.tick();
        assert!(history.is_empty());
        assert_eq!(value.get()[0], 6);
    });
}
