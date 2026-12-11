//! A plugin's values: what `#[derive(ValueFields)]` writes, the page's
//! bindings that hold their types beside the commands', and the check that
//! an editor binds the struct that `Plugin::VALUES` names.

use hapto_host::__private::BindValue;
use hapto_host::ipc::Channel;
use hapto_host::layout::Stereo;
use hapto_host::{
    AuCodes, Block, Category, Commands, EditorParts, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status, ValueFields, Values, page_bindings,
};
use hapto_params::Value;
use hapto_undo::Bound;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The processor of the tests' plugins, which passes its audio through.
struct Through;

impl Processor for Through {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

/// Writes the items of a test plugin's `impl Plugin` that no test reads: all
/// but its `COMMANDS`, its `VALUES` and its `new`.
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
}

#[test]
fn new_makes_each_value_at_its_default_in_the_set_that_it_is_given() {
    let (_, mut parts) = Parts::for_plugin::<Plain>().expect("declared");
    let values = Defaults::new(parts.set());
    assert_eq!(values.title.get(), "");
    assert_eq!(values.r#type.get(), None);
    assert!(values.set.get().is_empty());
    // A history refuses a value of another set.
    let history = parts.undo(Bound::default());
    assert_eq!(history.enroll(&values.title, "Rename"), Ok(()));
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
