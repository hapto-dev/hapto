//! The plugin's parameters as the component publishes them: each by its host
//! id, in declaration order, in its own units, with its text.

use hapto_params::{Kind, ParamDecl, ParamId, ParamSet};
use objc2_audio_toolbox::{
    AudioUnitParameterInfo, AudioUnitParameterOptions, AudioUnitParameterStringFromValue,
    AudioUnitParameterUnit, AudioUnitParameterValueFromString, kAudioUnitErr_InvalidParameter,
    kAudioUnitErr_InvalidPropertyValue,
};
use objc2_core_foundation::{CFArray, CFRetained, CFString};

use super::data::{AnyBitPattern, handed, text_of};

/// `AudioUnitParameterStringFromValue`, with the value's pointer nullable.
/// A null one stands for the parameter's current value.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct StringFromValue {
    pub(super) param: u32,
    pub(super) value: *const f32,
    pub(super) string: *const CFString,
}

/// `AudioUnitParameterValueFromString`, with the string's pointer as a host
/// may pass it.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct ValueFromString {
    pub(super) param: u32,
    pub(super) string: *const CFString,
    pub(super) value: f32,
}

const _: () = {
    assert!(size_of::<StringFromValue>() == size_of::<AudioUnitParameterStringFromValue>());
    assert!(size_of::<ValueFromString>() == size_of::<AudioUnitParameterValueFromString>());
};

// SAFETY: numbers and raw pointers, which have no invalid bit pattern.
unsafe impl AnyBitPattern for StringFromValue {}
// SAFETY: as above.
unsafe impl AnyBitPattern for ValueFromString {}

/// The parameter that the host's id names, with its declaration.
pub(super) fn param(set: &ParamSet, host_id: u32) -> Option<(ParamId, &ParamDecl)> {
    let id = set.by_host_id(host_id)?;
    Some((id, set.decl(id)))
}

/// Returns every parameter's host id, in declaration order, which Logic and
/// GarageBand list them in.
pub(super) fn list(set: &ParamSet) -> Vec<u32> {
    set.ids().map(|id| set.host_id(id)).collect()
}

/// Returns the info of `decl`, with its name and unit name as strings that
/// the host releases.
pub(super) fn info(decl: &ParamDecl) -> AudioUnitParameterInfo {
    let flags = AudioUnitParameterOptions::Flag_IsReadable
        | AudioUnitParameterOptions::Flag_IsWritable
        | AudioUnitParameterOptions::Flag_IsHighResolution
        | AudioUnitParameterOptions::Flag_ValuesHaveStrings
        | AudioUnitParameterOptions::Flag_HasCFNameString
        | AudioUnitParameterOptions::Flag_CFNameRelease
        | display(decl);
    let (unit, unit_name) = unit(decl);
    let mut info = AudioUnitParameterInfo {
        name: [0; 52],
        unitName: unit_name.map_or(std::ptr::null(), handed),
        clumpID: 0,
        cfNameString: handed(CFString::from_str(decl.name)),
        unit,
        minValue: decl.kind.start(),
        maxValue: decl.kind.end(),
        defaultValue: decl.default_value(),
        flags,
    };
    // The header calls the C name unused, but some hosts show only it. It
    // keeps a NUL at its end.
    let room = info.name.len() - 1;
    for (slot, byte) in info.name.iter_mut().zip(decl.name.bytes().take(room)) {
        *slot = byte.cast_signed();
    }
    info
}

/// Returns the Audio Units unit of `decl`, and a name for a unit that Audio
/// Units has no code for.
fn unit(decl: &ParamDecl) -> (AudioUnitParameterUnit, Option<CFRetained<CFString>>) {
    let unit = match decl.kind {
        Kind::Choice(_) => AudioUnitParameterUnit::Indexed,
        Kind::Bool => AudioUnitParameterUnit::Boolean,
        Kind::Continuous(_) => match decl.unit {
            "" => AudioUnitParameterUnit::Generic,
            "%" => AudioUnitParameterUnit::Percent,
            "s" => AudioUnitParameterUnit::Seconds,
            "Hz" => AudioUnitParameterUnit::Hertz,
            "dB" => AudioUnitParameterUnit::Decibels,
            "ms" => AudioUnitParameterUnit::Milliseconds,
            other => {
                return (
                    AudioUnitParameterUnit::CustomUnit,
                    Some(CFString::from_str(other)),
                );
            }
        },
    };
    (unit, None)
}

/// Returns the display flag of the curve whose middle lies nearest the
/// middle of `decl`'s range, so a host's own slider and automation lane
/// follow the range's skew. A range with no skew gets none.
fn display(decl: &ParamDecl) -> AudioUnitParameterOptions {
    let Kind::Continuous(range) = decl.kind else {
        return AudioUnitParameterOptions::empty();
    };
    let Some(centre) = range.skew_centre() else {
        return AudioUnitParameterOptions::empty();
    };
    let (start, end) = (decl.kind.start(), decl.kind.end());
    let at = |proportion: f32| start + (end - start) * proportion;
    let mut curves = vec![
        (at(0.5), AudioUnitParameterOptions::empty()),
        (at(0.25), AudioUnitParameterOptions::Flag_DisplaySquareRoot),
        (at(0.125), AudioUnitParameterOptions::Flag_DisplayCubeRoot),
        (
            at(0.5_f32.sqrt()),
            AudioUnitParameterOptions::Flag_DisplaySquared,
        ),
        (
            at(0.5_f32.cbrt()),
            AudioUnitParameterOptions::Flag_DisplayCubed,
        ),
    ];
    // A logarithmic curve's middle is the geometric mean, which only a range
    // above zero has.
    if start > 0.0 {
        curves.push((
            (start * end).sqrt(),
            AudioUnitParameterOptions::Flag_DisplayLogarithmic,
        ));
    }
    curves
        .into_iter()
        .min_by(|(a, _), (b, _)| (a - centre).abs().total_cmp(&(b - centre).abs()))
        .map_or(AudioUnitParameterOptions::empty(), |(_, flag)| flag)
}

/// Returns the request of `ParameterStringFromValue` with the text of the
/// value that it names, or of the parameter's current value if it names none.
pub(super) fn string_from_value(
    set: &ParamSet,
    request: StringFromValue,
) -> Result<StringFromValue, i32> {
    let (id, decl) = param(set, request.param).ok_or(kAudioUnitErr_InvalidParameter)?;
    // SAFETY: the header's contract: the pointer is null or names a value
    // that the host holds through the call.
    let value = unsafe { request.value.as_ref() }
        .copied()
        .unwrap_or_else(|| set.value(id));
    Ok(StringFromValue {
        string: handed(CFString::from_str(&decl.format_real(value))),
        ..request
    })
}

/// Returns the request of `ParameterValueFromString` with the value that its
/// text reads as, made legal as a write would make it, so a host is never
/// handed a value outside the range or between two steps.
pub(super) fn value_from_string(
    set: &ParamSet,
    request: ValueFromString,
) -> Result<ValueFromString, i32> {
    let (id, decl) = param(set, request.param).ok_or(kAudioUnitErr_InvalidParameter)?;
    // SAFETY: the header's contract: the host passes a string, or null.
    let text = unsafe { text_of(request.string) }.ok_or(kAudioUnitErr_InvalidPropertyValue)?;
    let value = decl
        .parse_real(&text, set.value(id))
        .and_then(|value| decl.edit_value(value))
        .ok_or(kAudioUnitErr_InvalidPropertyValue)?;
    Ok(ValueFromString { value, ..request })
}

/// Returns the labels of a choice, as the strings of its values, or `None`
/// for any other parameter.
pub(super) fn value_strings(decl: &ParamDecl) -> Option<CFRetained<CFArray<CFString>>> {
    let Kind::Choice(labels) = decl.kind else {
        return None;
    };
    let strings: Vec<CFRetained<CFString>> = labels
        .iter()
        .map(|label| CFString::from_str(&label))
        .collect();
    Some(CFArray::from_retained_objects(&strings))
}
