//! The preset tests' synth: three factory presets, a sample and a window
//! size saved in the session, a drive made at run time, MIDI learn, and a
//! schema that renamed `freq` to `cutoff`, with a rig that ticks one
//! instance and keeps its user presets in a folder of the test's own.
#![allow(
    dead_code,
    unused_macros,
    reason = "each test binary uses only some of it"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use hapto_host::layout::StereoOut;
use hapto_host::{
    AuCodes, Block, Category, CurrentPreset, Driver, Parts, Plugin, PluginInfo, Preset,
    PresetLibrary, PresetRef, Presets, ProcessSetup, Processor, Status,
};
use hapto_learn::Config;
use hapto_params::{Bool, BoolDecl, Declarer, Float, FloatDecl, Params, UiParams, Value};
use serde_json::{Map, Value as Json};

/// The test synth's parameters.
#[derive(Clone)]
pub(crate) struct SynthParams {
    pub(crate) cutoff: Float,
    pub(crate) level: Float,
    pub(crate) bypass: Bool,
}

impl Params for SynthParams {
    fn declare(p: &mut Declarer) -> Self {
        SynthParams {
            cutoff: p.add(FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)),
            level: p.add(FloatDecl::new("level", "Level", -60.0..=6.0, 0.0)),
            bypass: p.add(BoolDecl::new("bypass", "Bypass", false).as_bypass()),
        }
    }
}

pub(crate) struct Silent;

impl Processor for Silent {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Sleep
    }
}

/// A preset of the synth's schema 1, whose cutoff is `cutoff` and whose
/// sample is `sample`. Its level, bypass, window, tuning and learn would
/// change the instance's if a preset didn't keep them, and it sets the drive,
/// a parameter made at run time, with no learned mapping.
macro_rules! block {
    ($cutoff:literal, $sample:literal) => {
        concat!(
            r#"{"haptoStateVersion":1,"pluginStateVersion":1,"parameters":{"cutoff":"#,
            $cutoff,
            r#","level":-30.0,"bypass":false},"runTime":{"drive":{"value":0.75}},"#,
            r#""extra":{"sample":""#,
            $sample,
            r#"","window":9,"tuning":{"a4":442},"midiLearn":{"version":1,"mappings":[]}}}"#,
        )
    };
}

pub(crate) const FACTORY: &[Preset] = &[
    Preset::new("Init", block!("1000.0", "")),
    Preset::new("Bright", block!("8000.0", "bright.wav")).with_category("Lead"),
    // Schema 0 named the cutoff `freq`.
    Preset::new(
        "Old",
        r#"{"haptoStateVersion":1,"parameters":{"freq":300.0}}"#,
    ),
];

/// A synth with three factory presets, a sample and a window size saved in
/// the session, a drive made at run time, MIDI learn, and a schema that
/// renamed `freq` to `cutoff`. Its presets keep a tuning section, which
/// nothing registers.
pub(crate) struct Synth {
    pub(crate) params: SynthParams,
    pub(crate) sample: Value<String>,
    pub(crate) window: Value<u32>,
    pub(crate) drive: Float,
    pub(crate) parts: Parts,
}

impl Plugin for Synth {
    const INFO: PluginInfo = PluginInfo {
        name: "Synth",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.preset-test",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"prst",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    const PRESETS: Presets = Presets::new(FACTORY).with_kept(&["level", "window", "tuning"]);
    const SCHEMA_VERSION: u64 = 1;
    type Params = SynthParams;
    type Processor = Silent;

    fn new(params: SynthParams, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        let sample = parts.saved_value("sample", String::new()).expect("free");
        let window = parts.saved_value("window", 1).expect("free");
        let drive = parts.add("", FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.0));
        Synth {
            params,
            sample,
            window,
            drive,
            parts,
        }
    }

    fn migrate(
        from: u64,
        block: &mut Map<String, Json>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if from < 1
            && let Some(Json::Object(parameters)) = block.get_mut("parameters")
            && let Some(freq) = parameters.remove("freq")
        {
            parameters.entry("cutoff").or_insert(freq);
        }
        Ok(())
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// A folder of its own for a test's user presets, removed as it drops.
pub(crate) struct Folder(pub(crate) PathBuf);

impl Folder {
    pub(crate) fn new() -> Folder {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "hapto-presets-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        Folder(std::env::temp_dir().join(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One instance of the synth, ticked as an exporter ticks it, whose user
/// presets are in a folder of the test's own.
pub(crate) struct Rig {
    pub(crate) synth: Synth,
    pub(crate) driver: Driver,
    pub(crate) library: PresetLibrary,
    pub(crate) ui: UiParams,
    pub(crate) folder: Folder,
}

impl Rig {
    pub(crate) fn new() -> Rig {
        let (params, parts) = Parts::for_plugin::<Synth>().expect("declared");
        let driver = Driver::of(&parts);
        let library = parts.presets().clone();
        let ui = parts.ui().clone();
        let folder = Folder::new();
        library.set_folder(folder.0.clone());
        let synth = Synth::new(params, parts);
        driver.tick();
        Rig {
            synth,
            driver,
            library,
            ui,
            folder,
        }
    }

    pub(crate) fn load(&self, preset: PresetRef) {
        self.library.load(&preset).expect("loaded");
        self.driver.tick();
    }

    pub(crate) fn saved(&self) -> Json {
        serde_json::from_slice(&self.synth.parts.saved().save()).expect("JSON")
    }

    pub(crate) fn current(&self) -> Option<CurrentPreset> {
        self.library.current()
    }
}

pub(crate) fn factory(name: &str) -> PresetRef {
    PresetRef::Factory(name.into())
}

pub(crate) fn user(name: &str) -> PresetRef {
    PresetRef::User(name.into())
}
