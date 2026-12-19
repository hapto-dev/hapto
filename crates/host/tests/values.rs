//! A plugin's values: what `#[derive(ValueFields)]` writes, the page's
//! bindings that hold their types beside the commands', and the check that
//! an editor binds the struct that `Plugin::VALUES` names.

use std::sync::Arc;

use hapto_host::__private::BindValue;
use hapto_host::ipc::Channel;
use hapto_host::layout::Stereo;
use hapto_host::{
    AuCodes, Block, Category, Commands, Driver, EditorParts, KeySet, Parts, Plugin, PluginInfo,
    ProcessSetup, Processor, Status, ValueFields, Values, page_bindings,
};
use hapto_learn::Remap;
use hapto_params::{LiveValue, Value};
use hapto_undo::Bound;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};

/// The processor of the tests' plugins, which passes its audio through.
struct Through;

impl Processor for Through {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

/// Writes the items of a test plugin's `impl Plugin` that no test reads: all
/// but its `COMMANDS`, its `VALUES`, its `REMAPS` and its `new`.
macro_rules! rest_of_plugin {
    () => {
        const INFO: PluginInfo = PluginInfo {
            name: "Sampler",
            vendor: "Hapto",
            url: "",
            email: "",
            description: "",
            version: "1.0.0",
            id: "dev.hapto.tests.sampler",
            vst3_class_id: [7; 16],
            au_codes: AuCodes {
                subtype: *b"smpl",
                manufacturer: *b"Hapt",
            },
            category: Category::Effect,
            features: &[],
            layouts: &[],
            midi_input: false,
            midi_output: false,
            midi_groups: 1,
            note_controllers: &[],
            registered_controllers: &[],
        };
        type Params = ();
        type Processor = Through;

        fn activate(&mut self, _setup: &ProcessSetup) -> Through {
            Through
        }
    };
}

/// A sample's place in a list, which a command and a value both name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ts_rs::TS)]
struct Slot {
    /// Its index in the list.
    index: u32,
}

/// How a sample plays, which only a value names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ts_rs::TS)]
enum Mode {
    Once,
    Loop,
}

/// The sampler's values.
#[derive(ValueFields)]
struct SamplerValues {
    /// The sample that plays.
    playing: Value<Slot>,
    r#type: Value<Mode>,
}

impl SamplerValues {
    /// Returns the values of the plugin whose parts are `parts`.
    fn new(parts: &Parts) -> Self {
        SamplerValues {
            playing: Value::new(Slot { index: 0 }, parts.set()),
            r#type: Value::new(Mode::Loop, parts.set()),
        }
    }
}

/// A plugin with a command and a value that name one type, and a command
/// that takes a channel.
struct Sampler {
    values: SamplerValues,
}

#[hapto_host::commands]
impl Sampler {
    /// Returns the slot that plays.
    fn slot(&self) -> Slot {
        self.values.playing.get()
    }

    /// Sends each slot to `slots`.
    fn list(&mut self, slots: Channel<Slot>) -> Result<(), String> {
        slots.send(self.values.playing.get())?;
        Ok(())
    }
}

impl Plugin for Sampler {
    const COMMANDS: Commands<Self> = Commands::methods();
    const VALUES: Values = Values::fields::<SamplerValues>();
    rest_of_plugin!();

    fn new(_params: (), parts: Parts) -> Self {
        Sampler {
            values: SamplerValues::new(&parts),
        }
    }
}

/// A plugin with a command that takes no channel, and no values.
struct Plain;

#[hapto_host::commands]
impl Plain {
    /// Returns nothing.
    fn ping(&self) {}
}

impl Plugin for Plain {
    const COMMANDS: Commands<Self> = Commands::methods();
    rest_of_plugin!();

    fn new(_params: (), _parts: Parts) -> Self {
        Plain
    }
}

/// The keys that an editor's binding was handed, in order.
#[derive(Default)]
struct Keys(Vec<&'static str>);

impl BindValue for Keys {
    fn value<T>(&mut self, key: &'static str, _value: &Value<T>)
    where
        T: Clone + Serialize + DeserializeOwned + 'static,
    {
        self.0.push(key);
    }

    fn live_value<T>(&mut self, key: &'static str, _value: &LiveValue<T>)
    where
        T: Copy + PartialEq + Send + Serialize + 'static,
    {
        self.0.push(key);
    }
}

#[test]
fn the_values_are_keyed_by_their_fields_names_in_order() {
    assert_eq!(
        Sampler::VALUES.keys().collect::<Vec<_>>(),
        ["playing", "type"]
    );
    assert_eq!(format!("{:?}", Sampler::VALUES), r#"["playing", "type"]"#);
    assert_eq!(Plain::VALUES.keys().count(), 0);
}

#[test]
fn the_bindings_type_the_values_beside_the_commands_and_bind_the_hooks() {
    let bindings = page_bindings::<Sampler>("export const PARAMS = {} as const;\n");
    let imports = "import { webviewHooks, type Channel as HAPTO_CHANNEL, \
                   type Empty as HAPTO_EMPTY } from \"@hapto/page\";\n\n";
    assert!(bindings.starts_with(imports), "{bindings}");
    for part in [
        "export const PARAMS = {} as const;\n",
        "  slot: { args: void; returns: Slot };",
        "  list: { args: { slots: HAPTO_CHANNEL<Slot> }; returns: null };",
        "export interface Values {\n  /** The sample that plays. */\n  playing: Slot;\n  type: Mode;\n}",
        "export const { useParam, useValue, useCommand } = \
         webviewHooks<Params, HAPTO_EMPTY, Commands, Values>(PARAMS);\n",
    ] {
        assert!(bindings.contains(part), "{part:?} in {bindings}");
    }
    assert_eq!(
        bindings.matches("export type Slot").count(),
        1,
        "a type that a command and a value name is declared once: {bindings}"
    );
    assert_eq!(
        bindings
            .matches("export type Mode = \"Once\" | \"Loop\";")
            .count(),
        1,
        "a type that only a value names is declared: {bindings}"
    );
}

#[test]
fn bindings_whose_commands_take_no_channel_import_none() {
    let bindings = page_bindings::<Plain>("");
    let imports = "import { webviewHooks, type Empty as HAPTO_EMPTY } from \"@hapto/page\";";
    assert!(bindings.starts_with(imports), "{bindings}");
    assert!(
        bindings.contains("  ping: { args: void; returns: null };"),
        "{bindings}"
    );
    assert!(
        bindings.contains("export interface Values {\n}"),
        "{bindings}"
    );
}

/// A plugin with remaps.
struct Pedals;

impl Plugin for Pedals {
    const REMAPS: &'static [Remap] = &[Remap::new("sustain", 64), Remap::new("una \"corda\"", 67)];
    rest_of_plugin!();

    fn new(_params: (), _parts: Parts) -> Self {
        Pedals
    }
}

#[test]
fn the_bindings_of_a_plugin_with_remaps_name_them_and_bind_their_hook() {
    let bindings = page_bindings::<Pedals>("");
    for part in [
        "export type Remaps = \"sustain\" | \"una \\\"corda\\\"\";\n",
        "export const { useParam, useRemap, useValue, useCommand } = \
         webviewHooks<Params, HAPTO_EMPTY, Commands, Values, Remaps>(PARAMS);\n",
    ] {
        assert!(bindings.contains(part), "{part:?} in {bindings}");
    }
    let without = page_bindings::<Plain>("");
    assert!(!without.contains("Remap"), "{without}");
}

#[test]
fn an_editor_binds_each_field_of_the_struct_that_the_plugin_names() {
    let (_, parts) = Parts::for_plugin::<Sampler>().expect("declared");
    let values = SamplerValues::new(&parts);
    let mut keys = Keys::default();
    EditorParts::of(&parts).bind_values(&values, &mut keys);
    assert_eq!(keys.0, ["playing", "type"]);
}

/// Another struct of values, which no plugin names.
#[derive(ValueFields)]
struct Other {
    name: Value<String>,
}

#[test]
#[should_panic(expected = "binds the values of `values::Other`, but the plugin's \
                           `Plugin::VALUES` names those of `values::SamplerValues`")]
fn an_editor_that_binds_another_struct_panics() {
    let (_, parts) = Parts::for_plugin::<Sampler>().expect("declared");
    let other = Other {
        name: Value::new(String::new(), parts.set()),
    };
    EditorParts::of(&parts).bind_values(&other, &mut Keys::default());
}

#[test]
#[should_panic(
    expected = "the plugin names no values, so name them in its `impl Plugin` with \
                           `const VALUES: Values = Values::fields::<Other>();`"
)]
fn an_editor_that_binds_values_that_the_plugin_doesnt_name_panics() {
    let (_, parts) = Parts::for_plugin::<Plain>().expect("declared");
    let other = Other {
        name: Value::new(String::new(), parts.set()),
    };
    EditorParts::of(&parts).bind_values(&other, &mut Keys::default());
}

/// Derives `ValueFields` for the struct that it is given, as a macro of a
/// plugin's own may.
macro_rules! values_of {
    ($item:item) => {
        #[derive(ValueFields)]
        $item
    };
}

values_of! {
    /// A struct of values that another macro derives for.
    struct Passed {
        level: Value<f32>,
    }
}

#[test]
fn a_struct_that_a_macro_derives_for_binds_its_fields() {
    let (_, parts) = Parts::for_plugin::<Plain>().expect("declared");
    let passed = Passed {
        level: Value::new(0.5, parts.set()),
    };
    let mut keys = Keys::default();
    ValueFields::bind(&passed, &mut keys);
    assert_eq!(keys.0, ["level"]);
}

/// Values whose types all have defaults.
#[derive(ValueFields)]
struct Defaults {
    title: Value<String>,
    r#type: Value<Option<u32>>,
    /// Named as `new`'s own argument is.
    set: Value<Vec<f32>>,
    level: LiveValue<[f32; 2]>,
}

#[test]
fn new_makes_each_value_at_its_default_in_the_set_that_it_is_given() {
    let (_, mut parts) = Parts::for_plugin::<Plain>().expect("declared");
    let values = Defaults::new(parts.set());
    assert_eq!(values.title.get(), "");
    assert_eq!(values.r#type.get(), None);
    assert!(values.set.get().is_empty());
    assert_eq!(values.level.get(), [0.0, 0.0]);
    // A history refuses a value of another set.
    let history = parts.undo(Bound::default());
    assert_eq!(history.enroll(&values.title, "Rename"), Ok(()));
    // And the set's tick takes what its live values' writers wrote.
    let mut writer = values.level.writer();
    writer.write([0.5, 0.25]);
    Driver::of(&parts).tick();
    assert_eq!(values.level.get(), [0.5, 0.25]);
}

/// The keys held down, a bit each, which the page reads as their numbers.
#[derive(Clone, Copy, Default, PartialEq, ts_rs::TS)]
#[ts(as = "Vec<u8>")]
struct KeysDown(u128);

impl Serialize for KeysDown {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq((0..128_u8).filter(|key| self.0 >> key & 1 == 1))
    }
}

/// A spectrum's bins, more than serde writes as an array.
#[derive(Clone, Copy, PartialEq, ts_rs::TS)]
#[ts(as = "Vec<f32>")]
struct Spectrum([f32; 256]);

impl Default for Spectrum {
    fn default() -> Self {
        Spectrum([0.0; 256])
    }
}

impl Serialize for Spectrum {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

/// What an instrument's processor shows its page, beside a value that the
/// page writes.
#[derive(ValueFields)]
struct Playing {
    name: Value<String>,
    /// The keys held down.
    keys: LiveValue<KeysDown>,
    spectrum: LiveValue<Spectrum>,
    level: LiveValue<[f32; 2]>,
}

/// A plugin whose values its processor writes.
struct Player;

impl Plugin for Player {
    const VALUES: Values = Values::fields::<Playing>();
    rest_of_plugin!();

    fn new(_params: (), _parts: Parts) -> Self {
        Player
    }
}

#[test]
fn the_bindings_make_each_value_that_the_processor_writes_readonly() {
    let bindings = page_bindings::<Player>("");
    let values = "export interface Values {\n  name: string;\n  /** The keys held down. */\n  \
                  readonly keys: KeysDown;\n  readonly spectrum: Spectrum;\n  \
                  readonly level: [number, number];\n}";
    for part in [
        values,
        "export type KeysDown = Array<number>;",
        "export type Spectrum = Array<number>;",
    ] {
        assert!(bindings.contains(part), "{part:?} in {bindings}");
    }
}

#[test]
fn an_editor_binds_the_values_that_the_processor_writes_with_the_others() {
    let (_, parts) = Parts::for_plugin::<Player>().expect("declared");
    let values = Playing::new(parts.set());
    let mut keys = Keys::default();
    EditorParts::of(&parts).bind_values(&values, &mut keys);
    assert_eq!(keys.0, ["name", "keys", "spectrum", "level"]);
}

#[test]
fn a_type_that_is_copy_reaches_the_page_as_a_list() {
    let (_, parts) = Parts::for_plugin::<Player>().expect("declared");
    let values = Playing::new(parts.set());
    let mut writer = values.keys.writer();
    writer.write(KeysDown(1 << 3 | 1 << 64 | 1 << 127));
    Driver::of(&parts).tick();
    let keys = serde_json::to_value(values.keys.get()).expect("JSON");
    assert_eq!(keys, serde_json::json!([3, 64, 127]));
}

/// A view of every key, 32 KiB, which is more than a live value's `new` and
/// `get` compile for. The page gets how many keys sound.
#[derive(Clone, Copy, PartialEq, ts_rs::TS)]
#[ts(as = "u32")]
struct KeyView([[f32; 64]; 128]);

impl Default for KeyView {
    fn default() -> Self {
        KeyView([[0.0; 64]; 128])
    }
}

impl Serialize for KeyView {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let sounding = self.0.iter().filter(|key| key[0] > 0.0).count();
        serializer.serialize_u32(sounding as u32)
    }
}

/// What an instrument's processor shows its page of every key.
#[derive(ValueFields)]
struct Viewing {
    view: LiveValue<KeyView>,
}

#[test]
fn the_derive_makes_a_live_value_that_is_too_large_to_pass_by_value() {
    let (_, parts) = Parts::for_plugin::<Player>().expect("declared");
    let values = Viewing::new(parts.set());
    let mut writer = values.view.writer();
    writer.write_with(|view| {
        assert!(*view == KeyView::default(), "it rests at its default");
        view.0[60][0] = 0.5;
    });
    Driver::of(&parts).tick();
    let sounding = values.view.with(|view| serde_json::to_value(view));
    assert_eq!(sounding.expect("JSON"), serde_json::json!(1));
}

/// A table of 32 KiB, which is more than a plain value's `new` and `get`
/// compile for. The page gets its first entry.
#[derive(Clone, PartialEq, ts_rs::TS)]
#[ts(as = "u32")]
struct Table([u32; 8192]);

impl Default for Table {
    fn default() -> Self {
        Table([1; 8192])
    }
}

impl Serialize for Table {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.0[0])
    }
}

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        u32::deserialize(deserializer).map(|entry| Table([entry; 8192]))
    }
}

/// A plugin's table, which its page shows.
#[derive(ValueFields)]
struct Tabled {
    table: Value<Table>,
}

#[test]
fn the_derive_makes_a_plain_value_that_is_too_large_to_pass_by_value() {
    let (_, parts) = Parts::for_plugin::<Player>().expect("declared");
    let values = Tabled::new(parts.set());
    assert!(
        values.table.with(|table| *table == Table::default()),
        "it holds its default"
    );
    values.table.set_arc(Arc::new(Table([2; 8192])));
    let first = values.table.with(|table| serde_json::to_value(table));
    assert_eq!(first.expect("JSON"), serde_json::json!(2));
}

/// What a synth's processor shows its page with Hapto's own key set.
#[derive(ValueFields)]
struct Keyboard {
    /// The keys held down.
    keys: LiveValue<KeySet>,
}

/// A plugin whose page shows a keyboard.
struct Synth;

impl Plugin for Synth {
    const VALUES: Values = Values::fields::<Keyboard>();
    rest_of_plugin!();

    fn new(_params: (), _parts: Parts) -> Self {
        Synth
    }
}

#[test]
fn the_bindings_type_a_key_set_as_a_list_of_numbers() {
    let bindings = page_bindings::<Synth>("");
    for part in [
        "/** The keys held down. */\n  readonly keys: KeySet;",
        "export type KeySet = Array<number>;",
    ] {
        assert!(bindings.contains(part), "{part:?} in {bindings}");
    }
}

#[test]
fn a_driver_takes_the_live_values_of_a_plugin_that_dropped_its_parts() {
    let (_, parts) = Parts::for_plugin::<Player>().expect("declared");
    let driver = Driver::of(&parts);
    let values = Playing::new(parts.set());
    let mut writer = values.level.writer();
    let _player = Player::new((), parts);
    writer.write([0.5, 0.25]);
    driver.tick();
    assert_eq!(values.level.get(), [0.5, 0.25]);
}

/// Types of a plugin's own with the names that a type parameter often has.
/// What the derive writes must not hide them.
mod short_names {
    use super::*;

    #[derive(Clone, Default, Serialize, Deserialize, ts_rs::TS)]
    struct Set(u32);

    #[derive(Clone, Default, Serialize, Deserialize, ts_rs::TS)]
    struct B(u32);

    #[derive(ValueFields)]
    struct T {
        set: Value<Set>,
        b: Value<B>,
    }

    /// Structs of values with the names.
    mod of_values {
        use super::*;

        #[derive(ValueFields)]
        pub(super) struct Set {
            first: Value<u32>,
        }

        #[derive(ValueFields)]
        pub(super) struct B {
            second: Value<u32>,
        }
    }

    /// The keys that an editor binds `values` under.
    fn keys(values: &impl ValueFields) -> Vec<&'static str> {
        let mut keys = Keys::default();
        values.bind(&mut keys);
        keys.0
    }

    #[test]
    fn a_type_of_the_plugin_s_may_have_any_short_name() {
        let (_, parts) = Parts::for_plugin::<Plain>().expect("declared");
        let set = parts.set();
        assert_eq!(keys(&T::new(set)), ["set", "b"]);
        assert_eq!(keys(&of_values::Set::new(set)), ["first"]);
        assert_eq!(keys(&of_values::B::new(set)), ["second"]);
    }
}
