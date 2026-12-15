//! The check of a plugin's factory presets that its own test runs.

use super::{PresetError, PresetRef, load_factory};
use crate::{Driver, Parts, Plugin};

/// Checks `P`'s factory presets, as a test of the plugin does, so a preset
/// that doesn't load fails the test rather than a user's host.
///
/// It builds one instance of `P` with no host, as a test does, and loads each
/// factory preset into it in turn, through the plugin's migration, as a
/// host's program list loads it. It also checks that each preset has a name
/// of its own and a MIDI program of its own.
///
/// # Errors
///
/// The first problem it finds:
///
/// - [`PresetError::RepeatedName`] for an empty name or one that two presets
///   share
/// - [`PresetError::RepeatedProgram`] for two presets with one MIDI program
/// - [`PresetError::Load`] for a preset whose block doesn't load, with the
///   [`LoadError`](crate::LoadError) that says why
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
    for (index, preset) in factory.iter().enumerate() {
        let earlier = &factory[..index];
        if preset.name().is_empty() || earlier.iter().any(|other| other.name() == preset.name()) {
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
    let plugin = P::new(params, parts);
    driver.tick();
    for (index, preset) in factory.iter().enumerate() {
        if let Some(Err(error)) = load_factory(&saved, presets, index) {
            let preset = PresetRef::Factory(preset.name().to_owned());
            return Err(PresetError::Load { preset, error });
        }
        driver.tick();
    }
    drop(plugin);
    Ok(())
}
