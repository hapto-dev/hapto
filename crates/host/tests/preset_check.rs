//! `check_presets` as a plugin's test runs it: it passes good presets, and
//! names an empty or repeated name, a repeated program, Program Change
//! without MIDI input, a preset that doesn't load, with the reason as its
//! source, a misspelt parameter key, a newer plugin state version, a section
//! that doesn't apply, and a kept key that names nothing.

mod preset_rig;

use std::error::Error;

use hapto_host::midi::Program;
use hapto_host::{
    LoadError, Parts, Plugin, PluginInfo, Preset, PresetError, Presets, ProcessSetup, check_presets,
};
use hapto_params::Value;
use preset_rig::{Silent, Synth, SynthParams};

#[test]
fn the_check_passes_good_presets() {
    check_presets::<Synth>().expect("every preset loads");
}

/// A synth with the test synth's parameters, a window size saved in the
/// session, and `$presets`, with MIDI input as `$midi` says.
macro_rules! checked {
    ($name:ident, $presets:expr) => {
        checked!($name, $presets, true);
    };
    ($name:ident, $presets:expr, $midi:expr) => {
        struct $name {
            _window: Value<u32>,
        }

        impl Plugin for $name {
            const INFO: PluginInfo = PluginInfo {
                midi_input: $midi,
                ..Synth::INFO
            };
            const PRESETS: Presets = $presets;
            type Params = SynthParams;
            type Processor = Silent;

            fn new(_: SynthParams, mut parts: Parts) -> Self {
                let window = parts.saved_value("window", 1_u32).expect("free");
                $name { _window: window }
            }

            fn activate(&mut self, _: &ProcessSetup) -> Silent {
                Silent
            }
        }
    };
}

const GOOD: &str = r#"{"haptoStateVersion":1,"parameters":{"cutoff":500.0}}"#;

checked!(
    Twice,
    Presets::new(&[Preset::new("Pad", GOOD), Preset::new("Pad", GOOD)])
);
checked!(Unnamed, Presets::new(&[Preset::new("", GOOD)]));
checked!(
    SameProgram,
    Presets::new(&[
        Preset::new("A", GOOD),
        Preset::new("B", GOOD).with_program(0, Program::number(1)),
    ])
);
checked!(
    Unheard,
    Presets::new(&[Preset::new("A", GOOD)]).with_program_change(),
    false
);

#[test]
fn the_check_names_names_and_programs_that_are_not_a_presets_own() {
    assert!(matches!(
        check_presets::<Twice>(),
        Err(PresetError::RepeatedName(name)) if name == "Pad"
    ));
    assert!(matches!(
        check_presets::<Unnamed>(),
        Err(PresetError::EmptyName)
    ));
    assert!(matches!(
        check_presets::<SameProgram>(),
        Err(PresetError::RepeatedProgram {
            first: "A",
            second: "B"
        })
    ));
    assert!(matches!(
        check_presets::<Unheard>(),
        Err(PresetError::NoMidiInput)
    ));
}

checked!(
    Broken,
    Presets::new(&[
        Preset::new("Fine", GOOD),
        Preset::new("Broken", r#"{"parameters":{}}"#)
    ])
);

/// The reason is the error's source, so a report that walks the chain says
/// it once.
#[test]
fn the_check_names_a_preset_that_does_not_load_with_the_reason_as_its_source() {
    let broken = check_presets::<Broken>().expect_err("refused");
    assert!(matches!(
        &broken,
        PresetError::Load {
            error: LoadError::BadVersion,
            ..
        }
    ));
    assert_eq!(broken.to_string(), "the preset \"Broken\" didn't load");
    let source = broken.source().map(ToString::to_string);
    assert_eq!(
        source.as_deref(),
        Some("the saved block's haptoStateVersion is missing or not a whole number from 1")
    );
}

checked!(
    Typo,
    Presets::new(&[Preset::new(
        "Loud",
        r#"{"haptoStateVersion":1,"parameters":{"cutof":5000.0}}"#,
    )])
);
checked!(
    Newer,
    Presets::new(&[Preset::new(
        "Later",
        r#"{"haptoStateVersion":1,"pluginStateVersion":7,"parameters":{"cutoff":500.0}}"#,
    )])
);
checked!(
    BadSection,
    Presets::new(&[Preset::new(
        "Wide",
        r#"{"haptoStateVersion":1,"parameters":{},"extra":{"window":"nine"}}"#,
    )])
);

/// Each of these loads in a host, which keeps the key or the version in
/// every later save, or leaves the section as it was.
#[test]
fn the_check_names_a_misspelt_key_a_newer_schema_and_a_section_that_does_not_apply() {
    assert!(matches!(
        check_presets::<Typo>(),
        Err(PresetError::UnknownKey { preset: "Loud", key }) if key == "cutof"
    ));
    assert!(matches!(
        check_presets::<Newer>(),
        Err(PresetError::NewerSchema {
            preset: "Later",
            version: 7
        })
    ));
    assert!(matches!(
        check_presets::<BadSection>(),
        Err(PresetError::SectionRefused { preset: "Wide", key }) if key == "window"
    ));
}

checked!(
    KeptTypo,
    Presets::new(&[Preset::new("Loud", GOOD)]).with_kept(&["windwo"])
);
checked!(
    Kept,
    Presets::new(&[Preset::new(
        "Tuned",
        r#"{"haptoStateVersion":1,"parameters":{},"extra":{"tuning":{"a4":442}}}"#,
    )])
    .with_kept(&["level", "window", "tuning"])
);

/// A key names a declared parameter, a section that a new instance saves,
/// or something that a factory preset holds.
#[test]
fn the_check_names_a_kept_key_that_names_nothing() {
    assert!(matches!(
        check_presets::<KeptTypo>(),
        Err(PresetError::UnknownKept("windwo"))
    ));
    check_presets::<Kept>().expect("each key names something");
}
