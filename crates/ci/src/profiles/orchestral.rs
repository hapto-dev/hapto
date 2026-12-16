//! The Note-On Orchestral Articulation Profile: the optional features and the
//! articulations that a receiver plays, as its details declare them.
//!
//! The profile is on one channel at level 1, and defines no Profile Specific
//! Data. It reserves levels 0x02 to 0x7F, 0x7F among them, though the common
//! rules for profiles use 0x7F in Set Profile On for the highest level that a
//! device supports. So a Set Profile On at [`level::HIGHEST`] requests level
//! 1.
//!
//! A note-on names an articulation by its classification, which is its
//! attribute type from 0x10 to 0x1F, its subclass, 0x0 to 0xF, and a
//! variation. The details count the variations of each subclass, one row of
//! 16 for each classification, as `hapto_midi::Articulations::subclasses`
//! gives them. [`Details`] carries the eight classifications that the profile
//! names, 0x10 to 0x17, and [`Custom`] the six that it leaves to a
//! manufacturer or a library, 0x1A to 0x1F.

use core::ops::BitOr;

use super::{DataError, Fields, emit_bitmap, to_array};
use crate::write::bytes;
use crate::{ProfileId, WriteError, level};

/// The Note-On Orchestral Articulation Profile, at level 1.
pub const ID: ProfileId = ProfileId::standard(0x21, 0x01, 0x01, level::MINIMUM);

/// The details target whose reply is [`Details`].
///
/// The profile puts its details at target 0x01, which MIDI-CI keeps for
/// registered data, as [`profiles`](super) explains.
pub const DETAILS: u8 = 0x01;

/// The details target whose reply is [`Custom`], which a receiver replies to
/// when its [`Details`] have [`Features::CUSTOM_SOUNDS`].
pub const CUSTOM: u8 = 0x40;

/// The optional features of the profile that a receiver supports, the first
/// two bytes of [`Details`] (the profile's Table 21).
///
/// The two bytes are one bitmap of 14 bits, with bits 0 to 6 in the first.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::orchestral::Features;
///
/// let strings = Features::MUTE_TYPE | Features::MUTE_AMOUNT | Features::PLAYING_POSITION;
/// assert!(strings.contains(Features::MUTE_AMOUNT));
/// assert!(!strings.contains(Features::CUSTOM_SOUNDS));
/// assert_eq!(strings.bits(), 0b111);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Features(u16);

impl Features {
    /// No optional feature.
    pub const NONE: Features = Features(0);
    /// The orchestral mute's type (registered controller 0x20 0x22).
    pub const MUTE_TYPE: Features = Features(1 << 0);
    /// The orchestral mute's amount (registered controller 0x20 0x23).
    pub const MUTE_AMOUNT: Features = Features(1 << 1);
    /// The playing position (registered per-note controller 0x0C).
    pub const PLAYING_POSITION: Features = Features(1 << 2);
    /// Note Off's velocity as the release time.
    pub const NOTE_OFF_VELOCITY: Features = Features(1 << 3);
    /// A reply to details target [`CUSTOM`], which counts the variations of
    /// the custom classifications.
    pub const CUSTOM_SOUNDS: Features = Features(1 << 4);

    /// Returns the features that the two bytes carry, as
    /// [`bits`](Features::bits) gives them, keeping the reserved bits, or
    /// `None` if a bit past the fourteenth is set.
    #[must_use]
    pub const fn from_bits(bits: u16) -> Option<Features> {
        if bits >> 14 != 0 {
            None
        } else {
            Some(Features(bits))
        }
    }

    /// Returns the features as one number, with the first byte's seven bits
    /// lowest.
    #[must_use]
    pub const fn bits(self) -> u16 {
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

/// A receiver's reply to details target [`DETAILS`]: its optional features, and
/// the variations of each subclass of the classifications that the profile
/// names (the profile's Tables 21 to 23).
///
/// # Examples
///
/// A string library with sustains in two variations and a spiccato writes its
/// reply, and a DAW reads it to list the articulations that it can send:
///
/// ```
/// use hapto_ci::profiles::orchestral::{Details, Features};
///
/// let mut details = Details::default();
/// details.features = Features::NOTE_OFF_VELOCITY;
/// // Classification 0x10, the core sounds, subclass 0x0.
/// details.variations[0][0x0] = 2;
/// // Classification 0x11, the shorts, subclass 0x5.
/// details.variations[1][0x5] = 1;
/// let data = details.to_bytes()?;
///
/// let read = Details::read(&data)?;
/// let mut listed = Vec::new();
/// for (offset, row) in (0x10..).zip(read.variations) {
///     for (subclass, &count) in (0..).zip(&row) {
///         if count > 0 {
///             listed.push((offset, subclass, count));
///         }
///     }
/// }
/// assert_eq!(listed, [(0x10, 0x0, 2), (0x11, 0x5, 1)]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Details {
    /// The optional features that it supports.
    pub features: Features,
    /// The number of variations, 0 to 16, of each subclass, from 0x0, of
    /// each classification, from 0x10 to 0x17.
    ///
    /// A subclass with none is a sound that the receiver doesn't play.
    pub variations: [[u8; 16]; 8],
}

impl Details {
    /// The length of the reply that [`Details::to_bytes`] writes.
    pub const LEN: usize = 130;

    /// Reads the reply from the first [`Details::LEN`] bytes of a details
    /// reply's data.
    ///
    /// The profile may add classifications 0x18 and 0x19 to a later reply
    /// (its note below Table 22), so a longer reply is valid, and a reader
    /// that compares its length with [`Details::LEN`] fails one.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when there are fewer than [`Details::LEN`] bytes.
    pub fn read(data: &[u8]) -> Result<Details, DataError> {
        let mut fields = Fields::new(data)?;
        // The bitmap's two bytes hold 14 bits.
        let features = Features(fields.bitmap(2)? as u16);
        let mut variations = [[0; 16]; 8];
        for row in &mut variations {
            *row = fields.array()?;
        }
        Ok(Details {
            features,
            variations,
        })
    }

    /// Returns the reply's bytes.
    ///
    /// # Errors
    ///
    /// [`WriteError::NotSevenBit`] when a number of variations is past 127.
    /// The profile allows 0 to 16, but the wire can carry more.
    pub fn to_bytes(&self) -> Result<[u8; Details::LEN], WriteError> {
        to_array(|sink| {
            emit_bitmap(sink, u64::from(self.features.0), 2);
            for row in &self.variations {
                bytes(sink, row);
            }
        })
    }
}

/// A receiver's reply to details target [`CUSTOM`]: the variations of each
/// subclass of the classifications that the profile leaves to a manufacturer
/// or a library (the profile's Tables 24 and 25).
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::orchestral::Custom;
///
/// // A library's own sound in classification 0x1A, subclass 0xF, in 16
/// // variations.
/// let mut custom = Custom::default();
/// custom.variations[0][0xF] = 16;
/// let data = custom.to_bytes()?;
/// assert_eq!(data[0xF], 16);
/// // A DAW that reads the reply finds the sound's 16 variations.
/// let read = Custom::read(&data)?;
/// assert_eq!(read.variations[0][0xF], 16);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Custom {
    /// The number of variations, 0 to 16, of each subclass, from 0x0, of
    /// each classification, from 0x1A to 0x1F.
    pub variations: [[u8; 16]; 6],
}

impl Custom {
    /// The length of the reply.
    pub const LEN: usize = 96;

    /// Reads the reply from a details reply's data.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when there are fewer than [`Custom::LEN`] bytes.
    pub fn read(data: &[u8]) -> Result<Custom, DataError> {
        let mut fields = Fields::new(data)?;
        let mut variations = [[0; 16]; 6];
        for row in &mut variations {
            *row = fields.array()?;
        }
        Ok(Custom { variations })
    }

    /// Returns the reply's bytes.
    ///
    /// # Errors
    ///
    /// [`WriteError::NotSevenBit`] when a number of variations is past 127.
    pub fn to_bytes(&self) -> Result<[u8; Custom::LEN], WriteError> {
        to_array(|sink| {
            for row in &self.variations {
                bytes(sink, row);
            }
        })
    }
}
