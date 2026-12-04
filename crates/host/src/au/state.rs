//! The class info, the state that a host saves and restores: the keys that
//! every component's state has, and Hapto's saved block beside them.

use hapto_params::ParamSet;
use objc2_audio_toolbox::kAudioUnitErr_InvalidPropertyValue;
use objc2_core_foundation::{
    CFData, CFDictionary, CFMutableDictionary, CFNumber, CFRetained, CFString, CFType,
};

use super::data::host_object;
use super::host::Host;
use super::{code, params, type_code};
use crate::Plugin;
use crate::engine::Engine;

/// The key of Hapto's saved block in the class info.
const HAPTO_STATE: &str = "hapto-state";

/// The key that JUCE's wrapper keeps a plugin's state under, which the JUCE
/// adapter fills with Hapto's saved block.
const JUCE_STATE: &str = "jucePluginState";

/// The class info, a dictionary of keys to values of several types.
pub(super) type ClassInfo = CFMutableDictionary<CFString, CFType>;

/// Returns the class info of the instance, named `preset`.
pub(super) fn save<P: Plugin>(engine: &Engine<P, Host>, preset: &str) -> CFRetained<ClassInfo> {
    let codes = P::INFO.au_codes;
    let info = ClassInfo::empty();
    let set = |key: &'static str, value: &CFType| info.set(&CFString::from_static_str(key), value);
    let number = |chars: [u8; 4]| CFNumber::new_i32(code(chars).cast_signed());
    set("version", &CFNumber::new_i32(0));
    set("type", &number(type_code::<P>()));
    set("subtype", &number(codes.subtype));
    set("manufacturer", &number(codes.manufacturer));
    set("name", &CFString::from_str(preset));
    set("data", &CFData::from_bytes(&parameter_data(engine.set())));
    set(HAPTO_STATE, &CFData::from_bytes(&engine.save()));
    info
}

/// Restores the class info `info`, and returns the preset name it carries,
/// if any.
///
/// Hapto's saved block is preferred, then the one that the JUCE adapter's
/// component saved. A class info with neither, which another version of the
/// component might have written, restores the parameter data that every
/// component's state carries.
///
/// # Safety
///
/// `info` is null or a live CoreFoundation object.
pub(super) unsafe fn restore<P: Plugin>(
    engine: &Engine<P, Host>,
    info: *const CFType,
) -> Result<Option<String>, i32> {
    // SAFETY: the caller's.
    let object = unsafe { host_object(info) }.ok_or(kAudioUnitErr_InvalidPropertyValue)?;
    let dictionary = object
        .downcast_ref::<CFDictionary>()
        .ok_or(kAudioUnitErr_InvalidPropertyValue)?;
    // SAFETY: a dictionary's type parameters only name what it holds. Every
    // key and value is a CoreFoundation object, and each value read below is
    // checked for its type.
    let dictionary =
        unsafe { &*std::ptr::from_ref(dictionary).cast::<CFDictionary<CFString, CFType>>() };
    let value = |key: &'static str| dictionary.get(&CFString::from_static_str(key));
    let number = |key| value(key)?.downcast::<CFNumber>().ok()?.as_i32();
    let bytes = |key| Some(value(key)?.downcast::<CFData>().ok()?.to_vec());
    let codes = P::INFO.au_codes;
    // Version 1 is what an AUv3 writes, and JUCE takes it too.
    let version_ok = matches!(number("version"), Some(0 | 1));
    let ours = number("subtype") == Some(code(codes.subtype).cast_signed())
        && number("manufacturer") == Some(code(codes.manufacturer).cast_signed());
    if !version_ok || !ours {
        return Err(kAudioUnitErr_InvalidPropertyValue);
    }
    if let Some(block) = bytes(HAPTO_STATE).or_else(|| bytes(JUCE_STATE)) {
        engine
            .load_saved(&block)
            .map_err(|_| kAudioUnitErr_InvalidPropertyValue)?;
    } else if let Some(data) = bytes("data") {
        restore_parameter_data(engine, &data);
    }
    let name = value("name").and_then(|name| name.downcast::<CFString>().ok());
    Ok(name.map(|name| name.to_string()))
}

/// Returns the parameters' values in the layout of Apple's base classes, big
/// endian: the global scope's element 0, its count, then each parameter's id
/// and value.
fn parameter_data(set: &ParamSet) -> Vec<u8> {
    let mut bytes = Vec::new();
    let count = u32::try_from(set.len()).unwrap_or(u32::MAX);
    for word in [0, 0, count] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    for id in set.ids() {
        bytes.extend_from_slice(&set.host_id(id).to_be_bytes());
        bytes.extend_from_slice(&set.value(id).to_bits().to_be_bytes());
    }
    bytes
}

/// Writes the values that the global scope's element 0 holds in `bytes`, as
/// [`parameter_data`] lays them out. What it can't read is left alone.
fn restore_parameter_data<P: Plugin>(engine: &Engine<P, Host>, bytes: &[u8]) {
    let mut words = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_be_bytes(*word));
    while let (Some(scope), Some(element), Some(count)) = (words.next(), words.next(), words.next())
    {
        for _ in 0..count {
            let (Some(id), Some(bits)) = (words.next(), words.next()) else {
                return;
            };
            if scope == 0
                && element == 0
                && let Some((param, decl)) = params::param(engine.set(), id)
            {
                engine.host_write(param, decl.kind.normalize(f32::from_bits(bits)));
            }
        }
    }
}
