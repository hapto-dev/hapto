//! The MIDI Polyphonic Expression (MPE) Profile: the optional features that a
//! receiver supports, and its channel response as Profile Specific Data.
//!
//! The profile is on several channels, a manager channel and the member
//! channels above it, at level 1. An initiator asks how many channels a
//! receiver has with details target [`CHANNELS`](super::CHANNELS), which
//! [`Channels`](super::Channels) reads, and names the channels that it wants
//! in Set Profile On.

use core::ops::BitOr;

use super::{DataError, Fields, fill};
use crate::{ProfileId, level};

/// The MPE Profile, at level 1.
pub const ID: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, level::MINIMUM);

/// The details target whose reply is [`Details`].
///
/// The profiles' common rules keep targets 0x00 to 0x3F for the targets that
/// they define, and this profile uses 0x01 for its own.
pub const DETAILS: u8 = 0x01;

/// The optional features of the profile that a receiver supports, the first
/// byte of [`Details`] (the profile's Table 8).
///
/// A bit that the profile reserves is kept, so a reply that carries one writes
/// it back.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::mpe::Features;
///
/// assert!(Features::RESPONSE_NOTIFICATION.contains(Features::RESPONSE_NOTIFICATION));
/// assert_eq!(Features::from_bits(0x01), Some(Features::RESPONSE_NOTIFICATION));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Features(u8);

impl Features {
    /// No optional feature.
    pub const NONE: Features = Features(0);
    /// The [`Response`] notification (bit 0).
    pub const RESPONSE_NOTIFICATION: Features = Features(0x01);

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

/// How a receiver supports one of MPE's expressions, a byte of [`Details`]
/// (the profile's Table 8).
///
/// A value that the profile reserves is kept, so a reply that carries one
/// writes it back.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::mpe::Support;
///
/// assert_eq!(Support::from_byte(0x02), Some(Support::BIPOLAR));
/// assert_eq!(Support::BIPOLAR.to_byte(), 0x02);
/// assert_eq!(Support::from_byte(0x80), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Support(u8);

impl Support {
    /// None (`0x00`).
    pub const NONE: Support = Support(0x00);
    /// The expression's default message, pitch bend, channel pressure or CC
    /// 74 (`0x01`).
    pub const DEFAULT: Support = Support(0x01);
    /// The bipolar registered controller too, 0x20 0x20 for pressure and 0x20
    /// 0x21 for the third dimension, which a sender may send in place of the
    /// default message (`0x02`). Pitch bend has none.
    pub const BIPOLAR: Support = Support(0x02);

    /// Returns the support that a byte names, keeping a value that the profile
    /// reserves, or `None` if its top bit is set.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Support> {
        if byte > 0x7F {
            None
        } else {
            Some(Support(byte))
        }
    }

    /// Returns the support as the reply's byte.
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        self.0
    }
}

/// A receiver's reply to details target [`DETAILS`]: its optional features,
/// and how it supports each of MPE's three expressions (the profile's Table
/// 8).
///
/// # Examples
///
/// A synth that responds to every expression, and to the bipolar pressure
/// controller, replies to an inquiry for its details:
///
/// ```
/// use hapto_ci::profiles::mpe::{self, Details, Features, Support};
/// use hapto_ci::Body;
///
/// let details = Details {
///     features: Features::RESPONSE_NOTIFICATION,
///     pitch_bend: Support::DEFAULT,
///     pressure: Support::BIPOLAR,
///     third_dimension: Support::DEFAULT,
/// };
/// let data = details.to_bytes();
/// assert_eq!(data, [0x01, 0x01, 0x02, 0x01]);
/// let reply = Body::DetailsReply { profile: mpe::ID, target: mpe::DETAILS, data: &data };
/// # let _ = reply;
/// assert_eq!(Details::read(&data)?, details);
/// # Ok::<(), hapto_ci::profiles::DataError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Details {
    /// The optional features that it supports.
    pub features: Features,
    /// Pitch bend, [`Support::NONE`] or [`Support::DEFAULT`].
    pub pitch_bend: Support,
    /// Pressure.
    pub pressure: Support,
    /// The third dimension of control, such as a finger's movement along a
    /// key.
    pub third_dimension: Support,
}

impl Details {
    /// The length of the reply.
    pub const LEN: usize = 4;

    /// Reads the reply from a details reply's data.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when there are fewer than [`Details::LEN`] bytes.
    pub fn read(data: &[u8]) -> Result<Details, DataError> {
        let mut fields = Fields::new(data)?;
        let [features, pitch_bend, pressure, third_dimension] = fields.array()?;
        Ok(Details {
            features: Features(features),
            pitch_bend: Support(pitch_bend),
            pressure: Support(pressure),
            third_dimension: Support(third_dimension),
        })
    }

    /// Returns the reply's bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; Details::LEN] {
        fill(|sink| {
            sink.put(self.features.0);
            sink.put(self.pitch_bend.0);
            sink.put(self.pressure.0);
            sink.put(self.third_dimension.0);
        })
    }
}

/// The MPE Profile's Profile Specific Data, which a receiver sends to tell a
/// sender that its channels' response changed (the profile's Table 5).
///
/// A value that the profile reserves is kept, so data that carries one writes
/// it back.
///
/// # Examples
///
/// A synth that loads a sound for one string a channel tells the sender that
/// each channel now plays one note at a time:
///
/// ```
/// use hapto_ci::profiles::mpe::{self, Response};
/// use hapto_ci::Body;
///
/// let data = Response::MONOPHONIC.to_bytes();
/// let notification = Body::ProfileData { profile: mpe::ID, data: &data };
/// # let _ = notification;
/// assert_eq!(Response::read(&data)?, Response::MONOPHONIC);
/// # Ok::<(), hapto_ci::profiles::DataError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Response(u8);

impl Response {
    /// A channel plays as many notes as it can at once (`0x00`).
    pub const POLYPHONIC: Response = Response(0x00);
    /// A channel plays one note at a time, and a new note stops the one
    /// before (`0x01`).
    pub const MONOPHONIC: Response = Response(0x01);

    /// The length of the data.
    pub const LEN: usize = 1;

    /// Reads the response from Profile Specific Data.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when the data is empty.
    pub fn read(data: &[u8]) -> Result<Response, DataError> {
        Ok(Response(Fields::new(data)?.byte()?))
    }

    /// Returns the data's bytes.
    #[must_use]
    pub const fn to_bytes(self) -> [u8; Response::LEN] {
        [self.0]
    }
}
