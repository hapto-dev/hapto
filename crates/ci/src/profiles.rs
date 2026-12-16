//! The published MIDI-CI profiles, a module for each, with its ID and the
//! formats of its details replies and its Profile Specific Data.
//!
//! Each module's `ID` is the profile at the level that meets its minimum
//! requirements, and a constant names each details target that the profile
//! defines. A type for each reply and for each kind of Profile Specific Data
//! reads its bytes with `read` and writes them with `to_bytes`, or with
//! `write` and `write_to` where its length varies. The bytes are the `data`
//! of a [`Body::DetailsReply`](crate::Body::DetailsReply) or a
//! [`Body::ProfileData`](crate::Body::ProfileData).
//!
//! Reading follows [`Message::read`](crate::Message::read):
//!
//! - It borrows the bytes and allocates nothing, so every type here works
//!   without the `alloc` feature.
//! - It reads a format's bytes and ignores any after them, though a byte
//!   after them with its top bit set still gives [`DataError::NotSevenBit`].
//!   A type of fixed size has a `LEN`, the length that it writes.
//! - It keeps the bits and the values that a profile reserves, so writing
//!   what it read gives the same bytes.
//! - It refuses a byte with its top bit set, and a reserved value in a field
//!   that determines the layout of what follows, which only the piano's
//!   command and its number of points do.
//!
//! Writing refuses only what the wire can't carry, such as a note past 127,
//! and a type whose every value fits the wire returns its bytes without an
//! error.
//!
//! MIDI-CI keeps details targets 0x00 to 0x3F for registered data, whose
//! format is the same for every profile, and leaves 0x40 to 0x7F to each
//! profile (MIDI-CI section 7.6.1). The common rules for profiles define one
//! registered target, [`CHANNELS`]. The Orchestral Articulation, Default Drum
//! Note Map, MPE and Drawbar Organ profiles still put their own details at
//! target 0x01, and their modules follow them.
//!
//! The modules hold the wire formats and the tables that the specifications
//! give. A plugin, or a device, implements what a profile's MIDI messages
//! mean.
//!
//! | Module | Profile | Details | Profile Specific Data |
//! | --- | --- | --- | --- |
//! | [`piano`] | Piano | [`piano::Details`] | [`piano::Curve`] |
//! | [`orchestral`] | Note-On Orchestral Articulation | [`orchestral::Details`], [`orchestral::Custom`] | none |
//! | [`drum_map`] | Default Drum Note Map | [`drum_map::Details`] | none |
//! | [`mpe`] | MIDI Polyphonic Expression | [`Channels`], [`mpe::Details`] | [`mpe::Response`] |
//! | [`drawbar_organ`] | Drawbar Organ | [`drawbar_organ::Details`] | none |
//! | [`cc_map`] | Default Control Change Mapping, with [`cc_map::RESET`] | none | none |
//! | [`rotary_speaker`] | Rotary Speaker | none | none |
//! | [`gm2`] | General MIDI 2, on a function block | none | none |
//! | [`gm2_channel`] | General MIDI 2 Single Channel | none | none |
//!
//! # Examples
//!
//! An initiator reads a piano's details reply:
//!
//! ```
//! use hapto_ci::profiles::piano;
//! use hapto_ci::{Address, Body, Message, Muid};
//!
//! // The piano's reply, with a tone generator that plays A0 to C8.
//! let mut details = piano::Details::default();
//! details.parts = piano::Parts::TONE_GENERATOR;
//! details.receiver.lowest_note = 21;
//! details.receiver.highest_note = 108;
//! let data = details.to_bytes()?;
//! let body = Body::DetailsReply { profile: piano::ID, target: piano::DETAILS, data: &data };
//! let mut sysex = Vec::new();
//! Message::new(0, Address::Channel(0), Muid::from_random(2), Muid::from_random(1), body).write(&mut sysex)?;
//!
//! // The initiator reads the message, then the details that it carries.
//! let message = Message::read(0, &sysex)?;
//! let Body::DetailsReply { profile, target: piano::DETAILS, data } = message.body else {
//!     return Err("not the piano's details".into());
//! };
//! assert!(profile.same_profile(piano::ID));
//! let read = piano::Details::read(data)?;
//! assert!(read.parts.contains(piano::Parts::TONE_GENERATOR));
//! assert_eq!((read.receiver.lowest_note, read.receiver.highest_note), (21, 108));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use core::fmt;

use crate::WriteError;
use crate::read::Reader;
use crate::write::{Check, Sink, Slice, bits14};

pub mod cc_map;
pub mod drawbar_organ;
pub mod drum_map;
pub mod gm2;
pub mod gm2_channel;
pub mod mpe;
pub mod orchestral;
pub mod piano;
pub mod rotary_speaker;

/// The details target that every profile shares, which counts the channels
/// that a profile plays on (the profiles' common rules, section 2.5.1).
///
/// A profile on several channels, such as MPE, is the one that needs it, so
/// that an initiator requests no more channels than the device has.
pub const CHANNELS: u8 = 0x00;

/// The reply to details target [`CHANNELS`]: how many channels a profile
/// plays on, and the most that it can, each counting the manager channel of a
/// profile on several channels.
///
/// # Examples
///
/// An MPE synth with its manager on channel 1 plays on 8 channels of the 16
/// that it could:
///
/// ```
/// use hapto_ci::profiles::Channels;
///
/// let reply = Channels { in_use: 8, max: 16 };
/// assert_eq!(reply.to_bytes()?, [0x08, 0x00, 0x10, 0x00]);
/// assert_eq!(Channels::read(&[0x08, 0x00, 0x10, 0x00])?, reply);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Channels {
    /// The channels that it plays on now, up to 14 bits, or 0 when it's off.
    pub in_use: u16,
    /// The most channels that it can play on, up to 14 bits.
    pub max: u16,
}

impl Channels {
    /// The length of the reply.
    pub const LEN: usize = 4;

    /// Reads the reply from a details reply's data.
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte has its top bit set, and
    /// [`DataError::Short`] when there are fewer than four bytes.
    pub fn read(data: &[u8]) -> Result<Channels, DataError> {
        let mut fields = Fields::new(data)?;
        Ok(Channels {
            in_use: fields.bits14()?,
            max: fields.bits14()?,
        })
    }

    /// Returns the reply's bytes.
    ///
    /// # Errors
    ///
    /// [`WriteError::TooLong`] when a count is wider than 14 bits.
    pub fn to_bytes(&self) -> Result<[u8; Channels::LEN], WriteError> {
        to_array(|sink| {
            bits14(sink, self.in_use);
            bits14(sink, self.max);
        })
    }
}

/// Why a details reply or Profile Specific Data can't be read in its
/// profile's format.
///
/// # Examples
///
/// ```
/// use hapto_ci::profiles::{Channels, DataError};
///
/// assert_eq!(Channels::read(&[0x01, 0x00, 0x10]), Err(DataError::Short));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DataError {
    /// It ends before the format's last field.
    Short,
    /// A byte has its top bit set, which no SysEx data byte may.
    NotSevenBit,
    /// A field that determines the layout of what follows holds a value that
    /// the profile reserves, so the rest can't be read.
    Reserved,
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DataError::Short => "shorter than the profile's format",
            DataError::NotSevenBit => "a byte has its top bit set",
            DataError::Reserved => "a field holds a value that the profile reserves",
        })
    }
}

impl core::error::Error for DataError {}

/// A cursor over a profile's data, which reads each field or returns
/// [`DataError::Short`] once the data runs out.
struct Fields<'a>(Reader<'a>);

impl<'a> Fields<'a> {
    /// Returns a cursor at the start of `data`, or
    /// [`DataError::NotSevenBit`] if a byte has its top bit set.
    fn new(data: &'a [u8]) -> Result<Fields<'a>, DataError> {
        if data.is_ascii() {
            Ok(Fields(Reader::new(data)))
        } else {
            Err(DataError::NotSevenBit)
        }
    }

    /// Takes the next byte.
    fn byte(&mut self) -> Result<u8, DataError> {
        self.0.byte().ok_or(DataError::Short)
    }

    /// Takes a 14-bit value, two bytes, lowest first.
    fn bits14(&mut self) -> Result<u16, DataError> {
        self.0.bits14().ok_or(DataError::Short)
    }

    /// Takes the next `N` bytes as an array.
    fn array<const N: usize>(&mut self) -> Result<[u8; N], DataError> {
        self.0.array().ok_or(DataError::Short)
    }

    /// Takes the next `len` bytes.
    fn take(&mut self, len: usize) -> Result<&'a [u8], DataError> {
        self.0.take(len).ok_or(DataError::Short)
    }

    /// Takes a bitmap of `bytes` bytes, seven bits to a byte with the first
    /// byte's lowest bit as bit 0, as the profiles lay their bitmaps out.
    /// `bytes` is at most 9, so the bits fit.
    fn bitmap(&mut self, bytes: u32) -> Result<u64, DataError> {
        let mut bits = 0;
        for shift in (0..bytes).map(|byte| byte.saturating_mul(7)) {
            bits |= u64::from(self.byte()?) << shift;
        }
        Ok(bits)
    }
}

/// Emits a bitmap of `bytes` bytes, as [`Fields::bitmap`] reads it. Each type
/// that calls it holds no bit past its bytes.
fn emit_bitmap(sink: &mut dyn Sink, bits: u64, bytes: u32) {
    for shift in (0..bytes).map(|byte| byte.saturating_mul(7)) {
        sink.put((bits >> shift & 0x7F) as u8);
    }
}

/// Returns what `emit` writes, for a format of `N` bytes whose every value
/// fits the wire.
fn fill<const N: usize>(emit: impl Fn(&mut dyn Sink)) -> [u8; N] {
    let mut out = [0; N];
    emit(&mut Slice::new(&mut out));
    out
}

/// Returns what `emit` writes, which is exactly `N` bytes.
fn to_array<const N: usize>(emit: impl Fn(&mut dyn Sink)) -> Result<[u8; N], WriteError> {
    let mut check = Check::new();
    emit(&mut check);
    let len = check.finish()?;
    debug_assert_eq!(len, N, "a format of fixed size writes its size");
    let mut out = [0; N];
    emit(&mut Slice::new(&mut out));
    Ok(out)
}
