//! The native side's tick allocates nothing while nothing moved: it runs on
//! every main-thread tick of a plugin with an editor open, however many
//! parameters and values the page shows.

hapto_testkit::install_alloc_gate!();

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use hapto_bridge::{
    BoundValues, Dispatcher, LearnReading, LearnState, Learning, PROTOCOL_VERSION, RemapState,
};
use hapto_params::{Kind, LiveValue, ParamDecl, ParamId, ParamSet, ParamSetBuilder, Value};
use hapto_testkit::alloc::assert_no_allocations;

const KEYS: [&str; 16] = [
    "p00", "p01", "p02", "p03", "p04", "p05", "p06", "p07", "p08", "p09", "p10", "p11", "p12",
    "p13", "p14", "p15",
];

/// A set with a parameter for each of the keys.
fn parameters() -> Arc<ParamSet> {
    let mut builder = ParamSetBuilder::new();
    for key in KEYS {
        builder
            .add(ParamDecl::new(
                key,
                key,
                Kind::continuous(0.0, 1.0, 0.0, None),
                0.5,
            ))
            .expect("valid");
    }
    builder.build()
}

/// Starts `native`'s page session, without which a tick does nothing.
fn start(native: &mut Dispatcher<Vec<String>>) {
    let ready = format!(r#"{{"type":"ready","protocol":{PROTOCOL_VERSION}}}"#);
    native.receive(&ready);
}

/// A learn in which a controller drives each parameter, and plays a remap,
/// so each read allocates the controller's name. It holds its count of
/// changes.
#[derive(Clone, Default)]
struct Learned(Rc<Cell<u64>>);

impl Learning for Learned {
    fn changes(&mut self) -> u64 {
        self.0.get()
    }

    fn read(&self, _param: ParamId) -> Option<LearnReading> {
        Some(LearnReading {
            state: LearnState::Learned,
            controller: Some("CC 20 on channel 2".to_owned()),
        })
    }

    fn learn(&mut self, _param: ParamId) {}

    fn forget(&mut self, _param: ParamId) {}

    fn cancel(&mut self, _param: ParamId) {}

    fn remaps(&self) -> Option<Vec<RemapState>> {
        Some(vec![RemapState {
            remap: "sustain".to_owned(),
            learn: LearnState::Learned,
            controller: Some("CC 4 on channel 2".to_owned()),
            reversed: false,
        }])
    }
}

#[test]
fn a_tick_with_nothing_moved_does_not_allocate() {
    let set = parameters();
    let ui = set.take_ui().expect("the first UI handle");
    let label = Value::new(String::from("Untitled"), &set);
    let path = Value::new(vec![String::from("kick.wav")], &set);
    let level = LiveValue::new([0.0_f32; 2], &set);
    let mut writer = level.writer();
    let values = BoundValues::new()
        .value("label", &label)
        .value("path", &path)
        .live_value("level", &level);
    let mut native = Dispatcher::new(ui, values, Vec::<String>::new());
    start(&mut native);
    // A drag the page holds open on one of them changes nothing here, and
    // nor does a value the page wrote and was answered.
    native.receive(r#"{"type":"gestureBegin","param":"p07"}"#);
    native.receive(r#"{"type":"setValue","key":"label","value":"Lead"}"#);
    native.outbox_mut().clear();
    // A processor that plays silence, whose level is the one held.
    writer.write_max([0.0, 0.0]);
    assert_no_allocations("a tick with nothing moved", || {
        set.tick_live(true);
        native.tick();
    });
    assert!(native.outbox_mut().is_empty());
}

#[test]
fn a_tick_reads_learn_once_for_each_change_to_it_and_otherwise_does_not_allocate() {
    let set = parameters();
    let ui = set.take_ui().expect("the first UI handle");
    let learned = Learned::default();
    let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
        .with_learning(learned.clone());
    start(&mut native);
    native.outbox_mut().clear();
    assert_no_allocations("the tick after the snapshot", || native.tick());
    learned.0.set(1);
    // This tick reads each name again.
    native.tick();
    assert_no_allocations("the tick after that", || native.tick());
    assert!(native.outbox_mut().is_empty(), "every name is the same");
}
