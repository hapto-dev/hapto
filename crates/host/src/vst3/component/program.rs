//! The factory presets as VST3 offers them: a program list on the root unit
//! through `IUnitInfo`, and the program parameter that selects one.
//!
//! The host loads a preset by setting the program parameter through
//! `setParamNormalized`, on the UI thread. Its queue in `process` is ignored,
//! as JUCE's, iPlug2's and DPF's wrappers ignore it, because a host may send
//! the parameter's old value with a block while the plugin's own change is on
//! its way to the host.
//!
//! The parameter shows the factory preset in effect, which is the current
//! preset, modified or not, when that is a factory preset, found by its name
//! so a newer list shows it at its new place. Choosing it loads nothing, as
//! in JUCE. While none is in effect, a user's preset or the defaults, the
//! parameter shows the place of the factory preset loaded last, and any
//! choice loads. The first program that a host sets after it loads the
//! state loads nothing, because a host may send back the value that it
//! stored with the project, which would replace the state it just restored.
//! Once blocks have played for about a second, a program that the host sets is
//! the user's choice, and loads.

use ::vst3::Steinberg::Vst::{
    BusDirection, BusDirections_, CString, IUnitInfoTrait, MediaType, MediaTypes_, ParamID,
    ParameterInfo, ParameterInfo_::ParameterFlags_, ProgramListID, ProgramListInfo, String128,
    UnitID, UnitInfo, kNoParentUnitId, kNoProgramListId, kRootUnitId,
};
use ::vst3::Steinberg::{
    IBStream, int16, int32, kInvalidArgument, kResultFalse, kResultOk, kResultTrue, tresult,
};

use super::Component;
use super::midi::LAST_PROXY;
use crate::Plugin;
use crate::vst3::text::copy_utf16;

/// The program parameter's id, which is also the program list's: the last of
/// the ids that no parameter's hash takes, after every proxy's.
pub(super) const PROGRAM: ParamID = 0x7FFF_FFFF;
const _: () = assert!(PROGRAM > LAST_PROXY);

/// Returns how many programs the list holds: one for each factory preset, or
/// none for a plugin with fewer than two, which has nothing to choose.
pub(super) const fn programs<P: Plugin>() -> usize {
    match P::PRESETS.factory().len() {
        0 | 1 => 0,
        count => count,
    }
}

/// Returns whether the plugin has the program parameter.
pub(super) const fn has_program<P: Plugin>() -> bool {
    programs::<P>() > 0
}

/// Returns whether a host may route MIDI Program Change through the program
/// list: the plugin turned Program Change on, takes MIDI, and each factory
/// preset's program is its place in bank 0. The host then sets the program
/// parameter to the place, which loads the same preset that the engine's
/// own Program Change would. Otherwise Program Change reaches the plugin
/// only on its event inputs, which honours each preset's program and bank.
fn routes_program_change<P: Plugin>() -> bool {
    has_program::<P>()
        && P::PRESETS.has_program_change()
        && P::INFO.midi_input
        && (0..programs::<P>()).all(|place| {
            P::PRESETS.program(place).is_some_and(|program| {
                program.bank == 0 && usize::from(program.program.wire()) == place
            })
        })
}

/// Returns the program at the 0..1 value `normalized`, as VST3 steps a list.
pub(super) fn program_at<P: Plugin>(normalized: f64) -> u32 {
    let last = programs::<P>().saturating_sub(1) as f64;
    // In range, so the cast is exact.
    (normalized.clamp(0.0, 1.0) * last).round() as u32
}

/// Returns the 0..1 value of `program`.
pub(super) fn normalized_of<P: Plugin>(program: u32) -> f64 {
    let last = programs::<P>().saturating_sub(1);
    if last == 0 {
        0.0
    } else {
        (f64::from(program) / last as f64).clamp(0.0, 1.0)
    }
}

/// Returns the name of `program`, or `None` past the list.
pub(super) fn program_name<P: Plugin>(program: u32) -> Option<&'static str> {
    let factory = P::PRESETS.factory();
    Some(factory.get(usize::try_from(program).ok()?)?.name())
}

/// Fills `info` with the program parameter: a list of the programs on the
/// root unit, which a host shows as its preset menu and can't automate.
pub(super) fn fill_program<P: Plugin>(info: &mut ParameterInfo) {
    info.id = PROGRAM;
    copy_utf16("Program", &mut info.title);
    copy_utf16("Program", &mut info.shortTitle);
    copy_utf16("", &mut info.units);
    info.stepCount = int32::try_from(programs::<P>().saturating_sub(1)).unwrap_or(int32::MAX);
    info.defaultNormalizedValue = 0.0;
    info.unitId = kRootUnitId;
    info.flags = ParameterFlags_::kIsProgramChange | ParameterFlags_::kIsList;
}

impl<P: Plugin> IUnitInfoTrait for Component<P> {
    unsafe fn getUnitCount(&self) -> int32 {
        1
    }

    /// The root unit, with the program list for a plugin that has one.
    unsafe fn getUnitInfo(&self, index: int32, info: *mut UnitInfo) -> tresult {
        // SAFETY: the SDK's contract: `info` is null or valid for writing one
        // `UnitInfo` until this call returns.
        let Some(info) = (unsafe { info.as_mut() }) else {
            return kInvalidArgument;
        };
        if index != 0 {
            return kInvalidArgument;
        }
        info.id = kRootUnitId;
        info.parentUnitId = kNoParentUnitId;
        copy_utf16("Root", &mut info.name);
        info.programListId = if has_program::<P>() {
            PROGRAM as ProgramListID
        } else {
            kNoProgramListId
        };
        kResultOk
    }

    unsafe fn getProgramListCount(&self) -> int32 {
        int32::from(has_program::<P>())
    }

    unsafe fn getProgramListInfo(&self, index: int32, info: *mut ProgramListInfo) -> tresult {
        // SAFETY: the SDK's contract: `info` is null or valid for writing one
        // `ProgramListInfo` until this call returns.
        let Some(info) = (unsafe { info.as_mut() }) else {
            return kInvalidArgument;
        };
        if index != 0 || !has_program::<P>() {
            return kInvalidArgument;
        }
        info.id = PROGRAM as ProgramListID;
        copy_utf16("Factory Presets", &mut info.name);
        info.programCount = int32::try_from(programs::<P>()).unwrap_or(int32::MAX);
        kResultOk
    }

    unsafe fn getProgramName(
        &self,
        list: ProgramListID,
        program: int32,
        name: *mut String128,
    ) -> tresult {
        // SAFETY: the SDK's contract: `name` is null or valid for writing one
        // `String128` until this call returns.
        let Some(name) = (unsafe { name.as_mut() }) else {
            return kInvalidArgument;
        };
        let found = u32::try_from(program)
            .ok()
            .filter(|_| has_program::<P>() && list == PROGRAM as ProgramListID)
            .and_then(program_name::<P>);
        match found {
            Some(found) => {
                copy_utf16(found, name);
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn getProgramInfo(
        &self,
        _list: ProgramListID,
        _program: int32,
        _attribute: CString,
        _value: *mut String128,
    ) -> tresult {
        kResultFalse
    }

    unsafe fn hasProgramPitchNames(&self, _list: ProgramListID, _program: int32) -> tresult {
        kResultFalse
    }

    unsafe fn getProgramPitchName(
        &self,
        _list: ProgramListID,
        _program: int32,
        _pitch: int16,
        _name: *mut String128,
    ) -> tresult {
        kResultFalse
    }

    unsafe fn getSelectedUnit(&self) -> UnitID {
        kRootUnitId
    }

    unsafe fn selectUnit(&self, unit: UnitID) -> tresult {
        if unit == kRootUnitId {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    /// The root unit for each event input, which a host routes MIDI Program
    /// Change through to the program parameter, but only for a plugin whose
    /// presets [`routes_program_change`] allows.
    unsafe fn getUnitByBus(
        &self,
        media: MediaType,
        direction: BusDirection,
        bus: int32,
        _channel: int32,
        unit: *mut UnitID,
    ) -> tresult {
        // SAFETY: the SDK's contract: `unit` is null or valid for writing one
        // `UnitID` until this call returns.
        let Some(unit) = (unsafe { unit.as_mut() }) else {
            return kInvalidArgument;
        };
        let routed = media == MediaTypes_::kEvent as MediaType
            && direction == BusDirections_::kInput as BusDirection
            && (0..int32::from(P::INFO.midi_groups)).contains(&bus)
            && routes_program_change::<P>();
        if routed {
            *unit = kRootUnitId;
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn setUnitProgramData(
        &self,
        _list: int32,
        _program: int32,
        _data: *mut IBStream,
    ) -> tresult {
        kResultFalse
    }
}
