//! The orchestral articulations that the plugin plays, which a host reads
//! through `NoteOnOrchestralArticulation::IInfo` for each channel of each
//! group's event bus, and the note-on attribute types that carry them.
//!
//! `getVariationsInfo` returns what the engine last read of the plugin's
//! `articulations`, where its profiles let them list, as
//! [`Plugin::profiles`](crate::Plugin::profiles) says, or `kResultFalse` for
//! a channel that lists none, or only one in one variation. A change of what a
//! host sees reaches it as a restart at the next tick.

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
            // The SDK also allows a table of zeros here, but Cubase 16.0.10
            // crashes on one, as `shown` says.
            let Some(articulations) = shown
                .flatten()
                .filter(|articulations| *articulations != Articulations::NONE)
            else {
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
///
/// A single articulation in a single variation counts as none, because Cubase
/// 16.0.10 crashes on it. It builds an Expression Map from each instrument
/// track's table, gets none for fewer than two variations in all, and uses it
/// anyway.
pub(super) fn shown(told: Told<'_>, group: Group, channel: Channel) -> Option<Articulations> {
    let played = told.played(group, channel)?;
    let shows = told.lists(Item::Articulations, group, channel) && variations(played) >= 2;
    Some(if shows { played } else { Articulations::NONE })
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

/// Returns how many variations `articulations` holds, over every subclass of
/// every classification.
fn variations(articulations: Articulations) -> u32 {
    played(articulations)
        .flat_map(|classification| articulations.subclasses(classification))
        .map(u32::from)
        .sum()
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
/// that carries `classification` into `info`.
///
/// It comes once, with its note's note-on, and sets the note's articulation
/// outright, so it is one-shot and absolute. Its value is the attribute's 16
/// bits of data, which an integer note expression carries as they are. A
/// note expression's value from 0 to 1 carries them in 65,535 steps, so
/// each step is one value of the data.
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
    info.valueDesc.stepCount = int32::from(u16::MAX);
    info.associatedParameterId = 0;
    info.flags =
        (NoteExpressionTypeFlags_::kIsOneShot | NoteExpressionTypeFlags_::kIsAbsolute) as int32;
}

/// Returns the name that the Orchestral Articulation Profile gives
/// `classification`. The profile names the six custom ones together, as
/// custom, library specific or device specific sounds, and numbers them 11
/// to 16, so their titles are Hapto's own, with that number.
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
        0x1A => "Custom 1 (classification 11)",
        0x1B => "Custom 2 (classification 12)",
        0x1C => "Custom 3 (classification 13)",
        0x1D => "Custom 4 (classification 14)",
        0x1E => "Custom 5 (classification 15)",
        _ => "Custom 6 (classification 16)",
    }
}
