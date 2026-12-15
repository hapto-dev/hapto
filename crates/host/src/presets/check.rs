//! The check of a plugin's factory presets that its own test runs.

use serde_json::{Map, Value as Json};

use super::{PresetError, PresetRef, load_factory};
use crate::{Driver, Parts, Plugin};

/// The fields of a block whose keys a kept key may name.
const FIELDS: [&str; 3] = ["parameters", "runTime", "extra"];

/// Checks `P`'s factory presets, as a test of the plugin does, so a preset
/// that a host would load wrong fails the test rather than a user's host.
///
/// It checks what the compile-time check of an exported plugin checks (the
/// [`Presets`](super::Presets) docs list it), then builds one instance of
/// `P` with no host, as a test does, and loads each factory preset into it
/// in turn, through the plugin's migration, as a host's program list loads
/// it, and ticks it, so each section applies.
///
/// # Errors
///
/// The first problem it finds:
///
/// - [`PresetError::EmptyName`], [`PresetError::RepeatedName`] and
///   [`PresetError::RepeatedProgram`] for names and MIDI programs that aren't
///   each a preset's own
/// - [`PresetError::NoMidiInput`] for Program Change turned on for a plugin
///   that takes no MIDI input
/// - [`PresetError::NewerSchema`] for a preset of a newer plugin state
///   version than [`Plugin::SCHEMA_VERSION`]
/// - [`PresetError::UnknownKey`] for a parameter that the plugin doesn't
///   declare, such as a misspelt key, after the plugin's migration
/// - [`PresetError::Load`] for a preset whose block doesn't load, with the
///   [`LoadError`](crate::LoadError) that says why
/// - [`PresetError::SectionRefused`] for a section whose participant's apply
///   failed or panicked
/// - [`PresetError::UnknownKept`] for a key that
///   [`Presets::with_kept`](super::Presets::with_kept) names, which no
///   declared parameter has, nor the block of a new instance after its first
///   tick, nor any factory preset
///
/// # Panics
///
/// When the plugin's parameters are refused, which every test of the plugin
/// finds too, with the reason in the message.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/presets.rs")]
/// use hapto_host::{PresetError, check_presets};
///
/// // In the plugin's tests.
/// check_presets::<Synth>()?;
/// # Ok::<(), PresetError>(())
/// ```
pub fn check_presets<P: Plugin>() -> Result<(), PresetError> {
    let presets = P::PRESETS;
    let factory = presets.factory();
    if presets.has_program_change() && !P::INFO.midi_input {
        return Err(PresetError::NoMidiInput);
    }
    for (index, preset) in factory.iter().enumerate() {
        if preset.name().is_empty() {
            return Err(PresetError::EmptyName);
        }
        let earlier = &factory[..index];
        if earlier.iter().any(|other| other.name() == preset.name()) {
            return Err(PresetError::RepeatedName(preset.name().to_owned()));
        }
        let program = presets.program(index);
        if let Some(first) = (0..index).find(|&other| presets.program(other) == program) {
            return Err(PresetError::RepeatedProgram {
                first: factory[first].name(),
                second: preset.name(),
            });
        }
    }
    let (params, parts) = Parts::for_plugin::<P>()
        .unwrap_or_else(|error| panic!("{}: a declaration was refused: {error}", P::INFO.name));
    let driver = Driver::of(&parts);
    let saved = std::sync::Arc::clone(parts.saved());
    let set = std::sync::Arc::clone(parts.set());
    let session = parts.session().clone();
    let plugin = P::new(params, parts);
    driver.tick();
    // What a new instance saves, which a kept key may name.
    let mut known = Vec::new();
    if let Ok(Json::Object(block)) = serde_json::from_slice::<Json>(&saved.save()) {
        known.push(block);
    }
    let _ = session.take_failed_apply();
    for (index, preset) in factory.iter().enumerate() {
        let name = preset.name();
        let failed = |error| PresetError::Load {
            preset: PresetRef::Factory(name.to_owned()),
            error,
        };
        let (block, version) = saved.upgraded(preset.block().as_bytes()).map_err(failed)?;
        if version > P::SCHEMA_VERSION {
            return Err(PresetError::NewerSchema {
                preset: name,
                version,
            });
        }
        if let Some(Json::Object(parameters)) = block.get("parameters")
            && let Some(key) = parameters.keys().find(|key| set.id(key).is_none())
        {
            return Err(PresetError::UnknownKey {
                preset: name,
                key: key.clone(),
            });
        }
        known.push(block);
        if let Some(Err(error)) = load_factory(&saved, presets, index) {
            return Err(failed(error));
        }
        driver.tick();
        if let Some(key) = session.take_failed_apply() {
            return Err(PresetError::SectionRefused { preset: name, key });
        }
    }
    drop(plugin);
    let named = |key: &str| {
        set.id(key).is_some()
            || known.iter().any(|block: &Map<String, Json>| {
                FIELDS.iter().any(|field| {
                    block
                        .get(*field)
                        .and_then(|object| object.get(key))
                        .is_some()
                })
            })
    };
    match presets.keeps().iter().find(|key| !named(key)) {
        Some(key) => Err(PresetError::UnknownKept(key)),
        None => Ok(()),
    }
}
