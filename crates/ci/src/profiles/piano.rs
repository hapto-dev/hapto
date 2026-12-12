//! The Piano Profile: a piano's details, and its velocity curve as Profile
//! Specific Data.
//!
//! The profile is on one channel. A device offers it at [`level::MINIMUM`]
//! when it meets the profile's minimum requirements, or at
//! [`level::PARTIAL`], and the profile reserves the other levels.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::ops::BitOr;

use super::{DataError, Fields, emit_bitmap, to_array};
use crate::write::{Check, Out, Sink, Slice, bits14, bytes};
use crate::{ProfileId, WriteError, level};

/// The Piano Profile, at the level that meets its minimum requirements.
pub const ID: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, level::MINIMUM);

/// The details target whose reply is [`Details`].
pub const DETAILS: u8 = 0x40;

/// The parts of a device that conform to the Piano Profile, the first byte of
/// [`Details`].
///
/// A bit that the profile reserves is kept, so a reply that carries one writes
/// it back.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::Parts;
///
/// // A digital piano with a keyboard and a sound of its own.
/// let digital = Parts::SENDER | Parts::TONE_GENERATOR;
/// assert!(digital.contains(Parts::TONE_GENERATOR));
/// assert!(!digital.contains(Parts::REPRODUCING_UNIT));
/// assert_eq!(digital.bits(), 0x03);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Parts(u8);

impl Parts {
    /// No part.
    pub const NONE: Parts = Parts(0);
    /// A sender, such as a keyboard (bit 0).
    pub const SENDER: Parts = Parts(0x01);
    /// A tone generator, which plays a piano's sound (bit 1).
    pub const TONE_GENERATOR: Parts = Parts(0x02);
    /// A reproducing unit, which plays the strings of an acoustic player
    /// piano (bit 2).
    pub const REPRODUCING_UNIT: Parts = Parts(0x04);

    /// Returns the parts that a byte names, keeping its reserved bits, or
    /// `None` if its top bit is set.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Parts> {
        if bits > 0x7F { None } else { Some(Parts(bits)) }
    }

    /// Returns the parts as the reply's byte.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns whether every part of `other` is in `self`.
    #[must_use]
    pub const fn contains(self, other: Parts) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Parts {
    type Output = Parts;

    fn bitor(self, other: Parts) -> Parts {
        Parts(self.0 | other.0)
    }
}

/// The optional features of the Piano Profile that a sender or a receiver
/// supports, as nine bytes of [`Details`] declare them.
///
/// The constants are the profile's Table 23 in order, seven bits to a byte,
/// from the first byte's bit 0. A bit that the profile reserves is kept, so a
/// reply that carries one writes it back.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::Features;
///
/// let pedals = Features::HALF_PEDAL | Features::SOSTENUTO | Features::UNA_CORDA;
/// assert!(pedals.contains(Features::SOSTENUTO));
/// assert!(!pedals.contains(Features::VOLUME));
/// // The sostenuto is bit 3 of the first byte.
/// assert_eq!(pedals.bits(), 0b1_1100);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Features(u64);

impl Features {
    /// No optional feature.
    pub const NONE: Features = Features(0);
    /// Note On's key velocity, attribute type 0x04.
    pub const KEY_VELOCITY: Features = Features(1 << 0);
    /// Note Off's velocity.
    pub const NOTE_OFF_VELOCITY: Features = Features(1 << 1);
    /// The sustain pedal (CC 64) as a continuous controller, with half pedal.
    pub const HALF_PEDAL: Features = Features(1 << 2);
    /// The sostenuto pedal (CC 66).
    pub const SOSTENUTO: Features = Features(1 << 3);
    /// The una corda pedal (CC 67).
    pub const UNA_CORDA: Features = Features(1 << 4);
    /// The una corda pedal (CC 67) as a continuous controller.
    pub const CONTINUOUS_UNA_CORDA: Features = Features(1 << 5);
    /// Volume (CC 7).
    pub const VOLUME: Features = Features(1 << 6);
    /// Expression (CC 11).
    pub const EXPRESSION: Features = Features(1 << 7);
    /// Release time (CC 72).
    pub const RELEASE_TIME: Features = Features(1 << 8);
    /// Brightness (CC 74).
    pub const BRIGHTNESS: Features = Features(1 << 9);
    /// All Sound Off (CC 120).
    pub const ALL_SOUND_OFF: Features = Features(1 << 10);
    /// Reset All Controllers (CC 121).
    pub const RESET_ALL_CONTROLLERS: Features = Features(1 << 11);
    /// All Notes Off (CC 123).
    pub const ALL_NOTES_OFF: Features = Features(1 << 12);
    /// The piano's size (registered controller 0x41 0x00).
    pub const PIANO_SIZE: Features = Features(1 << 14);
    /// The piano's type (registered controller 0x41 0x01).
    pub const PIANO_TYPE: Features = Features(1 << 15);
    /// The scale's tuning, its temperament (registered controller 0x41 0x02).
    pub const SCALE_TUNING: Features = Features(1 << 16);
    /// The scale's tonic, the temperament's key (registered controller 0x41
    /// 0x03).
    pub const SCALE_TONIC: Features = Features(1 << 17);
    /// The least velocity that sounds (registered controller 0x41 0x04).
    pub const MINIMUM_VELOCITY: Features = Features(1 << 18);
    /// The dynamic range (registered controller 0x41 0x05).
    pub const DYNAMIC_RANGE: Features = Features(1 << 19);
    /// The reverb's type (registered controller 0x41 0x06).
    pub const REVERB_TYPE: Features = Features(1 << 20);
    /// The lid's position (registered controller 0x41 0x07).
    pub const LID_POSITION: Features = Features(1 << 21);
    /// The rendering delay, as it's set (registered controller 0x41 0x08).
    pub const RENDERING_DELAY: Features = Features(1 << 22);
    /// The choice of sound generator (registered controller 0x41 0x09).
    pub const SOUND_GENERATOR: Features = Features(1 << 23);
    /// The highest note with a damper, as it's set (registered controller
    /// 0x41 0x0A).
    pub const HIGHEST_DAMPER: Features = Features(1 << 24);
    /// The sordino, or mute (registered controller 0x41 0x20).
    pub const SORDINO: Features = Features(1 << 28);
    /// Stretch tuning (registered controller 0x41 0x21).
    pub const STRETCH_TUNING: Features = Features(1 << 29);
    /// The unison's width, its detune (registered controller 0x41 0x22).
    pub const UNISON_WIDTH: Features = Features(1 << 30);
    /// The sustain pedal's noise (registered controller 0x41 0x23).
    pub const PEDAL_NOISE: Features = Features(1 << 31);
    /// The dampers' noise (registered controller 0x41 0x24).
    pub const DAMPER_NOISE: Features = Features(1 << 32);
    /// The hammers' thump (registered controller 0x41 0x25).
    pub const HAMMER_THUMP: Features = Features(1 << 33);
    /// The action's noise as a key is released (registered controller 0x41
    /// 0x26).
    pub const KEY_RELEASE_NOISE: Features = Features(1 << 34);
    /// The action's noise as a key goes down (registered controller 0x41
    /// 0x27).
    pub const KEY_DOWN_NOISE: Features = Features(1 << 35);
    /// The hammers' hardness (registered controller 0x41 0x28).
    pub const HAMMER_HARDNESS: Features = Features(1 << 36);
    /// The soundboard's resonance (registered controller 0x41 0x29).
    pub const SOUNDBOARD_RESONANCE: Features = Features(1 << 37);
    /// The sympathetic resonance of the strings (registered controller 0x41
    /// 0x2A).
    pub const STRING_RESONANCE: Features = Features(1 << 38);
    /// The choice of velocity curve offset (registered controller 0x41
    /// 0x2B).
    pub const VELOCITY_CURVE_OFFSET: Features = Features(1 << 39);
    /// A fixed velocity (registered controller 0x41 0x2C).
    pub const FIXED_VELOCITY: Features = Features(1 << 40);
    /// The reverb's send level (registered controller 0x41 0x2D).
    pub const REVERB_SEND: Features = Features(1 << 41);
    /// Each key's position (registered per-note controller 0x0D).
    pub const KEY_POSITION: Features = Features(1 << 42);
    /// Each hammer's position (registered per-note controller 0x0E).
    pub const HAMMER_POSITION: Features = Features(1 << 43);
    /// Each damper's position (registered per-note controller 0x0F).
    pub const DAMPER_POSITION: Features = Features(1 << 44);
    /// The piano's description as text (Flex Data 0x01 0x0D).
    pub const DESCRIPTION: Features = Features(1 << 49);
    /// A [`Command::Get`] of the velocity curve that prefers no number of
    /// points.
    pub const GET_CURVE: Features = Features(1 << 56);
    /// A [`Command::Get`] that prefers 9 points.
    pub const GET_9_POINTS: Features = Features(1 << 57);
    /// A [`Command::Get`] that prefers 129 points.
    pub const GET_129_POINTS: Features = Features(1 << 58);
    /// A [`Command::Get`] that prefers 1025 points.
    pub const GET_1025_POINTS: Features = Features(1 << 59);
    /// A [`Command::Set`] of 9 points.
    pub const SET_9_POINTS: Features = Features(1 << 60);
    /// A [`Command::Set`] of 129 points.
    pub const SET_129_POINTS: Features = Features(1 << 61);
    /// A [`Command::Set`] of 1025 points.
    pub const SET_1025_POINTS: Features = Features(1 << 62);

    /// Returns the features that nine bytes' bitmaps carry, as
    /// [`bits`](Features::bits) gives them, keeping the reserved bits, or
    /// `None` if bit 63, which no byte carries, is set.
    #[must_use]
    pub const fn from_bits(bits: u64) -> Option<Features> {
        if bits >> 63 != 0 {
            None
        } else {
            Some(Features(bits))
        }
    }

    /// Returns the features as one number, with the first byte's seven bits
    /// lowest.
    #[must_use]
    pub const fn bits(self) -> u64 {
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

/// What a device supports as a sender of the Piano Profile, bytes 2 to 13 of
/// [`Details`].
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::{Features, Sender};
///
/// // A keyboard with three pedals, the sustain continuous.
/// let keyboard = Sender {
///     features: Features::HALF_PEDAL | Features::SOSTENUTO | Features::UNA_CORDA,
///     ..Sender::default()
/// };
/// assert_eq!(keyboard.size, 0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Sender {
    /// The optional features that it sends.
    pub features: Features,
    /// The piano's size in millimetres, up to 14 bits, or 0 when it isn't
    /// fixed.
    pub size: u16,
    /// The highest note with a damper, when the piano fixes it, as an
    /// acoustic piano does, or 0 when it can change.
    pub highest_damper: u8,
}

/// What a device supports as a receiver of the Piano Profile, bytes 14 to 31
/// of [`Details`].
///
/// The profile gives no unit for the rendering delays. Its rendering delay
/// controller counts milliseconds.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::{Features, Receiver};
///
/// // A player piano that plays its 88 keys half a second after each message.
/// let player = Receiver {
///     features: Features::HALF_PEDAL | Features::RENDERING_DELAY,
///     size: 1800,
///     highest_damper: 88,
///     lowest_note: 21,
///     highest_note: 108,
///     min_delay: 500,
///     delay: 500,
/// };
/// assert!(player.features.contains(Features::RENDERING_DELAY));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Receiver {
    /// The optional features that it responds to.
    pub features: Features,
    /// The piano's size in millimetres, up to 14 bits, or 0 when it isn't
    /// fixed.
    pub size: u16,
    /// The highest note with a damper, when the piano fixes it, as an
    /// acoustic piano does, or 0 when it can change.
    pub highest_damper: u8,
    /// The lowest note that it plays.
    pub lowest_note: u8,
    /// The highest note that it plays.
    pub highest_note: u8,
    /// The shortest rendering delay that it can set, up to 14 bits, or 0 when
    /// it can render as fast as it can.
    pub min_delay: u16,
    /// The rendering delay that it uses now, up to 14 bits, or 0 when it
    /// renders as fast as it can.
    pub delay: u16,
}

/// A piano's reply to details target [`DETAILS`]: the parts of the device that
/// conform to the profile, and the optional features that it supports as a
/// sender and as a receiver (the Piano Profile's Table 23).
///
/// # Examples
///
/// A tone generator that plays A0 to C8 replies to an inquiry for its details:
///
/// ```
/// use hapto_ci::profiles::piano::{self, Details, Features, Parts};
/// use hapto_ci::Body;
///
/// let mut details = Details::default();
/// details.parts = Parts::TONE_GENERATOR;
/// details.receiver.features = Features::HALF_PEDAL | Features::SOSTENUTO | Features::UNA_CORDA;
/// details.receiver.lowest_note = 21;
/// details.receiver.highest_note = 108;
/// let data = details.to_bytes()?;
/// assert_eq!(data.len(), Details::LEN);
/// let reply = Body::DetailsReply { profile: piano::ID, target: piano::DETAILS, data: &data };
/// # let _ = reply;
/// assert_eq!(Details::read(&data)?, details);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Details {
    /// The parts of the device that conform to the profile.
    pub parts: Parts,
    /// What it supports as a sender.
    pub sender: Sender,
    /// What it supports as a receiver.
    pub receiver: Receiver,
}

impl Details {
    /// The length of the reply.
    pub const LEN: usize = 31;

    /// Reads the reply from a details reply's data.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when there are fewer than [`Details::LEN`] bytes.
    pub fn read(data: &[u8]) -> Result<Details, DataError> {
        let mut fields = Fields::new(data)?;
        let parts = Parts(fields.byte()?);
        let sender = Sender {
            features: Features(fields.bitmap(9)?),
            size: fields.bits14()?,
            highest_damper: fields.byte()?,
        };
        let receiver = Receiver {
            features: Features(fields.bitmap(9)?),
            size: fields.bits14()?,
            highest_damper: fields.byte()?,
            lowest_note: fields.byte()?,
            highest_note: fields.byte()?,
            min_delay: fields.bits14()?,
            delay: fields.bits14()?,
        };
        Ok(Details {
            parts,
            sender,
            receiver,
        })
    }

    /// Returns the reply's bytes.
    ///
    /// # Errors
    ///
    /// [`WriteError::NotSevenBit`] when a note is past 127, and
    /// [`WriteError::TooLong`] when a size or a delay is wider than 14 bits.
    pub fn to_bytes(&self) -> Result<[u8; Details::LEN], WriteError> {
        to_array(|sink| {
            let Details {
                parts,
                sender,
                receiver,
            } = self;
            sink.put(parts.0);
            emit_bitmap(sink, sender.features.0, 9);
            bits14(sink, sender.size);
            sink.put(sender.highest_damper);
            emit_bitmap(sink, receiver.features.0, 9);
            bits14(sink, receiver.size);
            sink.put(receiver.highest_damper);
            sink.put(receiver.lowest_note);
            sink.put(receiver.highest_note);
            bits14(sink, receiver.min_delay);
            bits14(sink, receiver.delay);
        })
    }
}

/// How many points a velocity curve has, as the profile's Table 20 numbers
/// them.
///
/// The points are equally spaced from received velocity 0x0000 to 0xFFFF,
/// so the last space is one velocity smaller than the others.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::Count;
///
/// assert_eq!(Count::Points9.points(), 9);
/// assert_eq!(Count::Points9.x(1), Some(0x2000));
/// assert_eq!(Count::Points9.x(8), Some(0xFFFF));
/// assert_eq!(Count::Points9.x(9), None);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Count {
    /// 9 points, 0x2000 apart (`0x01`).
    Points9,
    /// 129 points, 0x200 apart (`0x02`).
    Points129,
    /// 1025 points, 0x40 apart (`0x03`).
    Points1025,
}

impl Count {
    /// Returns the number of points.
    #[must_use]
    pub const fn points(self) -> usize {
        match self {
            Count::Points9 => 9,
            Count::Points129 => 129,
            Count::Points1025 => 1025,
        }
    }

    /// Returns the received velocity at point `index`, from 0, or `None` past
    /// the last point.
    #[must_use]
    pub const fn x(self, index: usize) -> Option<u16> {
        let (last, space) = match self {
            Count::Points9 => (8, 0x2000),
            Count::Points129 => (128, 0x200),
            Count::Points1025 => (1024, 0x40),
        };
        if index < last {
            // Below the last point, `index * space` is under 0x10000.
            Some(index.saturating_mul(space) as u16)
        } else if index == last {
            Some(0xFFFF)
        } else {
            None
        }
    }

    /// Returns the count of `points` points, or `None` if the profile has no
    /// such count.
    const fn of(points: usize) -> Option<Count> {
        match points {
            9 => Some(Count::Points9),
            129 => Some(Count::Points129),
            1025 => Some(Count::Points1025),
            _ => None,
        }
    }

    /// Returns the count that the wire's byte names, or `None` for a byte that
    /// the profile reserves.
    const fn from_byte(byte: u8) -> Option<Count> {
        match byte {
            0x01 => Some(Count::Points9),
            0x02 => Some(Count::Points129),
            0x03 => Some(Count::Points1025),
            _ => None,
        }
    }

    /// Returns the wire's byte.
    const fn to_byte(self) -> u8 {
        match self {
            Count::Points9 => 0x01,
            Count::Points129 => 0x02,
            Count::Points1025 => 0x03,
        }
    }
}

/// The points of a velocity curve: for each received velocity that [`Count::x`]
/// gives, the velocity that the piano plays, as 16-bit MIDI 2.0 velocities.
///
/// A curve that was read keeps its points as the wire's three bytes each, so
/// reading allocates nothing and writes back the bytes it read, and a curve to
/// write takes its points from a slice. Two curves are equal when they hold
/// the same velocities.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::{Count, Points};
///
/// // The default curve, which plays each velocity as it's received.
/// let default: Vec<u16> = (0..9).filter_map(|index| Count::Points9.x(index)).collect();
/// let points = Points::new(&default).ok_or("not 9, 129 or 1025 points")?;
/// assert_eq!(points.count(), Count::Points9);
/// assert_eq!(points.get(4), Some(0x8000));
/// assert!(Points::new(&default[..8]).is_none());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy)]
pub struct Points<'a>(Values<'a>);

/// Where a curve's points are.
#[derive(Clone, Copy)]
enum Values<'a> {
    /// Three bytes for each, as the wire carries them.
    Wire(&'a [u8]),
    /// A slice of the caller's.
    Slice(&'a [u16]),
}

impl<'a> Points<'a> {
    /// Returns the points in `values`, or `None` unless there are 9, 129 or
    /// 1025.
    #[must_use]
    pub const fn new(values: &'a [u16]) -> Option<Points<'a>> {
        match Count::of(values.len()) {
            Some(_) => Some(Points(Values::Slice(values))),
            None => None,
        }
    }

    /// Returns how many points there are.
    #[must_use]
    pub const fn count(&self) -> Count {
        let len = match self.0 {
            Values::Wire(bytes) => bytes.len() / 3,
            Values::Slice(values) => values.len(),
        };
        match Count::of(len) {
            Some(count) => count,
            // `new` and `Curve::read` make only the three counts.
            None => Count::Points9,
        }
    }

    /// Returns the velocity at point `index`, from 0, or `None` past the last
    /// point.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<u16> {
        match self.0 {
            Values::Wire(bytes) => {
                let [low, middle, high] = *bytes.as_chunks::<3>().0.get(index)?;
                // The third byte carries the top two bits, and reserves the
                // rest.
                Some(u16::from(low) | u16::from(middle) << 7 | u16::from(high & 0x03) << 14)
            }
            Values::Slice(values) => values.get(index).copied(),
        }
    }

    /// Returns the velocities in order, from received velocity 0x0000.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = u16> + 'a {
        let points = *self;
        (0..points.count().points()).map(move |index| points.get(index).unwrap_or_default())
    }

    /// Emits the points, three bytes each.
    fn emit(&self, sink: &mut (impl Sink + ?Sized)) {
        match self.0 {
            Values::Wire(wire) => bytes(sink, wire),
            Values::Slice(values) => {
                for &value in values {
                    sink.put((value & 0x7F) as u8);
                    sink.put((value >> 7 & 0x7F) as u8);
                    sink.put((value >> 14) as u8);
                }
            }
        }
    }
}

impl PartialEq for Points<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.count() == other.count() && self.iter().eq(other.iter())
    }
}

impl Eq for Points<'_> {}

// Hashes the velocities, as equality compares them, so points read from the
// wire and points from a slice hash the same.
impl Hash for Points<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.count().hash(state);
        for value in self.iter() {
            value.hash(state);
        }
    }
}

impl fmt::Debug for Points<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// What a velocity curve's Profile Specific Data asks or says, the first byte
/// of [`Curve`].
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::piano::{Command, Count};
///
/// let ask = Command::Get(Some(Count::Points129));
/// assert!(matches!(ask, Command::Get(Some(count)) if count.points() == 129));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command<'a> {
    /// Set Velocity Curve Adjustment Points (`0x00`): the points for the
    /// receiver to use.
    Set(Points<'a>),
    /// Get Velocity Curve Adjustment Points (`0x01`), with the number of
    /// points that the sender prefers, if any. The reply is a
    /// [`Command::Declare`], which may have another number.
    Get(Option<Count>),
    /// Declare Velocity Curve Adjustment Points, or reply to a Get (`0x02`):
    /// the points that the device uses.
    Declare(Points<'a>),
}

/// The Piano Profile's Profile Specific Data, which gets, sets or declares a
/// velocity curve for a range of notes (the profile's Table 19).
///
/// A curve maps each velocity that the piano receives to the velocity that it
/// plays, relative to the profile's default curve, which maps each velocity to
/// itself. Several curves, each for its own range of notes, can shape the
/// whole keyboard.
///
/// # Examples
///
/// An initiator sets a curve that plays the middle of the keyboard a little
/// louder:
///
/// ```
/// use hapto_ci::profiles::piano::{self, Command, Curve, Points};
/// use hapto_ci::Body;
///
/// let louder = [0x0000, 0x2400, 0x4400, 0x6400, 0x8400, 0xA400, 0xC400, 0xE400, 0xFFFF];
/// let points = Points::new(&louder).ok_or("not 9, 129 or 1025 points")?;
/// let set = Curve { preset: 0, lowest: 48, highest: 72, command: Command::Set(points) };
/// let mut data = Vec::new();
/// set.write(&mut data)?;
/// assert_eq!(&data[..5], &[0x00, 0x01, 0x00, 48, 72]);
/// assert_eq!(data.len(), 5 + 9 * 3);
/// let message = Body::ProfileData { profile: piano::ID, data: &data };
/// # let _ = message;
/// assert_eq!(Curve::read(&data)?, set);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Curve<'a> {
    /// The curve stored as preset 1 to 127, or 0 for the curve in use, which
    /// a reset such as Set Profile On replaces with the default.
    pub preset: u8,
    /// The lowest note that the curve applies to.
    pub lowest: u8,
    /// The highest note that the curve applies to.
    pub highest: u8,
    /// What the data asks or says, with the points of a set or a declaration.
    pub command: Command<'a>,
}

impl<'a> Curve<'a> {
    /// Reads a curve from Profile Specific Data.
    ///
    /// # Errors
    ///
    /// - [`DataError::NotSevenBit`] when a byte has its top bit set.
    /// - [`DataError::Reserved`] when the command or the number of points is
    ///   one that the profile reserves.
    /// - [`DataError::Short`] when the data ends before the last point.
    pub fn read(data: &'a [u8]) -> Result<Curve<'a>, DataError> {
        let mut fields = Fields::new(data)?;
        let [command, count, preset, lowest, highest] = fields.array()?;
        let command = match command {
            SET | DECLARE => {
                let count = Count::from_byte(count).ok_or(DataError::Reserved)?;
                let wire = fields.take(count.points().saturating_mul(3))?;
                let points = Points(Values::Wire(wire));
                if command == SET {
                    Command::Set(points)
                } else {
                    Command::Declare(points)
                }
            }
            GET if count == 0 => Command::Get(None),
            GET => Command::Get(Some(Count::from_byte(count).ok_or(DataError::Reserved)?)),
            _ => return Err(DataError::Reserved),
        };
        Ok(Curve {
            preset,
            lowest,
            highest,
            command,
        })
    }

    /// Writes the curve's bytes into `out`, which gets nothing when the curve
    /// can't be written.
    ///
    /// `out` is a `Vec<u8>` or any other collection that grows. Write into a
    /// buffer of fixed size with [`Curve::write_to`].
    ///
    /// # Errors
    ///
    /// [`WriteError::NotSevenBit`] when the preset or a note is past 127.
    pub fn write(&self, out: &mut impl Extend<u8>) -> Result<(), WriteError> {
        self.wire_len()?;
        self.emit(&mut Out(out));
        Ok(())
    }

    /// Writes the curve's bytes into the start of `out`, and returns how many
    /// it wrote. It writes nothing when the curve doesn't fit.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::profiles::piano::{Command, Count, Curve};
    ///
    /// let ask = Curve { preset: 0, lowest: 0, highest: 127, command: Command::Get(Some(Count::Points9)) };
    /// let mut buffer = [0; 8];
    /// let len = ask.write_to(&mut buffer)?;
    /// assert_eq!(&buffer[..len], &[0x01, 0x01, 0x00, 0x00, 0x7F]);
    /// # Ok::<(), hapto_ci::WriteError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`WriteError::NoRoom`] when `out` is shorter than the curve, and the
    /// other [`WriteError`]s as [`Curve::write`] returns them.
    pub fn write_to(&self, out: &mut [u8]) -> Result<usize, WriteError> {
        let len = self.wire_len()?;
        let out = out.get_mut(..len).ok_or(WriteError::NoRoom)?;
        self.emit(&mut Slice::new(out));
        Ok(len)
    }

    /// Returns how many bytes [`Curve::write`] writes, which is 5 and three
    /// for each point.
    ///
    /// # Errors
    ///
    /// The [`WriteError`] that [`Curve::write`] would return.
    pub fn wire_len(&self) -> Result<usize, WriteError> {
        let mut check = Check::new();
        self.emit(&mut check);
        check.finish()
    }

    /// Emits the curve's bytes into `sink`.
    fn emit(&self, sink: &mut (impl Sink + ?Sized)) {
        let (command, count, points) = match self.command {
            Command::Set(points) => (SET, points.count().to_byte(), Some(points)),
            Command::Get(prefer) => (GET, prefer.map_or(0, Count::to_byte), None),
            Command::Declare(points) => (DECLARE, points.count().to_byte(), Some(points)),
        };
        bytes(
            sink,
            &[command, count, self.preset, self.lowest, self.highest],
        );
        if let Some(points) = points {
            points.emit(sink);
        }
    }
}

/// The command that sets a curve.
const SET: u8 = 0x00;
/// The command that gets one.
const GET: u8 = 0x01;
/// The command that declares one, or replies to a get.
const DECLARE: u8 = 0x02;
