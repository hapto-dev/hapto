//! The Drawbar Organ Profile: the optional features that an organ supports, as
//! its details declare them.
//!
//! The profile is on one channel. A device offers it at [`level::MINIMUM`]
//! when it meets the profile's minimum requirements, at [`LEVEL_EXTENDED`]
//! when it also has some of the optional features, or at [`level::PARTIAL`],
//! and level [`level::HIGHEST`] is the same as [`LEVEL_EXTENDED`]. The profile
//! defines no Profile Specific Data.

use core::ops::BitOr;

use super::{DataError, Fields};
use crate::{ProfileId, level};

/// The Drawbar Organ Profile, at the level that meets its minimum
/// requirements.
pub const ID: ProfileId = ProfileId::standard(0x20, 0x01, 0x01, level::MINIMUM);

/// The level of an organ that also has some of the profile's optional
/// features.
pub const LEVEL_EXTENDED: u8 = 0x02;

/// The details target whose reply is [`Details`].
///
/// The profile puts its details at target 0x01, which MIDI-CI keeps for
/// registered data, as [`profiles`](super) explains.
pub const DETAILS: u8 = 0x01;

/// The optional features of the profile that an organ supports (the
/// profile's Table 5).
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::drawbar_organ::Features;
///
/// let tonewheel = Features::VIBRATO_CHORUS | Features::PERCUSSION | Features::KEY_CLICK;
/// assert!(tonewheel.contains(Features::PERCUSSION));
/// assert_eq!(tonewheel.bits(), 0b0_1110);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Features(u8);

impl Features {
    /// No optional feature.
    pub const NONE: Features = Features(0);
    /// Bit 0, the soft pedal (CC 67), as the volume's normal and soft tab.
    pub const SOFT_PEDAL: Features = Features(0x01);
    /// Bit 1, both of the vibrato and chorus controllers, registered
    /// controllers 0x40 0x39 and 0x40 0x3A.
    pub const VIBRATO_CHORUS: Features = Features(0x02);
    /// Bit 2, all four of the percussion controllers, registered controllers
    /// 0x40 0x3B to 0x40 0x3E.
    pub const PERCUSSION: Features = Features(0x04);
    /// Bit 3, the key click's amount, registered controller 0x40 0x40.
    pub const KEY_CLICK: Features = Features(0x08);
    /// Bit 4, the amount of crosstalk, or leakage, registered controller 0x40
    /// 0x41.
    pub const CROSSTALK: Features = Features(0x10);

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

/// An organ's reply to details target [`DETAILS`]: the optional features that
/// it supports, in one byte that the profile may extend in a later revision.
///
/// # Examples
///
/// An organ writes that it takes the soft pedal and the percussion, and a
/// controller reads the reply to show its percussion tabs:
///
/// ```
/// use hapto_ci::profiles::drawbar_organ::{Details, Features};
///
/// let details = Details { features: Features::SOFT_PEDAL | Features::PERCUSSION };
/// let data = details.to_bytes();
/// assert_eq!(data, [0x05]);
///
/// let read = Details::read(&data)?;
/// let show_percussion = read.features.contains(Features::PERCUSSION);
/// assert!(show_percussion);
/// # Ok::<(), hapto_ci::profiles::DataError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Details {
    /// The optional features that it supports.
    pub features: Features,
}

impl Details {
    /// The length of the reply.
    pub const LEN: usize = 1;

    /// Reads the reply from the first byte of a details reply's data.
    ///
    /// A later revision of the profile may add bytes to the bitmap, so a
    /// longer reply is valid.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when the data is empty.
    pub fn read(data: &[u8]) -> Result<Details, DataError> {
        Ok(Details {
            features: Features(Fields::new(data)?.byte()?),
        })
    }

    /// Returns the reply's bytes.
    #[must_use]
    pub const fn to_bytes(&self) -> [u8; Details::LEN] {
        [self.features.0]
    }
}
