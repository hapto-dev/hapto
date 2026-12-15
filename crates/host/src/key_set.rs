//! [`KeySet`], the keys that are down, as a page's keyboard shows them.

use std::fmt;

use hapto_midi::Key;
use serde::{Serialize, Serializer};
use ts_rs::TS;

/// The keys that are down, of MIDI's 128.
///
/// It is `Copy` and holds no heap memory, so a processor writes one to a
/// [`LiveValue`](hapto_params::LiveValue) on the audio thread. The page gets
/// it as the list of key numbers, lowest first, which the bindings type as
/// `Array<number>`.
///
/// # Examples
///
/// The keys that a finger or a pedal holds, from the processor's
/// [`NoteTracker`](hapto_midi::NoteTracker):
///
/// ```
/// use hapto_host::KeySet;
/// use hapto_host::midi::{Key, Message, NoteOn, NoteTracker};
///
/// let mut notes = NoteTracker::new(16);
/// let middle_c = Key::C4;
/// for key in [Key::A4, middle_c] {
///     notes.handle(&Message::NoteOn(NoteOn::new(key, 1.0)), |_| {});
/// }
/// let keys: KeySet = notes.held().map(|note| note.on.key).collect();
/// assert!(keys.contains(middle_c));
/// let page = serde_json::to_value(keys);
/// assert_eq!(page.ok(), Some(serde_json::json!([60, 69])));
/// ```
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, TS)]
#[ts(as = "Vec<u8>")]
pub struct KeySet(u128);

impl KeySet {
    /// The set with no key down.
    pub const EMPTY: KeySet = KeySet(0);

    /// Puts `key` in the set, and returns whether it was out of it.
    pub fn insert(&mut self, key: Key) -> bool {
        let added = !self.contains(key);
        self.0 |= bit(key);
        added
    }

    /// Takes `key` out of the set, and returns whether it was in it.
    pub fn remove(&mut self, key: Key) -> bool {
        let removed = self.contains(key);
        self.0 &= !bit(key);
        removed
    }

    /// Returns whether `key` is in the set.
    #[must_use]
    pub fn contains(self, key: Key) -> bool {
        self.0 & bit(key) != 0
    }

    /// Returns the keys in the set, lowest first.
    pub fn iter(self) -> impl Iterator<Item = Key> {
        (0..128)
            .map(Key::from_wire)
            .filter(move |key| self.contains(*key))
    }
}

/// The one bit that stands for `key`. A key's number is below 128.
fn bit(key: Key) -> u128 {
    1 << key.wire()
}

impl FromIterator<Key> for KeySet {
    fn from_iter<I: IntoIterator<Item = Key>>(keys: I) -> Self {
        let mut set = KeySet::EMPTY;
        for key in keys {
            set.insert(key);
        }
        set
    }
}

impl fmt::Debug for KeySet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter().map(Key::wire)).finish()
    }
}

impl Serialize for KeySet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter().map(Key::wire))
    }
}
