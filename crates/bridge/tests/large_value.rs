//! A dispatcher reads a bound live value or plain value where it is kept, so
//! its snapshot and its tick put none of the value on the stack, and a write
//! from the page holds a plain value on the stack only while it decodes it. A
//! stack overflow ends the whole process, so these tests have a binary of
//! their own.

use std::sync::Arc;

use hapto_bridge::{BoundValues, Dispatcher, NativeMessage, PROTOCOL_VERSION};
use hapto_params::{LiveValue, ParamSet, Value};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::json;

/// A view of 1 MiB, four times the stack of the thread that reads it, which
/// the page gets as its first byte.
#[derive(Clone, Copy, PartialEq)]
struct View([u8; 1 << 20]);

impl Serialize for View {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // `black_box` hides how much of the view is read, so an optimised
        // build of a dispatcher that serialises a copy keeps that copy.
        serializer.serialize_u8(std::hint::black_box(self).0[0])
    }
}

/// A plain value binds only a type that the page may write, but no test
/// writes a view, because decoding one builds it on the stack.
impl<'de> Deserialize<'de> for View {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(D::Error::custom("the page doesn't write a view"))
    }
}

static REST: View = View([0; 1 << 20]);

/// Runs `step` on a thread named `name` with a stack of 256 KiB, which ends
/// the test binary with that name if it overflows.
fn on_a_small_stack(name: &str, step: impl FnOnce() + Send) {
    on_a_stack(name, 256 << 10, step);
}

/// Runs `step` on a thread named `name` with a stack of `size` bytes, which
/// ends the test binary with that name if it overflows.
fn on_a_stack(name: &str, size: usize, step: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name.into())
            .stack_size(size)
            .spawn_scoped(scope, step)
            .expect("a thread")
            .join()
            .expect(name);
    });
}

/// What the page was sent since the last call.
fn page_got(native: &mut Dispatcher<Vec<String>>) -> Vec<NativeMessage> {
    std::mem::take(native.outbox_mut())
        .iter()
        .map(|text| serde_json::from_str(text).expect("a native message of this protocol"))
        .collect()
}

#[test]
fn a_snapshot_and_a_tick_read_a_live_value_of_a_megabyte_on_a_stack_of_256_kib() {
    let read = || {
        let set = ParamSet::from_decls([]).expect("no declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let view = LiveValue::from_ref(&REST, &set);
        let values = BoundValues::new().live_value("view", &view);
        let mut native = Dispatcher::new(ui, values, Vec::new());
        let ready = json!({ "type": "ready", "protocol": PROTOCOL_VERSION });
        native.receive(&ready.to_string());
        let snapshot = page_got(&mut native);
        assert!(
            matches!(&snapshot[..], [NativeMessage::Snapshot { values, .. }]
                if values[0].key == "view" && values[0].value == json!(0)),
            "{snapshot:?}"
        );
        let mut writer = view.writer();
        writer.write_with(|view| view.0[0] = 7);
        set.tick_live(true);
        native.tick();
        let sent = page_got(&mut native);
        assert!(
            matches!(&sent[..], [NativeMessage::Value { state }]
                if state.key == "view" && state.value == json!(7)),
            "{sent:?}"
        );
        // A write that the page may not make is answered with the value held.
        let write = json!({ "type": "setValue", "key": "view", "value": 1 });
        native.receive(&write.to_string());
        let answered = page_got(&mut native);
        assert!(
            matches!(&answered[..], [NativeMessage::Value { state }] if state.value == json!(7)),
            "{answered:?}"
        );
    };
    on_a_small_stack("a dispatcher of a live value", read);
}

/// Returns a view whose bytes are all `byte` in an `Arc`, made on a thread
/// with room for it, because a view is built on the stack before it moves to
/// the heap.
fn shared(byte: u8) -> Arc<View> {
    std::thread::Builder::new()
        .stack_size(32 << 20)
        .spawn(move || Arc::new(View([byte; 1 << 20])))
        .expect("a thread")
        .join()
        .expect("a view")
}

#[test]
fn a_snapshot_and_a_tick_read_a_plain_value_of_a_megabyte_on_a_stack_of_256_kib() {
    let (rest, written) = (shared(0), shared(7));
    on_a_small_stack("a dispatcher of a plain value", || {
        let set = ParamSet::from_decls([]).expect("no declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let view = Value::from_arc(rest, &set);
        let values = BoundValues::new().value("view", &view);
        let mut native = Dispatcher::new(ui, values, Vec::new());
        let ready = json!({ "type": "ready", "protocol": PROTOCOL_VERSION });
        native.receive(&ready.to_string());
        let snapshot = page_got(&mut native);
        assert!(
            matches!(&snapshot[..], [NativeMessage::Snapshot { values, .. }]
                if values[0].key == "view" && values[0].value == json!(0)),
            "{snapshot:?}"
        );
        view.set_arc(written);
        native.tick();
        let sent = page_got(&mut native);
        assert!(
            matches!(&sent[..], [NativeMessage::Value { state }]
                if state.key == "view" && state.value == json!(7)),
            "{sent:?}"
        );
        native.tick();
        assert!(page_got(&mut native).is_empty(), "nothing changed");
    });
}

/// A panel of 64 KiB, which the page gets as its first byte and can't write.
#[derive(Clone)]
struct Panel([u8; PANEL]);

/// A panel's size.
const PANEL: usize = 64 << 10;

impl Serialize for Panel {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(std::hint::black_box(self).0[0])
    }
}

impl<'de> Deserialize<'de> for Panel {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Self, D::Error> {
        Err(D::Error::custom("the page doesn't write a panel"))
    }
}

/// The stack that a refused write of a panel runs on. It has room for the
/// copies that the decode holds, three in a debug build and one in an
/// optimised one, and for one more, but not for the six and two that the
/// write held when it decoded in its own frame.
const PANEL_STACK: usize = if cfg!(debug_assertions) {
    4 * PANEL
} else {
    2 * PANEL
};

#[test]
fn a_refused_write_of_a_large_plain_value_holds_it_only_while_it_decodes() {
    let rest = Arc::new(Panel([0; PANEL]));
    on_a_stack("a refused write of a panel", PANEL_STACK, || {
        let set = ParamSet::from_decls([]).expect("no declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let panel = Value::from_arc(rest, &set);
        let values = BoundValues::new().value("panel", &panel);
        let mut native = Dispatcher::new(ui, values, Vec::new());
        let ready = json!({ "type": "ready", "protocol": PROTOCOL_VERSION });
        native.receive(&ready.to_string());
        page_got(&mut native);
        let write = json!({ "type": "setValue", "key": "panel", "value": 1 });
        native.receive(&write.to_string());
        let answered = page_got(&mut native);
        assert!(
            matches!(&answered[..], [NativeMessage::Value { state }] if state.value == json!(0)),
            "{answered:?}"
        );
        assert_eq!(native.refusals().mistyped_values, 1);
        assert_eq!(panel.changes(), 0);
    });
}
