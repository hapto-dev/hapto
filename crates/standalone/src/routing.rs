//! Which of the computer's MIDI devices the app opens.
//!
//! The author's code sets a filter for the outputs before the app runs.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use hapto_midi_devices::Device;

/// A filter, which returns whether the app opens a device.
pub(crate) type Filter = Arc<dyn Fn(&Device) -> bool + Send + Sync>;

/// Returns the devices to open and close in one direction after the list
/// changes.
///
/// `listed` pairs each listed device with whether the filter passes it. A
/// device opens if it passes and isn't in `open`, and an open one closes if
/// it no longer passes or isn't listed.
#[cfg_attr(
    all(not(windows), not(test)),
    expect(dead_code, reason = "the app that applies it runs on Windows alone")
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
