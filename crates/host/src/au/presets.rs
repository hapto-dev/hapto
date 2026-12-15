//! The factory presets as Audio Units offers them: the
//! `kAudioUnitProperty_FactoryPresets` array of `AUPreset`s, numbered by
//! their place in the plugin's list.

use std::any::TypeId;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use objc2_audio_toolbox::AUPreset;
use objc2_core_foundation::{CFArray, CFIndex, CFRetained, CFString};

use crate::engine::Engine;
use crate::{Plugin, PresetRef};

use super::host::Host;
use super::instance::State;

/// One plugin's factory presets as `AUPreset`s, made once in the process and
/// never freed, so an array that a host keeps after it closes the instance
/// still points at live presets.
struct Listed(&'static [AUPreset]);

// SAFETY: each preset's name is an immutable CFString that is never
// released, and CoreFoundation lets any thread read an immutable string. The
// list itself is never written after it is made.
unsafe impl Send for Listed {}
// SAFETY: as above.
unsafe impl Sync for Listed {}

/// Each plugin's list, by the plugin's type.
static LISTED: Mutex<Option<HashMap<TypeId, Listed>>> = Mutex::new(None);

/// Returns `P`'s factory presets as `AUPreset`s, making them the first time.
fn listed<P: Plugin>() -> &'static [AUPreset] {
    let mut listed = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
    let by_type = listed.get_or_insert_with(HashMap::new);
    let made = by_type.entry(TypeId::of::<P>()).or_insert_with(|| {
        let presets: Vec<AUPreset> = P::PRESETS
            .factory()
            .iter()
            .enumerate()
            .map(|(place, preset)| AUPreset {
                presetNumber: i32::try_from(place).unwrap_or(i32::MAX),
                // Kept for the process's life, as the list is.
                presetName: CFRetained::into_raw(CFString::from_str(preset.name()))
                    .as_ptr()
                    .cast_const(),
            })
            .collect();
        Listed(Box::leak(presets.into_boxed_slice()))
    });
    made.0
}

/// Returns whether the component lists factory presets, which it does for a
/// plugin that declares any.
pub(super) const fn has_factory_presets<P: Plugin>() -> bool {
    !P::PRESETS.factory().is_empty()
}

/// Returns the array of the factory presets, with a reference that the
/// caller hands to the host, as the property's copy rule asks. The array
/// holds pointers to the presets and retains nothing.
pub(super) fn factory_presets<P: Plugin>() -> Option<CFRetained<CFArray>> {
    let listed = listed::<P>();
    let mut values: Vec<*const c_void> = listed
        .iter()
        .map(|preset| std::ptr::from_ref(preset).cast())
        .collect();
    let count = CFIndex::try_from(values.len()).ok()?;
    // SAFETY: `values` holds `count` pointers and lives through the call.
    // With no callbacks the array keeps each pointer as it is, and each
    // points into the list, which lives for the process.
    unsafe { CFArray::new(None, values.as_mut_ptr(), count, std::ptr::null()) }
}

/// Returns the number and the name of the present preset.
///
/// It is the one that the host set last, or that the class info it restored
/// last named, as Apple's base classes keep it. After a preset that loaded
/// since, from the plugin's page or from MIDI, a save of the user's preset,
/// or a rename of the current one, the current preset is the present one
/// instead: a factory preset by its number and name, or one of the user's
/// own by its name, with the number -1.
pub(super) fn present<P: Plugin>(engine: &Engine<P, Host>, state: &State) -> (i32, String) {
    let named = (state.preset_number, state.preset.clone());
    if engine.preset_names() == state.named_at {
        return named;
    }
    match engine.current_preset() {
        Some(PresetRef::Factory(name)) => match P::PRESETS.index_of(&name) {
            Some(place) => (i32::try_from(place).unwrap_or(i32::MAX), name),
            None => (-1, name),
        },
        Some(PresetRef::User(name)) => (-1, name),
        None => named,
    }
}
