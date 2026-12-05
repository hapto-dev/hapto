//! The pitch each key plays before anything bends it.

use crate::values::{Key, Pitch};

/// The pitch that each key starts from, equal temperament unless a scale of
/// its own is set.
///
/// Open: a plugin can't set one yet, because a VST3 host's tuning expression
/// of zero would move a note off it. The exporter makes VST3's tuning, which
/// is relative to the note, an absolute pitch from the key number. The MIDI
/// Tuning Standard over SysEx, and the Piano Profile's temperament, are to
/// come too.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tuning {
    pitches: [Pitch; 128],
}

impl Tuning {
    /// Returns equal temperament, A4 at 440 Hz, so each key's pitch is its
    /// number.
    pub(crate) fn equal() -> Self {
        Tuning::from_fn(Pitch::from)
    }

    /// Returns the tuning that plays `pitch(key)` at each key.
    pub(crate) fn from_fn(mut pitch: impl FnMut(Key) -> Pitch) -> Self {
        let mut key = 0_u8;
        Tuning {
            pitches: std::array::from_fn(|_| {
                let at = pitch(Key::from_wire(key));
                key = key.wrapping_add(1);
                at
            }),
        }
    }

    /// Returns the pitch that `key` starts from.
    pub(crate) fn pitch(&self, key: Key) -> Pitch {
        self.pitches
            .get(usize::from(key.wire()))
            .copied()
            .unwrap_or(Pitch::from(key))
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning::equal()
    }
}
