//! The orchestral articulations that the plugin plays, which a host reads
//! through `NoteOnOrchestralArticulation::IInfo` for each channel of each
//! group's event bus, and the note-on attribute types that carry them.
//!
//! `getVariationsInfo` returns what the engine last read of the plugin's
//! `articulations`, and a change reaches the host as a restart at the next
//! tick. Once the plugin offers the Orchestral Articulation Profile, it
//! returns them only where the profile is on, and the component lists the
//! note-on attribute type of each classification that the plugin plays
//! there as a note expression, so a host has a sign that it should send it.

use ::vst3::Steinberg::Vst::NoteOnOrchestralArticulation::{
    ClassificationVariations, IInfoTrait, Variations,
};
use ::vst3::Steinberg::Vst::{
    NoteExpressionTypeIDs_, NoteExpressionTypeInfo,
    NoteExpressionTypeInfo_::NoteExpressionTypeFlags_, kRootUnitId,
};
use ::vst3::Steinberg::{
    int16, int32, kInternalError, kInvalidArgument, kNotInitialized, kResultFalse, kResultOk,
    tresult,
};
use hapto_midi::{Articulations, Channel, Classification, Group};

use super::Component;
use super::expression::event_channel;
use super::profiles::{Item, Told};
use crate::Plugin;
use crate::vst3::text::copy_utf16;

impl<P: Plugin> IInfoTrait for Component<P> {
    unsafe fn getVariationsInfo(
        &self,
        bus: int32,
        channel: int16,
        info: *mut ClassificationVariations,
    ) -> tresult {
        self.guard(kInternalError, || {
            let found = event_channel::<P>(bus, channel).filter(|_| !info.is_null());
            let Some((group, channel)) = found else {
                return kInvalidArgument;
            };
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            let shown =
                engine.with_told(|offers, played| shown(Told::new(offers, played), group, channel));
            let Some(articulations) = shown.flatten() else {
                return kResultFalse;
            };
            // SAFETY: the SDK passes a reference, so `info` is valid for
            // writing one `ClassificationVariations` until this call returns,
            // and a null one is refused above.
            unsafe { info.write(table(&articulations)) };
            kResultOk
        })
    }
}

/// Returns the articulations that `IInfo` returns on `channel` of `group`'s
/// bus: those that the plugin played there, or none where an Orchestral
/// Articulation Profile that the plugin offers keeps them off the channel.
/// Returns `None` for a group past those that the engine read.
pub(super) fn shown(told: Told<'_>, group: Group, channel: Channel) -> Option<Articulations> {
    let played = told.played(group, channel)?;
    Some(if told.lists(Item::Articulations, group, channel) {
        played
    } else {
        Articulations::NONE
    })
}

/// Returns VST3's table of `articulations`. VST3 numbers its classifications
/// from 0 for attribute type 0x10, so the reserved types, and VST3's
/// seventeenth past the profile's types, have no subclasses.
fn table(articulations: &Articulations) -> ClassificationVariations {
    let empty = Variations { variation: [0; 16] };
    let mut table = ClassificationVariations {
        classification: [empty; 17],
    };
    for (kind, row) in (0x10_u8..).zip(table.classification.iter_mut()) {
        if let Some(classification) = Classification::from_attribute_type(kind) {
            row.variation = articulations.subclasses(classification);
        }
    }
    table
}

/// Returns each classification that `articulations` plays a subclass of,
/// in the order of their attribute types.
pub(super) fn played(articulations: Articulations) -> impl Iterator<Item = Classification> {
    (0x10_u8..=0x1F)
        .filter_map(Classification::from_attribute_type)
        .filter(move |classification| articulations.subclasses(*classification) != [0; 16])
}

/// Returns VST3's note expression type for the note-on attribute type that
/// carries `classification`, from `kMidi2NoteOnOrchestralArticulationStart`
/// for attribute type 0x10.
pub(super) fn note_on_type(classification: Classification) -> u32 {
    NoteExpressionTypeIDs_::kMidi2NoteOnAttributeStart
        .saturating_add(u32::from(classification.attribute_type()))
}

/// Writes the info of the note expression for the note-on attribute type
/// that carries `classification` into `info`. It comes once, with its note's
/// note-on, and sets the note's articulation outright, so it is one-shot and
/// absolute. Its value is the attribute's data, as an integer note
/// expression carries it, so its range says nothing.
pub(super) fn describe(classification: Classification, info: &mut NoteExpressionTypeInfo) {
    let title = title(classification);
    info.typeId = note_on_type(classification);
    copy_utf16(title, &mut info.title);
    copy_utf16(title, &mut info.shortTitle);
    copy_utf16("", &mut info.units);
    info.unitId = kRootUnitId;
    info.valueDesc.defaultValue = 0.0;
    info.valueDesc.minimum = 0.0;
    info.valueDesc.maximum = 1.0;
    info.valueDesc.stepCount = 0;
    info.associatedParameterId = 0;
    info.flags =
        (NoteExpressionTypeFlags_::kIsOneShot | NoteExpressionTypeFlags_::kIsAbsolute) as int32;
}

/// Returns the name that the Orchestral Articulation Profile gives
/// `classification`. A custom one takes its number, 1 to 6.
fn title(classification: Classification) -> &'static str {
    match classification.attribute_type() {
        0x10 => "Core Sounds - Sustains and Strikes",
        0x11 => "Staccatos and Shorts",
        0x12 => "Same Note Trills/Repeats",
        0x13 => "Intervallic Trills",
        0x14 => "Additional Colors - Sustained",
        0x15 => "Pitch and Dynamic Gestures",
        0x16 => "Scales, Runs, and Arpeggios",
        0x17 => "Effects and Noises",
        0x1A => "Custom 1",
        0x1B => "Custom 2",
        0x1C => "Custom 3",
        0x1D => "Custom 4",
        0x1E => "Custom 5",
        _ => "Custom 6",
    }
}
