//! A load of a project without a large saved value's key shares the value's
//! default, so it puts none of the value on the stack. Only a load with the
//! key decodes the value, which serde builds on the stack. A stack overflow
//! ends the whole process, so this test has a binary of its own.

use std::hint::black_box;

use hapto_host::layout::{AnyLayout, Width};
use hapto_host::{
    AuCodes, Block, Category, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_params::{Declarer, Params, Value};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone)]
struct NoParams;

impl Params for NoParams {
    fn declare(_: &mut Declarer) -> Self {
        NoParams
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Sleep
    }
}

/// A plugin with nothing of its own: only its parts are used.
struct Bare;

impl Plugin for Bare {
    const INFO: PluginInfo = PluginInfo {
        name: "Bare",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.bare",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"bare",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = NoParams;
    type Processor = Silent;

    fn new(_: NoParams, _: Parts) -> Self {
        Bare
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// A table's size, 1 MiB.
const TABLE: usize = 1 << 20;

/// A table that a save holds as its first byte.
#[derive(Clone)]
struct Table([u8; TABLE]);

impl Serialize for Table {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(black_box(self).0[0])
    }
}

/// A load with the table's key builds it from its first byte, on the stack,
/// so no test loads one.
impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        u8::deserialize(deserializer).map(|byte| Table([byte; TABLE]))
    }
}

/// Returns a table that is all `byte`, from a frame of its own.
#[inline(never)]
fn table(byte: u8) -> Table {
    Table([byte; TABLE])
}

/// Makes the saved table in a frame of its own, which ends before the load.
#[inline(never)]
fn saved_table(parts: &mut Parts) -> Value<Table> {
    parts.saved_value("table", table(1)).expect("a free key")
}

/// The stack that the test runs on. Making the saved value takes its default
/// by value, which a debug build holds three times and an optimised one once,
/// so the stack has room for a copy more than that in a debug build and half
/// a copy more in an optimised one. That isn't room for the copies that a
/// load held when it decoded in its own frame, with the key or without it,
/// five in a debug build and two in an optimised one.
const STACK: usize = if cfg!(debug_assertions) {
    4 * TABLE
} else {
    3 * TABLE / 2
};

#[test]
fn a_load_without_a_large_value_s_key_holds_none_of_it_on_the_stack() {
    let steps = || {
        let parts = || Parts::for_plugin::<Bare>().expect("no declarations").1;
        let older = parts().saved().save();
        let mut parts = parts();
        let driver = Driver::of(&parts);
        let table = saved_table(&mut parts);
        let default = table.with(std::ptr::from_ref);
        let changes = table.changes();
        parts.saved().load(&older).expect("a saved block");
        driver.tick();
        assert_eq!(table.changes(), changes + 1, "the load wrote the default");
        assert_eq!(table.with(std::ptr::from_ref), default, "and shared it");
        assert_eq!(table.with(|table| black_box(table).0[TABLE - 1]), 1);
    };
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("a load without a large value's key".into())
            .stack_size(STACK)
            .spawn_scoped(scope, steps)
            .expect("a thread")
            .join()
            .expect("the load");
    });
}
