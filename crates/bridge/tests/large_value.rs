//! A dispatcher reads a bound live value where it is kept, so its snapshot
//! and its tick put none of the value on the stack. A stack overflow ends the
//! whole process, so this test has a binary of its own.

use hapto_bridge::{BoundValues, Dispatcher, NativeMessage, PROTOCOL_VERSION};
use hapto_params::{LiveValue, ParamSet};
use serde::{Serialize, Serializer};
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

static REST: View = View([0; 1 << 20]);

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
                if values[0].key == "view" && values[0].value.get() == "0"),
            "{snapshot:?}"
        );
        let mut writer = view.writer();
        writer.write_with(|view| view.0[0] = 7);
        set.tick_live(true);
        native.tick();
        let sent = page_got(&mut native);
        assert!(
            matches!(&sent[..], [NativeMessage::Value { state }]
                if state.key == "view" && state.value.get() == "7"),
            "{sent:?}"
        );
        // A write that the page may not make is answered with the value held.
        let write = json!({ "type": "setValue", "key": "view", "value": 1 });
        native.receive(&write.to_string());
        let answered = page_got(&mut native);
        assert!(
            matches!(&answered[..], [NativeMessage::Value { state }] if state.value.get() == "7"),
            "{answered:?}"
        );
    };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("a dispatcher on a stack of 256 KiB".into())
            .stack_size(256 << 10)
            .spawn_scoped(scope, read)
            .expect("a thread")
            .join()
            .expect("the reads");
    });
}
