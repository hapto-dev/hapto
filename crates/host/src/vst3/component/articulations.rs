//! The orchestral articulations that the plugin plays, which a host reads
//! through `NoteOnOrchestralArticulation::IInfo` for each channel of each
//! group's event bus.
//!
//! `getVariationsInfo` returns what the engine last read of the plugin's
//! `articulations`, and a change reaches the host as a restart at the next
//! tick.

use ::vst3::Steinberg::Vst::NoteOnOrchestralArticulation::{
    ClassificationVariations, IInfoTrait, Variations,
};
use ::vst3::Steinberg::{
    int16, int32, kInternalError, kInvalidArgument, kNotInitialized, kResultFalse, kResultOk,
    tresult,
};
use hapto_midi::{Articulations, Classification};

use super::Component;
use super::expression::event_channel;
use crate::Plugin;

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
            let Some(articulations) = engine.articulations(group, channel) else {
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
