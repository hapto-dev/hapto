//! The app writes the page's bindings from the plugin's own code, its
//! parameter map and the types of its commands and values, into the folder
//! that its command line names.

use hapto_host::layout::Stereo;
use hapto_host::{
    AuCodes, Block, Category, Commands, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    ValueFields, Values,
};
use hapto_params::{Declarer, Kind, Labels, ParamDecl, Params, Value};

use super::{FILE, bindings, write};

#[derive(Clone)]
struct Table;

/// Labels from a function, which the page gets written out as a list's are.
const MODES: Labels = Labels::from_fn(2, |index| {
    let mode = if index == 0 { "Clean" } else { "Warm" };
    mode.to_owned()
});

impl Params for Table {
    fn declare(p: &mut Declarer) -> Self {
        p.extend([
            ParamDecl::new(
                "gain",
                "Gain",
                Kind::continuous(-60.0, 0.0, 0.1, None),
                -12.0,
            )
            .with_unit("dB"),
            ParamDecl::new("mode", "Mode", Kind::Choice(MODES), 0.0),
            ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0).as_bypass(),
        ]);
        Table
    }
}

struct Pass;

impl Processor for Pass {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

/// The tone's one value.
#[derive(ValueFields)]
struct ToneValues {
    /// What the page calls the tone.
    label: Value<String>,
}

/// A plugin with a parameter of each kind, a command and a value.
struct Tone;

#[hapto_host::commands]
impl Tone {
    /// The plugin's version.
    fn version(&self) -> &'static str {
        Self::INFO.version
    }
}

impl Plugin for Tone {
    const INFO: PluginInfo = PluginInfo {
        name: "Tone",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.tests.tone",
        vst3_class_id: [9; 16],
        au_codes: AuCodes {
            subtype: *b"tone",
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
    const COMMANDS: Commands<Self> = Commands::methods();
    const VALUES: Values = Values::fields::<ToneValues>();
    type Params = Table;
    type Processor = Pass;

    fn new(_params: Table, _parts: Parts) -> Self {
        Tone
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Pass {
        Pass
    }
}

#[test]
fn the_bindings_hold_each_declaration_and_value() {
    let bindings = bindings::<Tone>().expect("declared");
    for line in [
        "  \"gain\": {",
        "    unit: \"dB\",",
        "    labels: [\"Clean\", \"Warm\"],",
        "    bypass: true,",
        "  /** What the page calls the tone. */\n  label: string;",
    ] {
        assert!(bindings.contains(line), "{line:?} in {bindings}");
    }
}

#[test]
fn the_bindings_are_written_into_the_folder_that_the_command_line_names() {
    let dir = std::env::temp_dir()
        .join("hapto-standalone-tests")
        .join(format!("page-bindings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let folder = dir.join("generated");
    write::<Tone>(&folder).expect("written, with the folder made");
    let written = std::fs::read_to_string(folder.join(FILE));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        written.expect("read"),
        bindings::<Tone>().expect("declared")
    );
}
