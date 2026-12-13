//! Which of the computer's MIDI devices the app opens.
//!
//! The author's code sets a filter for each direction before the app runs.

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use hapto_midi_devices::Device;

/// A filter, which returns whether the app opens a device.
pub(crate) type Filter = Arc<dyn Fn(&Device) -> bool + Send + Sync>;

/// The filters that say which devices the app opens, one for each
/// direction.
///
/// The app asks a filter of each device that the system lists, now or
/// later.
#[derive(Clone)]
pub(crate) struct Filters {
    pub(crate) inputs: Filter,
    pub(crate) outputs: Filter,
}

impl Default for Filters {
    /// Every input and no output.
    fn default() -> Filters {
        Filters {
            inputs: Arc::new(|_| true),
            outputs: Arc::new(|_| false),
        }
    }
}

impl fmt::Debug for Filters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Filters").finish_non_exhaustive()
    }
}

/// The filter of MIDI-CI's outputs, which returns whether the app opens an
/// output that pairs with an open input and sends MIDI-CI's replies to it,
/// for a plugin that replies to MIDI-CI.
///
/// The app calls it with the output that pairs with each open input, now or
/// later.
pub(crate) struct MidiCiOutputs(pub(crate) Filter);

impl Default for MidiCiOutputs {
    /// Every output.
    fn default() -> MidiCiOutputs {
        MidiCiOutputs(Arc::new(|_| true))
    }
}

impl fmt::Debug for MidiCiOutputs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("MidiCiOutputs").finish_non_exhaustive()
    }
}

/// Returns the devices to open and close in one direction after the list
/// changes.
///
/// `listed` pairs each listed device with whether the filter passes it. A
/// device opens if it passes and isn't in `open`, and an open one closes if
/// it no longer passes or isn't listed.
#[cfg_attr(
    not(any(hapto_app, test)),
    expect(
        dead_code,
        reason = "the app that applies it isn't built on this system"
    )
)]
pub(crate) fn plan<K: PartialEq + Clone>(listed: &[(K, bool)], open: &[K]) -> (Vec<K>, Vec<K>) {
    let to_open = listed
        .iter()
        .filter(|(key, passes)| *passes && !open.contains(key))
        .map(|(key, _)| key.clone())
        .collect();
    let to_close = open
        .iter()
        .filter(|key| {
            !listed
                .iter()
                .any(|(listed, passes)| listed == *key && *passes)
        })
        .cloned()
        .collect();
    (to_open, to_close)
}
