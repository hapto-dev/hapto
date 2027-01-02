//! The Default Drum Note Map Profile: the drum sound on each note, the sets
//! of sounds that mute each other, and the details that say which notes have
//! a sound.
//!
//! The profile is on one channel. A device offers it at
//! [`level::MINIMUM`] when it meets the profile's minimum requirements, or at
//! [`level::PARTIAL`], and level [`level::HIGHEST`] is the same as the
//! minimum. The profile defines no Profile Specific Data.
//!
//! The profile's Table 10 gives the details reply's length as 20 in its length
//! field and as 11 in the row below, and its Table 11 defines 10 bytes.
//! [`Details::to_bytes`] writes the 10 bytes that Table 11 defines, and
//! [`Details::read`] reads a reply of any of the three lengths.

use core::ops::BitOr;

use super::{DataError, Fields, emit_bitmap, fill};
use crate::{ProfileId, level};

/// The Default Drum Note Map Profile, at the level that meets its minimum
/// requirements.
pub const ID: ProfileId = ProfileId::standard(0x20, 0x03, 0x01, level::MINIMUM);

/// The details target whose reply is [`Details`].
///
/// The profile puts its details at target 0x01, which MIDI-CI keeps for
/// registered data, as [`profiles`](super) explains. A device also sends the
/// reply without an inquiry, as a notification, when the notes that have a
/// sound change, such as after a program change. This crate's responder does
/// so at its tick.
pub const DETAILS: u8 = 0x01;

/// The lowest note that the map names.
pub const FIRST: u8 = 27;

/// The highest note that the map names.
pub const LAST: u8 = 88;

/// The sets of sounds that mute each other, by note, which are the profile's
/// mutually exclusive sets 1 to 7.
///
/// A sound that starts mutes the others of its set, as a closed hi-hat mutes
/// an open one.
pub const EXCLUSIVE: [&[u8]; 7] = [
    &[42, 44, 46],
    &[71, 72],
    &[73, 74],
    &[78, 79],
    &[80, 81],
    &[86, 87],
    &[29, 30],
];

/// The name of each note's sound, from [`FIRST`] to [`LAST`] (the Default Drum
/// Note Map Profile's Table 5).
///
/// A device may play any sound that fills the role that the name gives.
pub const NAMES: [&str; 62] = [
    "High Q",
    "Slap",
    "Scratch Push",
    "Scratch Pull",
    "Sticks",
    "Square Click",
    "Metronome Click",
    "Metronome Bell",
    "Acoustic Bass Drum",
    "Bass Drum 1",
    "Side Stick",
    "Acoustic Snare",
    "Hand Clap",
    "Electric Snare",
    "Low Floor Tom",
    "Closed Hi-hat",
    "High Floor Tom",
    "Pedal Hi-hat",
    "Low Tom",
    "Open Hi-hat",
    "Low-Mid Tom",
    "High Mid Tom",
    "Crash Cymbal 1",
    "High Tom",
    "Ride Cymbal 1",
    "Chinese Cymbal",
    "Ride Bell",
    "Tambourine",
    "Splash Cymbal",
    "Cowbell",
    "Crash Cymbal 2",
    "Vibra-slap",
    "Ride Cymbal 2",
    "High Bongo",
    "Low Bongo",
    "Mute High Conga",
    "Open High Conga",
    "Low Conga",
    "High Timbale",
    "Low Timbale",
    "High Agogo",
    "Low Agogo",
    "Cabasa",
    "Maracas",
    "Short Whistle",
    "Long Whistle",
    "Short Guiro",
    "Long Guiro",
    "Claves",
    "High Wood Block",
    "Low Wood Block",
    "Mute Cuica",
    "Open Cuica",
    "Mute Triangle",
    "Open Triangle",
    "Shaker",
    "Jingle Bell",
    "Bell Tree",
    "Castanets",
    "Mute Surdo",
    "Open Surdo",
    "Applause",
];

/// The pan position that the profile recommends for each note's sound, from
/// [`FIRST`] to [`LAST`], in percent from the centre, negative to the left
/// (the Default Drum Note Map Profile's Table 5).
pub const PANS: [i8; 62] = [
    -23, -23, -16, -16, 0, -16, 0, 0, 0, 0, 0, 0, -16, 0, -47, 32, -28, 32, -9, 32, 10, 29, 32, 48,
    -31, -31, -31, 16, -16, 32, -31, -55, -31, 56, 56, -39, -39, -39, 32, 32, -55, -55, -55, -63,
    56, 56, 48, 48, 32, 56, 56, -31, -31, -63, -63, 48, 56, 60, -47, -31, -31, 0,
];

/// The optional features of the profile that a receiver supports, the first
/// byte of [`Details`] (the Default Drum Note Map Profile's Table 11).
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::drum_map::Features;
///
/// let both = Features::PER_NOTE_CONTROLLERS | Features::KEY_BASED_SYSEX;
/// assert!(both.contains(Features::KEY_BASED_SYSEX));
/// assert_eq!(both.bits(), 0x03);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Features(u8);

impl Features {
    /// No optional feature.
    pub const NONE: Features = Features(0);
    /// MIDI 2.0's registered per-note controllers (bit 0).
    pub const PER_NOTE_CONTROLLERS: Features = Features(0x01);
    /// MIDI 1.0's Key-Based Instrument Controllers, a Universal SysEx (bit 1).
    pub const KEY_BASED_SYSEX: Features = Features(0x02);

    /// Returns the features that a byte names, keeping its reserved bits, or
    /// `None` if its top bit is set.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Features> {
        if bits > 0x7F {
            None
        } else {
            Some(Features(bits))
        }
    }

    /// Returns the features as the reply's byte.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns whether every feature of `other` is in `self`.
    #[must_use]
    pub const fn contains(self, other: Features) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Features {
    type Output = Features;

    fn bitor(self, other: Features) -> Features {
        Features(self.0 | other.0)
    }
}

/// The notes from [`FIRST`] to [`LAST`] that have their default sound now,
/// bytes 2 to 10 of [`Details`].
///
/// Bit 0 is note 27 and bit 61 is note 88, seven to a byte. The profile
/// reserves bit 62.
///
/// # Examples
///
/// A kit with a kick, a snare and three hi-hats:
///
/// ```
/// use hapto_ci::profiles::drum_map::Sounds;
///
/// const KIT: Sounds = Sounds::NONE.with(36).with(38).with(42).with(44).with(46);
/// assert!(KIT.contains(42));
/// assert!(!KIT.contains(40));
/// assert_eq!(KIT.notes().collect::<Vec<_>>(), [36, 38, 42, 44, 46]);
/// // A kit loaded from a file may name a note that the map doesn't.
/// assert_eq!(KIT.checked_with(100), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Sounds(u64);

impl Sounds {
    /// No sound.
    pub const NONE: Sounds = Sounds(0);
    /// A sound on every note of the map.
    pub const ALL: Sounds = Sounds((1 << 62) - 1);

    /// Returns these sounds and the sound on `note`.
    ///
    /// # Panics
    ///
    /// If `note` is outside [`FIRST`] to [`LAST`]. In a `const`, the panic is
    /// a compile error.
    #[must_use]
    pub const fn with(self, note: u8) -> Sounds {
        assert!(
            Sounds::bit(note).is_some(),
            "the drum map's notes are 27 to 88"
        );
        match self.checked_with(note) {
            Some(sounds) => sounds,
            None => self,
        }
    }

    /// Returns these sounds and the sound on `note`, as
    /// [`with`](Sounds::with) does, or `None` if `note` is outside [`FIRST`]
    /// to [`LAST`].
    #[must_use]
    pub const fn checked_with(self, note: u8) -> Option<Sounds> {
        match Sounds::bit(note) {
            Some(bit) => Some(Sounds(self.0 | bit)),
            None => None,
        }
    }

    /// Returns whether `note` has a sound, which a note outside [`FIRST`] to
    /// [`LAST`] doesn't.
    #[must_use]
    pub const fn contains(self, note: u8) -> bool {
        match Sounds::bit(note) {
            Some(bit) => self.0 & bit != 0,
            None => false,
        }
    }

    /// Returns the notes that have a sound, from the lowest.
    pub fn notes(self) -> impl Iterator<Item = u8> {
        (FIRST..=LAST).filter(move |&note| self.contains(note))
    }

    /// Returns the sounds that nine bytes' bitmaps carry, as
    /// [`bits`](Sounds::bits) gives them, keeping the reserved bit, or `None`
    /// if bit 63, which no byte carries, is set.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Option<Sounds> {
        if bits >> 63 != 0 {
            None
        } else {
            Some(Sounds(bits))
        }
    }

    /// Returns the sounds as one number, with note 27 lowest.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Returns the bit of `note`, or `None` outside the map.
    const fn bit(note: u8) -> Option<u64> {
        match note.checked_sub(FIRST) {
            Some(offset) if note <= LAST => Some(1 << offset),
            _ => None,
        }
    }
}

/// A receiver's reply to details target [`DETAILS`]: its optional features,
/// and the notes that have a sound (the profile's Table 11).
///
/// # Examples
///
/// A drum machine writes that it plays the kick, the snare and the hi-hats, and
/// a DAW reads the reply to name the notes in its drum editor:
///
/// ```
/// use hapto_ci::profiles::drum_map::{Details, FIRST, Features, NAMES, Sounds};
///
/// let details = Details {
///     features: Features::PER_NOTE_CONTROLLERS,
///     sounds: Sounds::NONE.with(36).with(38).with(42).with(44).with(46),
/// };
/// let data = details.to_bytes();
///
/// let read = Details::read(&data)?;
/// let names: Vec<&str> = read.sounds.notes().map(|note| NAMES[usize::from(note - FIRST)]).collect();
/// assert_eq!(names, ["Bass Drum 1", "Acoustic Snare", "Closed Hi-hat", "Pedal Hi-hat", "Open Hi-hat"]);
/// # Ok::<(), hapto_ci::profiles::DataError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Details {
    /// The optional features that it supports.
    pub features: Features,
    /// The notes that have a sound now.
    pub sounds: Sounds,
}

impl Details {
    /// The length of the reply that the profile's Table 11 defines.
    pub const LEN: usize = 10;

    /// Reads the reply from the first [`Details::LEN`] bytes of a details
    /// reply's data.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when there are fewer than [`Details::LEN`] bytes.
    pub fn read(data: &[u8]) -> Result<Details, DataError> {
        let mut fields = Fields::new(data)?;
        Ok(Details {
            features: Features(fields.byte()?),
            sounds: Sounds(fields.bitmap(9)?),
        })
    }

    /// Returns the reply's bytes, the [`Details::LEN`] that the profile's
    /// Table 11 defines.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; Details::LEN] {
        fill(|sink| {
            sink.put(self.features.0);
            emit_bitmap(sink, self.sounds.0, 9);
        })
    }
}
