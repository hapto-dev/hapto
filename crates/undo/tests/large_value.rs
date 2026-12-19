//! Undo records and replays a plain value of a megabyte by reference, so its
//! enrolment, its tick, an undo and a redo put none of the value on the
//! stack. A stack overflow ends the whole process, so this test has a binary
//! of its own.

use std::hint::black_box;
use std::sync::Arc;

use hapto_params::{ParamSet, Value};
use hapto_undo::{Bound, History};

/// A megabyte, four times the stack that the test runs on.
const LARGE: usize = 1 << 20;

/// A plain value of 1 MiB.
type Bytes = [u8; LARGE];

/// Returns a plain value of 1 MiB whose bytes are all `byte`, made on the
/// heap, so it is never on the stack.
fn megabyte(byte: u8) -> Arc<Bytes> {
    let bytes: Arc<[u8]> = vec![byte; LARGE].into();
    bytes.try_into().expect("a megabyte")
}

/// Returns byte `index` of `bytes`. `black_box` hides how much of the value
/// is read, so an optimised build that lends a copy of the value keeps that
/// copy.
fn byte(bytes: &Bytes, index: usize) -> u8 {
    black_box(bytes)[index]
}

#[test]
fn undo_records_and_replays_a_megabyte_on_a_stack_of_256_kib() {
    let steps = || {
        let set = ParamSet::from_decls([]).expect("no declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let history = History::new(&ui, Bound::default()).expect("the first history");
        let large = Value::from_arc(megabyte(0), &set);
        history.enroll(&large, "large").expect("first");
        large.set_arc(megabyte(1));
        history.tick();
        let drag = large.begin();
        large.set_arc(megabyte(2));
        large.set_arc(megabyte(3));
        drop(drag);
        history.tick();
        assert_eq!(history.len(), 2, "a write and a gesture");
        let first = |large: &Value<Bytes>| large.with(|large| byte(large, 0));
        assert_eq!(history.undo(), Ok(true));
        assert_eq!(first(&large), 1);
        assert_eq!(history.undo(), Ok(true));
        assert_eq!(first(&large), 0);
        assert_eq!(history.redo(), Ok(true));
        assert_eq!(history.redo(), Ok(true));
        assert_eq!(large.with(|large| byte(large, LARGE - 1)), 3);
        drop((history, large));
    };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("undo of a plain value of 1 MiB".into())
            .stack_size(256 << 10)
            .spawn_scoped(scope, steps)
            .expect("a thread")
            .join()
            .expect("the steps");
    });
}
