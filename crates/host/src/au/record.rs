//! The component's record, which `export_au!` puts in the plugin's binary,
//! and from which `cargo hapto build` writes the `AudioComponents` entry of
//! the bundle's `Info.plist`.
//!
//! The record is in the binary's `__DATA,__hapto_au` section. It is UTF-8
//! fields, each ended by a NUL: the record's format and version, the
//! component's type, subtype and manufacturer codes, the vendor, the plugin's
//! name, then each of the component's tags. `cargo hapto` reads the fields
//! in that order.

use super::type_code;
use crate::{Category, Feature, Plugin, PluginInfo};

/// The first field, which names the record's format and its version.
const FORMAT: &str = "hapto-au 1";

/// The most bytes that a record holds.
const CAPACITY: usize = 1024;

/// A record, written into an array of [`CAPACITY`] bytes.
struct Record {
    bytes: [u8; CAPACITY],
    len: usize,
}

impl Record {
    /// Returns the record of a component of type `kind` for a plugin of
    /// `info`.
    const fn of(info: &PluginInfo, kind: [u8; 4]) -> Record {
        let mut record = Record {
            bytes: [0; CAPACITY],
            len: 0,
        };
        record.push(FORMAT.as_bytes(), "the record's format holds a NUL");
        record.push(&kind, "the component's type holds a NUL");
        record.push(
            &info.au_codes.subtype,
            "the plugin's AU subtype holds a NUL, which ends a field of its Audio Units record",
        );
        record.push(
            &info.au_codes.manufacturer,
            "the plugin's AU manufacturer code holds a NUL, which ends a field of its Audio \
             Units record",
        );
        record.push(
            info.vendor.as_bytes(),
            "the plugin's vendor holds a NUL, which ends a field of its Audio Units record",
        );
        record.push(
            info.name.as_bytes(),
            "the plugin's name holds a NUL, which ends a field of its Audio Units record",
        );
        let category = match info.category {
            Category::Instrument => "Synthesizer",
            Category::Effect => "Effects",
        };
        record.push(category.as_bytes(), "a category's tag holds a NUL");
        let mut index = 0;
        while index < info.features.len() {
            if let Some(tag) = tag(info.features[index]) {
                record.push(tag.as_bytes(), "a feature's tag holds a NUL");
            }
            index += 1;
        }
        record
    }

    /// Adds `field` and the NUL that ends it, or fails with `holds_nul` if
    /// the field holds a NUL of its own.
    const fn push(&mut self, field: &[u8], holds_nul: &str) {
        assert!(
            self.len + field.len() < CAPACITY,
            "the plugin's name, vendor and features are too long for its Audio Units record"
        );
        let mut index = 0;
        while index < field.len() {
            assert!(field[index] != 0, "{}", holds_nul);
            self.bytes[self.len + index] = field[index];
            index += 1;
        }
        self.len += field.len() + 1;
    }
}

/// Returns the standard Audio Units tag of `feature`, if Apple names one. An
/// instrument's "Synthesizer" tag comes from its category.
const fn tag(feature: Feature) -> Option<&'static str> {
    match feature {
        Feature::Delay => Some("Delay"),
        Feature::Distortion => Some("Distortion"),
        Feature::Dynamics => Some("Dynamics"),
        Feature::Equalizer => Some("Equalizer"),
        Feature::Filter => Some("Filter"),
        Feature::PitchShift => Some("Pitch"),
        Feature::Reverb => Some("Reverb"),
        Feature::Spatial => Some("Imaging"),
        Feature::Drum => Some("Drums"),
        Feature::Sampler => Some("Sampler"),
        Feature::Analyzer
        | Feature::Mastering
        | Feature::Modulation
        | Feature::Restoration
        | Feature::Tools
        | Feature::Piano
        | Feature::Synthesizer => None,
    }
}

/// Returns how many bytes `P`'s record holds.
#[doc(hidden)]
pub const fn record_len<P: Plugin>() -> usize {
    Record::of(&P::INFO, type_code::<P>()).len
}

/// Returns `P`'s record, which holds `LEN` bytes, as [`record_len`] returns.
#[doc(hidden)]
pub const fn record<P: Plugin, const LEN: usize>() -> [u8; LEN] {
    let record = Record::of(&P::INFO, type_code::<P>());
    let mut bytes = [0; LEN];
    let mut index = 0;
    while index < LEN {
        bytes[index] = record.bytes[index];
        index += 1;
    }
    bytes
}

/// Returns the record of a component of type `kind` for a plugin of `info`.
#[cfg(test)]
pub(super) fn record_of(info: &PluginInfo, kind: [u8; 4]) -> Vec<u8> {
    let record = Record::of(info, kind);
    record.bytes.get(..record.len).unwrap_or_default().to_vec()
}
