//! The app writes the page's parameter map from the plugin's own
//! declarations, to the file that its command line names.

use hapto_host::layout::Stereo;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_params::{Declarer, Kind, ParamDecl, Params};

use super::{text, write};

#[derive(Clone)]
struct Table;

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
            ParamDecl::new("mode", "Mode", Kind::Choice(&["Clean", "Warm"]), 0.0),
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

/// A plugin with a parameter of each kind.
struct Tone;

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
    };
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
fn the_map_holds_each_declaration() {
    let map = text::<Tone>().expect("declared");
    for line in [
        "  \"gain\": {",
        "    unit: \"dB\",",
        "    labels: [\"Clean\", \"Warm\"],",
        "    bypass: true,",
    ] {
        assert!(map.contains(line), "{line:?} in {map}");
    }
}

#[test]
fn the_map_is_written_to_the_file_that_the_command_line_names() {
    let dir = std::env::temp_dir()
        .join("hapto-standalone-tests")
        .join(format!("param-map-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("made");
    let file = dir.join("params.ts");
    write::<Tone>(&file).expect("written");
    let written = std::fs::read_to_string(&file).expect("read");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(written, text::<Tone>().expect("declared"));
}
