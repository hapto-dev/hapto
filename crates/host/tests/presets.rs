//! A plugin's presets through `PresetLibrary`, with no host: a factory preset
//! loads its parameters and sections and becomes current, an older preset
//! loads through the plugin's migration, a preset keeps the bypass, MIDI
//! learn and the keys the plugin names, a change marks the current preset
//! modified, the current preset saves with the block and comes back with a
//! host's load, a save right after a load stays current, and the user's
//! presets save, list, load, rename and delete in
//! a folder of their own. `check_presets` passes good presets and names a bad
//! one, and a plugin without presets refuses every request.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use hapto_host::layout::StereoOut;
use hapto_host::midi::Program;
use hapto_host::{
    AuCodes, Block, Category, CurrentPreset, Driver, LoadError, MidiProgram, Parts, Plugin,
    PluginInfo, Preset, PresetError, PresetLibrary, PresetRef, Presets, ProcessSetup, Processor,
    Status, check_presets,
};
use hapto_learn::{Config, Control, Mapping, SESSION_KEY, Source};
use hapto_params::{Bool, BoolDecl, Declarer, Float, FloatDecl, Params, UiParams, Value};
use serde_json::{Map, Value as Json, json};

/// The test synth's parameters.
#[derive(Clone)]
struct SynthParams {
    cutoff: Float,
    level: Float,
    bypass: Bool,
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

struct Silent;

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

const FACTORY: &[Preset] = &[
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
struct Synth {
    params: SynthParams,
    sample: Value<String>,
    window: Value<u32>,
    drive: Float,
    parts: Parts,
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
    };
    const PRESETS: Presets = Presets::new(FACTORY).keeping(&["level", "window", "tuning"]);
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
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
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
struct Rig {
    synth: Synth,
    driver: Driver,
    library: PresetLibrary,
    ui: UiParams,
    folder: Folder,
}

impl Rig {
    fn new() -> Rig {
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

    fn load(&self, preset: PresetRef) {
        self.library.load(&preset).expect("loaded");
        self.driver.tick();
    }

    fn saved(&self) -> Json {
        serde_json::from_slice(&self.synth.parts.saved().save()).expect("JSON")
    }

    fn current(&self) -> Option<CurrentPreset> {
        self.library.current()
    }
}

fn factory(name: &str) -> PresetRef {
    PresetRef::Factory(name.into())
}

fn user(name: &str) -> PresetRef {
    PresetRef::User(name.into())
}

#[test]
fn a_factory_preset_loads_its_parameters_and_sections_and_becomes_current() {
    let rig = Rig::new();
    assert_eq!(rig.current(), None, "none before the first load");
    rig.library.load(&factory("Bright")).expect("loaded");
    assert_eq!(rig.synth.params.cutoff.get(), 8_000.0, "parameters at once");
    assert_eq!(
        rig.saved()["extra"]["haptoPreset"]["preset"],
        json!({"factory": "Bright"}),
        "a save before the tick names it"
    );
    assert_eq!(rig.synth.sample.get(), "", "sections at the next tick");
    rig.driver.tick();
    assert_eq!(rig.synth.sample.get(), "bright.wav");
    let current = rig.current().expect("current");
    assert_eq!(
        (current.preset, current.modified),
        (factory("Bright"), false)
    );
    assert_eq!(
        rig.saved()["extra"]["haptoPreset"],
        json!({"preset": {"factory": "Bright"}, "modified": false, "program": 1})
    );
}

#[test]
fn a_preset_from_an_older_schema_loads_through_the_migration() {
    let rig = Rig::new();
    rig.load(factory("Old"));
    assert_eq!(rig.synth.params.cutoff.get(), 300.0, "freq became cutoff");
    assert_eq!(rig.saved()["pluginStateVersion"], 1);
}

#[test]
fn a_preset_keeps_the_bypass_learn_and_the_keys_the_plugin_names() {
    let rig = Rig::new();
    let params = &rig.synth.params;
    rig.ui.write(&params.level, -6.0);
    rig.ui.write(&params.bypass, true);
    rig.synth.window.set(4);
    let pedal = Mapping::new(Source::any(Control::Cc(74)));
    rig.synth
        .parts
        .learn()
        .map(&params.cutoff, pedal)
        .expect("mapped");
    let wheel = Mapping::new(Source::any(Control::Cc(1)));
    rig.synth
        .parts
        .learn()
        .map(&rig.synth.drive, wheel)
        .expect("mapped");
    rig.driver.tick();

    // The preset's level, bypass, window, tuning and learn would all change
    // them.
    rig.load(factory("Bright"));
    rig.driver.tick();
    assert_eq!(
        params.cutoff.get(),
        8_000.0,
        "what a preset carries changed"
    );
    assert_eq!(rig.synth.sample.get(), "bright.wav");
    assert_eq!(params.level.get(), -6.0, "named by the plugin");
    assert!(params.bypass.get(), "the bypass");
    assert_eq!(rig.synth.window.get(), 4, "a section named by the plugin");
    let learned = rig.synth.parts.learn().mapping(params.cutoff.id()).copied();
    assert_eq!(learned, Some(pedal), "learn");
    assert!(rig.saved()["extra"][SESSION_KEY]["mappings"][0].is_object());
    assert_eq!(rig.synth.drive.get(), 0.75, "a parameter made at run time");
    let learned = rig.synth.parts.learn().mapping(&rig.synth.drive).copied();
    assert_eq!(learned, Some(wheel), "its learned mapping");
    assert!(
        rig.saved()["extra"].get("tuning").is_none(),
        "a kept section that the instance doesn't hold stays out"
    );
}

#[test]
fn a_change_after_the_load_marks_the_preset_modified_and_a_kept_one_does_not() {
    let rig = Rig::new();
    rig.load(factory("Bright"));
    rig.ui.write(&rig.synth.params.level, -12.0);
    rig.synth.window.set(2);
    let wheel = Mapping::new(Source::any(Control::Cc(1)));
    rig.synth
        .parts
        .learn()
        .map(&rig.synth.params.cutoff, wheel)
        .expect("mapped");
    rig.driver.tick();
    rig.driver.tick();
    assert!(
        !rig.current().expect("current").modified,
        "kept state, learn included"
    );

    rig.ui.write(&rig.synth.params.cutoff, 500.0);
    rig.driver.tick();
    assert!(rig.current().expect("current").modified, "a parameter");
    assert_eq!(rig.saved()["extra"]["haptoPreset"]["modified"], true);
    rig.ui.write(&rig.synth.params.cutoff, 8_000.0);
    rig.driver.tick();
    assert!(
        rig.current().expect("current").modified,
        "until the next load"
    );

    rig.load(factory("Bright"));
    assert!(!rig.current().expect("current").modified);
    rig.synth.sample.set("other.wav".into());
    rig.driver.tick();
    rig.driver.tick();
    assert!(rig.current().expect("current").modified, "a section");
}

#[test]
fn the_current_preset_comes_back_with_a_hosts_load_of_the_saved_block() {
    let rig = Rig::new();
    rig.load(factory("Bright"));
    rig.ui.write(&rig.synth.params.cutoff, 500.0);
    rig.driver.tick();
    let saved = rig.synth.parts.saved().save();

    let other = Rig::new();
    other.synth.parts.saved().load(&saved).expect("loaded");
    let expected = CurrentPreset {
        preset: factory("Bright"),
        modified: true,
    };
    assert_eq!(other.current(), Some(expected.clone()), "at once");
    other.driver.tick();
    other.driver.tick();
    assert_eq!(other.current(), Some(expected), "after the apply");

    // A block from before presets names none.
    other
        .synth
        .parts
        .saved()
        .load(br#"{"haptoStateVersion":1,"parameters":{}}"#)
        .expect("loaded");
    other.driver.tick();
    assert_eq!(other.current(), None);
}

#[test]
fn a_preset_that_does_not_load_changes_nothing() {
    let rig = Rig::new();
    rig.load(factory("Bright"));
    let missing = rig.library.load(&factory("Nothing"));
    assert!(
        matches!(missing, Err(PresetError::NotFound(_))),
        "{missing:?}"
    );
    std::fs::create_dir_all(&rig.folder.0).expect("made");
    std::fs::write(rig.folder.0.join("Broken.json"), "not JSON").expect("written");
    let broken = rig.library.load(&user("Broken"));
    assert!(
        matches!(
            broken,
            Err(PresetError::Load {
                error: LoadError::NotJson,
                ..
            })
        ),
        "{broken:?}"
    );
    assert_eq!(
        rig.current().map(|current| current.preset),
        Some(factory("Bright"))
    );
    assert_eq!(rig.synth.params.cutoff.get(), 8_000.0);
}

#[test]
fn a_user_preset_saves_lists_loads_renames_and_deletes() {
    let rig = Rig::new();
    // Current, so the block holds Hapto's own section, which the file leaves
    // out.
    rig.load(factory("Init"));
    rig.ui.write(&rig.synth.params.cutoff, 250.0);
    rig.synth.sample.set("mine.wav".into());
    rig.driver.tick();
    rig.library.save("My lead").expect("saved");
    rig.library.save("another").expect("saved");
    assert_eq!(
        rig.library.user(),
        ["another", "My lead"],
        "sorted without case"
    );
    assert_eq!(
        rig.current().map(|current| current.preset),
        Some(user("another"))
    );

    // The file holds the block, without Hapto's own section.
    let file = std::fs::read(rig.folder.0.join("My lead.json")).expect("written");
    let file: Json = serde_json::from_slice(&file).expect("JSON");
    assert_eq!(file["parameters"]["cutoff"], 250.0);
    assert_eq!(file["extra"]["sample"], "mine.wav");
    assert!(file["extra"].get("haptoPreset").is_none());

    rig.load(factory("Init"));
    assert_eq!(rig.synth.params.cutoff.get(), 1_000.0);
    rig.load(user("my LEAD"));
    assert_eq!(
        rig.synth.params.cutoff.get(),
        250.0,
        "found whatever its case"
    );
    assert_eq!(rig.synth.sample.get(), "mine.wav");
    assert_eq!(
        rig.current().map(|current| current.preset),
        Some(user("My lead"))
    );

    rig.library.rename("My lead", "Lead").expect("renamed");
    assert_eq!(rig.library.user(), ["another", "Lead"]);
    assert_eq!(
        rig.current().map(|current| current.preset),
        Some(user("Lead")),
        "followed"
    );
    let taken = rig.library.rename("Lead", "ANOTHER");
    assert!(matches!(taken, Err(PresetError::Taken(_))), "{taken:?}");
    rig.library.rename("Lead", "LEAD").expect("only its case");
    assert_eq!(rig.library.user(), ["another", "LEAD"]);

    rig.library.delete("another").expect("deleted");
    assert_eq!(rig.library.user(), ["LEAD"]);
    let gone = rig.library.load(&user("another"));
    assert!(matches!(gone, Err(PresetError::NotFound(_))), "{gone:?}");
}

#[test]
fn a_save_right_after_a_load_stays_current_once_the_load_applies() {
    let rig = Rig::new();
    rig.library.load(&factory("Bright")).expect("loaded");
    rig.library.save("Mine").expect("saved");
    rig.driver.tick();
    rig.driver.tick();
    let current = rig.current().expect("current");
    assert_eq!((current.preset, current.modified), (user("Mine"), false));
    assert_eq!(
        rig.saved()["extra"]["haptoPreset"]["preset"],
        json!({"user": "Mine"})
    );
}

#[test]
fn a_save_over_a_name_in_another_case_replaces_that_preset() {
    let rig = Rig::new();
    rig.library.save("Pad").expect("saved");
    rig.ui.write(&rig.synth.params.cutoff, 2_000.0);
    rig.library.save("PAD").expect("saved");
    assert_eq!(rig.library.user(), ["PAD"]);
    rig.load(factory("Init"));
    rig.load(user("pad"));
    assert_eq!(rig.synth.params.cutoff.get(), 2_000.0);
}

#[test]
fn a_user_preset_from_an_older_schema_loads_through_the_migration() {
    let rig = Rig::new();
    std::fs::create_dir_all(&rig.folder.0).expect("made");
    let old = r#"{"haptoStateVersion":1,"parameters":{"freq":440.0}}"#;
    std::fs::write(rig.folder.0.join("Old mine.json"), old).expect("written");
    rig.library.refresh().expect("read");
    assert_eq!(rig.library.user(), ["Old mine"]);
    rig.load(user("Old mine"));
    assert_eq!(rig.synth.params.cutoff.get(), 440.0);
}

#[test]
fn a_name_that_cannot_be_a_file_name_on_every_system_is_refused() {
    let rig = Rig::new();
    for name in [
        "",
        " pad",
        "pad.",
        "a/b",
        "a\\b",
        "what?",
        "tab\there",
        "CON",
        "com1.x",
    ] {
        let refused = rig.library.save(name);
        assert!(
            matches!(refused, Err(PresetError::BadName(_))),
            "{name:?}: {refused:?}"
        );
    }
    let long = "x".repeat(101);
    assert!(matches!(
        rig.library.save(&long),
        Err(PresetError::BadName(_))
    ));
    rig.library.save(&"x".repeat(100)).expect("the longest");
    rig.library.save("Café · 2").expect("any other character");
}

#[test]
fn the_check_passes_good_presets() {
    check_presets::<Synth>().expect("every preset loads");
}

/// A synth whose presets break the check in the way that `$presets` says.
macro_rules! checked {
    ($name:ident, $presets:expr) => {
        struct $name;

        impl Plugin for $name {
            const INFO: PluginInfo = Synth::INFO;
            const PRESETS: Presets = Presets::new($presets);
            type Params = ();
            type Processor = Silent;

            fn new(_: (), _: Parts) -> Self {
                $name
            }

            fn activate(&mut self, _: &ProcessSetup) -> Silent {
                Silent
            }
        }
    };
}

const GOOD: &str = r#"{"haptoStateVersion":1,"parameters":{}}"#;

checked!(
    Broken,
    &[
        Preset::new("Fine", GOOD),
        Preset::new("Broken", r#"{"parameters":{}}"#)
    ]
);
checked!(Twice, &[Preset::new("Pad", GOOD), Preset::new("Pad", GOOD)]);
checked!(Unnamed, &[Preset::new("", GOOD)]);
checked!(
    SameProgram,
    &[
        Preset::new("A", GOOD),
        Preset::new("B", GOOD).with_program(0, Program::number(1)),
    ]
);

#[test]
fn the_check_names_a_preset_that_does_not_load_or_repeats_a_name_or_a_program() {
    let broken = check_presets::<Broken>().expect_err("refused");
    assert_eq!(
        broken.to_string(),
        "the preset \"Broken\" didn't load: the saved block's haptoStateVersion is missing or \
         not a whole number from 1"
    );
    assert!(matches!(
        check_presets::<Twice>(),
        Err(PresetError::RepeatedName(name)) if name == "Pad"
    ));
    assert!(matches!(
        check_presets::<Unnamed>(),
        Err(PresetError::RepeatedName(name)) if name.is_empty()
    ));
    assert!(matches!(
        check_presets::<SameProgram>(),
        Err(PresetError::RepeatedProgram {
            first: "A",
            second: "B"
        })
    ));
}

#[test]
fn each_factory_preset_has_a_program_by_its_place_unless_it_sets_one() {
    const MANY: Presets = Presets::new(&[
        Preset::new("A", GOOD),
        Preset::new("B", GOOD).with_program(130, Program::number(7)),
    ]);
    let first = MidiProgram {
        bank: 0,
        program: Program::number(1),
    };
    assert_eq!(MANY.program(0), Some(first));
    let second = MANY.program(1).expect("listed");
    assert_eq!(second.bank_select(), (1, 2));
    assert_eq!(MANY.by_program(second), Some(1));
    assert_eq!(MANY.program(2), None);

    // The 130th preset of a long list is program 2 of bank 1.
    let long: &'static [Preset] = Box::leak(vec![Preset::new("X", GOOD); 130].into_boxed_slice());
    let program = Presets::new(long).program(129).expect("listed");
    assert_eq!((program.bank, program.program.wire()), (1, 1));
}

checked!(Without, &[]);

/// A plugin that declares no presets at all.
struct Plain;

impl Plugin for Plain {
    const INFO: PluginInfo = Synth::INFO;
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Plain
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[test]
fn a_plugin_without_presets_refuses_every_request_and_saves_no_section() {
    let (_, parts) = Parts::for_plugin::<Plain>().expect("declared");
    let library = parts.presets();
    let folder = Folder::new();
    library.set_folder(folder.0.clone());
    assert!(matches!(library.save("Pad"), Err(PresetError::NoPresets)));
    assert!(matches!(
        library.load(&factory("Init")),
        Err(PresetError::NoPresets)
    ));
    assert!(matches!(library.refresh(), Err(PresetError::NoPresets)));
    assert!(!folder.0.exists(), "nothing written");
    let saved: Json = serde_json::from_slice(&parts.saved().save()).expect("JSON");
    assert!(saved.get("extra").is_none());

    // An empty list still has the user's presets.
    let (_, parts) = Parts::for_plugin::<Without>().expect("declared");
    parts.presets().set_folder(folder.0.clone());
    parts.presets().save("Mine").expect("saved");
    assert_eq!(parts.presets().user(), ["Mine"]);
}
