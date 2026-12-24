//! The section that records the current preset, read from any shape,
//! written only when it has something to say, and keeping the fields that a
//! newer build added, and the rules for a user preset's file name. A host's
//! load on another thread that lands inside a tick isn't marked modified.
//! The compile-time check of declared presets names each mistake that a
//! plugin's source can make, in a list of any length. A request names the
//! user's preset of exactly its name first.

use std::sync::Arc;

use hapto_params::{Declarer, Float, FloatDecl, Params};
use serde_json::json;

use super::files::{checked, same_name};
use super::{Mark, Preset, PresetLibrary, PresetRef, Presets, check_declared, named};
use crate::layout::StereoOut;
use crate::{
    AuCodes, Block, Category, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    SavedState, Status,
};

#[test]
fn a_mark_writes_no_section_until_it_has_a_preset_or_a_program() {
    assert_eq!(Mark::default().section(), json!(null));
    let program = Mark {
        program: 3,
        ..Mark::default()
    };
    assert_eq!(program.section(), json!({"program": 3}));
    let current = Mark {
        current: Some(PresetRef::User("Pad".into())),
        modified: true,
        ..Mark::default()
    };
    assert_eq!(
        current.section(),
        json!({"preset": {"user": "Pad"}, "modified": true})
    );
    assert_eq!(Mark::read(Some(&current.section())), current);
}

#[test]
fn a_mark_writes_back_the_fields_that_a_newer_build_added() {
    let newer = json!({
        "preset": {"factory": "Init"},
        "modified": false,
        "program": 2,
        "colour": "red",
        "tags": ["warm"],
    });
    let mark = Mark::read(Some(&newer));
    assert_eq!(mark.program, 2);
    assert_eq!(mark.section(), newer);
    let alone = json!({"colour": "red"});
    assert_eq!(Mark::read(Some(&alone)).section(), alone);
}

#[test]
fn a_section_of_the_wrong_shape_reads_as_its_defaults() {
    assert_eq!(Mark::read(None), Mark::default());
    assert_eq!(Mark::read(Some(&json!([1, 2]))), Mark::default());
    let odd = json!({"preset": {"other": "Pad"}, "modified": true, "program": -1});
    assert_eq!(
        Mark::read(Some(&odd)),
        Mark::default(),
        "no preset, so not modified"
    );
    let big = json!({"program": u64::from(u32::MAX) + 1});
    assert_eq!(Mark::read(Some(&big)).program, 0);
}

#[test]
fn a_name_is_a_file_name_on_every_system_or_refused() {
    for name in ["Pad", "Warm pad 2", "Café", "a.b", "-", "CONSOLE", "com10"] {
        assert!(checked(name).is_ok(), "{name:?}");
    }
    for name in [
        "",
        " a",
        "a ",
        ".a",
        "a.",
        "a:b",
        "a|b",
        "a\u{7}",
        "nul",
        "Lpt9.json",
        "AUX .x",
    ] {
        assert!(checked(name).is_err(), "{name:?}");
    }
    assert!(same_name("Pad", "pAD"));
    assert!(same_name("Ärger", "ärger"));
    assert!(!same_name("Pad", "Pads"));
}

struct Cutoff(Float);

impl Params for Cutoff {
    fn declare(p: &mut Declarer) -> Self {
        Cutoff(p.add(FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)))
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Sleep
    }
}

struct Synth(Cutoff);

impl Plugin for Synth {
    const INFO: PluginInfo = PluginInfo {
        name: "Synth",
        vendor: "Example",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.example.preset-race",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"prce",
            manufacturer: *b"Exmp",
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
    const PRESETS: Presets = Presets::new(&[
        Preset::new(
            "Init",
            r#"{"haptoStateVersion":1,"parameters":{"cutoff":1000.0}}"#,
        ),
        Preset::new(
            "Bright",
            r#"{"haptoStateVersion":1,"parameters":{"cutoff":8000.0}}"#,
        ),
    ]);
    type Params = Cutoff;
    type Processor = Silent;

    fn new(cutoff: Cutoff, _: Parts) -> Self {
        Synth(cutoff)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// An instance's driver, library and saved state, with `preset` loaded and
/// applied.
fn instance(preset: &str) -> (Driver, PresetLibrary, Arc<SavedState>, Synth) {
    let (params, parts) = Parts::for_plugin::<Synth>().expect("declared");
    let driver = Driver::of(&parts);
    let library = parts.presets().clone();
    let saved = Arc::clone(parts.saved());
    let synth = Synth::new(params, parts);
    driver.tick();
    library
        .load(&PresetRef::Factory(preset.into()))
        .expect("loaded");
    driver.tick();
    driver.tick();
    (driver, library, saved, synth)
}

/// The tick's session pass has run and found nothing owed. Then a host's
/// load lands on its own thread, as an Audio Units host's may, before the
/// library's part of the same tick runs.
#[test]
fn a_hosts_load_that_lands_after_the_sessions_pass_is_not_marked_modified() {
    let block = {
        let (_driver, _library, saved, _synth) = instance("Bright");
        saved.save()
    };
    let (driver, library, saved, synth) = instance("Init");
    assert!(!library.current().expect("current").modified);

    let loading = Arc::clone(&saved);
    std::thread::spawn(move || loading.load(&block))
        .join()
        .expect("joined")
        .expect("loaded");
    library.tick();
    driver.tick();
    driver.tick();
    let current = library.current().expect("current");
    assert_eq!(current.preset, PresetRef::Factory("Bright".into()));
    assert!(!current.modified);
    assert_eq!(synth.0.0.get(), 8_000.0);

    // A change after that marks it modified, as usual.
    let cutoff = synth.0.0.id();
    saved.set().program().load().restore(cutoff, 500.0);
    driver.tick();
    assert!(library.current().expect("current").modified);
}

/// Runs the check at run time and returns its panic's message, if any.
fn declared(presets: Presets, midi_input: bool) -> Option<String> {
    std::panic::catch_unwind(|| check_declared(presets, midi_input))
        .err()
        .map(|panic| {
            panic
                .downcast_ref::<&str>()
                .map(ToString::to_string)
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_default()
        })
}

/// `count` presets, named "0" up, with programs by their places.
fn many(count: usize) -> &'static [Preset] {
    let presets: Vec<Preset> = (0..count)
        .map(|index| Preset::new(String::leak(index.to_string()), "{}"))
        .collect();
    presets.leak()
}

// A good list passes at compile time.
const _: () = check_declared(
    Presets::new(&[Preset::new("Init", "{}"), Preset::new("Pad", "{}")]).with_program_change(),
    true,
);

#[test]
fn the_declared_check_names_each_mistake_in_the_source() {
    let good = [Preset::new("Init", "{}"), Preset::new("Pad", "{}")];
    let good: &'static [Preset] = Box::leak(Box::new(good));
    assert_eq!(declared(Presets::new(good), false), None);
    let message = declared(Presets::new(good).with_program_change(), false);
    assert!(message.is_some_and(|message| message.contains("midi_input")));

    let empty: &'static [Preset] = Box::leak(Box::new([Preset::new("", "{}")]));
    let message = declared(Presets::new(empty), true);
    assert!(message.is_some_and(|message| message.contains("empty name")));

    let twice = [Preset::new("Pad", "{}"), Preset::new("Pad", "{}")];
    let message = declared(Presets::new(Box::leak(Box::new(twice))), true);
    assert!(message.is_some_and(|message| message.contains("one name")));

    let program = crate::midi::Program::number(1);
    let same = [
        Preset::new("A", "{}"),
        Preset::new("B", "{}").with_program(0, program),
    ];
    let message = declared(Presets::new(Box::leak(Box::new(same))), true);
    assert!(message.is_some_and(|message| message.contains("one MIDI program")));
}

#[test]
#[cfg_attr(
    miri,
    ignore = "12,000 presets take minutes to interpret, and no unsafe code runs"
)]
fn the_declared_check_finds_a_repeat_anywhere_in_a_long_list() {
    assert_eq!(declared(Presets::new(many(4096)), true), None);
    let mut long = many(3000).to_vec();
    long.push(Preset::new("1234", "{}"));
    let message = declared(Presets::new(long.leak()), true);
    assert!(message.is_some_and(|message| message.contains("one name")));

    // Past the table, only an empty name is checked here.
    let mut longer = many(5000).to_vec();
    longer.push(Preset::new("17", "{}"));
    assert_eq!(declared(Presets::new(longer.leak()), true), None);
}

/// A folder where case matters may hold both names.
#[test]
fn a_request_names_the_preset_of_exactly_its_name_first() {
    let names = ["Pad".to_owned(), "pad".to_owned(), "Lead".to_owned()];
    assert_eq!(named(&names, "pad"), Some("pad"));
    assert_eq!(named(&names, "Pad"), Some("Pad"));
    assert_eq!(
        named(&names, "PAD"),
        Some("Pad"),
        "the first in another case"
    );
    assert_eq!(named(&names, "lead"), Some("Lead"));
    assert_eq!(named(&names, "Bass"), None);
}
