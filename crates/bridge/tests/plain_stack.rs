//! A page writes a plain value of 8 KiB, the largest that `Value::new` makes,
//! and undo takes it back, on the stack that the main thread of a Windows
//! program usually has. Longer data in a `Vec` or an `Arc` takes a quarter of
//! that. A stack overflow ends the whole process, so this test has a binary of
//! its own.

use std::sync::Arc;

use hapto_bridge::{BoundValues, Dispatcher, PROTOCOL_VERSION};
use hapto_params::{ParamSet, Value};
use hapto_undo::{Bound, History, UndoEq, UndoSize, undo_by_eq};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// A value at the limit: four structs that each hold all of it, and that each
/// add copies as serde reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Song {
    part: Part,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Part {
    pattern: Pattern,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Pattern {
    grid: Grid,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Grid {
    steps: [[[i32; 4]; 32]; 16],
}

undo_by_eq!(Song);

const _: () = assert!(size_of::<Song>() == 8 << 10);

/// Runs `step` on a thread named `name` with a stack of `kib` KiB, which ends
/// the test binary with that name if it overflows.
fn on_a_stack(kib: usize, name: &str, step: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name.into())
            .stack_size(kib << 10)
            .spawn_scoped(scope, step)
            .expect("a thread")
            .join()
            .expect(name);
    });
}

/// Binds a value holding `first`, and has the page write `second` to it, then
/// undoes the write and redoes it.
fn page_writes<T>(first: &T, second: &T)
where
    T: Clone + PartialEq + Serialize + DeserializeOwned + Send + UndoEq + UndoSize + 'static,
{
    let set = ParamSet::from_decls([]).expect("no declarations");
    let ui = set.take_ui().expect("the first UI handle");
    let history = History::new(&ui, Bound::default()).expect("the first history");
    let value = Value::new(first.clone(), &set);
    history.enroll(&value, "Edit").expect("the first enrolment");
    let values = BoundValues::new().value("grid", &value);
    let mut native = Dispatcher::new(ui, values, Vec::<String>::new());
    let ready = json!({ "type": "ready", "protocol": PROTOCOL_VERSION });
    native.receive(&ready.to_string());

    let write = json!({ "type": "setValue", "key": "grid", "value": second });
    native.receive(&write.to_string());
    history.tick();
    native.tick();
    assert!(value.get() == *second, "the page's write");
    assert_eq!(history.undo(), Ok(true));
    assert!(value.get() == *first, "the undo");
    assert_eq!(history.redo(), Ok(true));
    assert!(value.get() == *second, "the redo");
}

#[test]
fn a_page_writes_a_value_at_the_limit_on_a_stack_of_1_mib() {
    on_a_stack(1 << 10, "a song of 8 KiB", || {
        let mut second = Song::default();
        second.part.pattern.grid.steps[3][5] = [1, 2, 3, 4];
        page_writes(&Song::default(), &second);
    });
}

#[test]
fn a_page_writes_a_vec_of_40_kib_on_a_stack_of_256_kib() {
    on_a_stack(256, "a `Vec` of 40 KiB", || {
        page_writes(&vec![0.0_f32; 10 << 10], &vec![0.5; 10 << 10]);
    });
}

#[test]
fn a_page_writes_a_shared_slice_of_40_kib_on_a_stack_of_256_kib() {
    on_a_stack(256, "a shared slice of 40 KiB", || {
        let [first, second] = [0.0_f32, 0.5].map(|level| Arc::from(vec![level; 10 << 10]));
        page_writes::<Arc<[f32]>>(&first, &second);
    });
}
