//! Property Exchange: its messages' fields, the chunks that carry them, and
//! the status codes and the Mcoded7 encoding of its common rules.
//!
//! [`PropertyCapabilities`] and [`PropertyChunk`] are the fields of the
//! messages, which the crate's root also exports. [`Chunks`] cuts a message
//! into chunks that fit a receiver's largest SysEx, and [`mcoded7`] carries
//! 8-bit data in 7-bit bytes. All of these build without an allocator.
//!
// The items that this paragraph links to exist only with the feature.
#![cfg_attr(
    feature = "pe",
    doc = "With the `pe` feature, the module also reads and writes a message's
[`Header`], its JSON line, and encodes and decodes property data as an
[`Encoding`] says, inflating zlib up to a cap that the caller gives. The
[`Responder`](crate::Responder) serves a device's resources with them, and
the [`Initiator`](crate::Initiator) requests them.
"
)]

use core::fmt;

pub mod mcoded7;
pub mod status;

#[cfg(feature = "pe")]
pub(crate) mod assembly;
#[cfg(feature = "pe")]
mod data;
#[cfg(feature = "pe")]
pub(crate) mod header;

#[cfg(feature = "pe")]
#[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
pub use data::{DataError, Encoding};
#[cfg(feature = "pe")]
#[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
pub use header::{Command, Header, HeaderError};

/// How many Property Exchange requests a device takes at once, and the
/// version of Property Exchange that it speaks (MIDI-CI sections 8.5 and
/// 8.6).
///
/// The inquiry carries the initiator's capabilities, and the reply carries
/// the responder's. MIDI-CI version 2 added the version of Property Exchange.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Message, Muid, PropertyCapabilities};
///
/// let piano = PropertyCapabilities { requests: 4, major: 0, minor: 0 };
/// let reply = Message::new(0, Address::FunctionBlock, Muid::from_random(1), Muid::from_random(2), Body::PropertyCapabilitiesReply(piano));
/// let mut bytes = Vec::new();
/// reply.write(&mut bytes)?;
/// assert_eq!(&bytes[13..], &[4, 0, 0]);
/// // A version 1 message carries the number of requests alone.
/// assert_eq!(Message { version: 1, ..reply }.wire_len()?, 14);
/// # Ok::<(), hapto_ci::WriteError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct PropertyCapabilities {
    /// How many requests may be under way at once.
    pub requests: u8,
    /// The major version of Property Exchange.
    pub major: u8,
    /// The minor version of Property Exchange.
    pub minor: u8,
}

/// One chunk of a Property Exchange message, which every Get, Set,
/// Subscription and Notify message and their replies carry (MIDI-CI sections
/// 8.7 to 8.13).
///
/// Only the first chunk carries the header, a line of JSON. A sender cuts the
/// data into chunks that fit the receiver's largest SysEx, and counts them
/// from 1. A count of 0 chunks means that the sender doesn't know how many
/// will come.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Message, Muid, PropertyChunk};
///
/// let header = br#"{"resource":"DeviceInfo"}"#;
/// let get = PropertyChunk { request: 1, header, chunks: 1, chunk: 1, data: b"" };
/// let inquiry = Message::new(0, Address::FunctionBlock, Muid::from_random(1), Muid::from_random(2), Body::PropertyGet(get));
/// // MIDI-CI's Table 33: 24 bytes and the header, with the F0 and the F7.
/// assert_eq!(inquiry.wire_len()? + 2, 24 + header.len());
/// # Ok::<(), hapto_ci::WriteError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct PropertyChunk<'a> {
    /// The request's id, 0 to 127, which every chunk and reply repeats.
    pub request: u8,
    /// The header's JSON, in the first chunk, and empty in the others.
    pub header: &'a [u8],
    /// How many chunks the message has, or 0 when the sender doesn't know.
    pub chunks: u16,
    /// This chunk's number, from 1, or 0 in a last chunk that ends the
    /// message early because its data is incomplete.
    pub chunk: u16,
    /// This chunk's share of the property data.
    pub data: &'a [u8],
}

/// The bytes of a Property Exchange message besides its header and its data,
/// with the SysEx's `F0` and `F7` (MIDI-CI Tables 33 to 39).
pub const CHUNK_OVERHEAD: usize = 24;

/// Returns the details of an ACK or a NAK about a Property Exchange chunk:
/// the request id, then the chunk's number in 14 bits, lowest first
/// (MIDI-CI section 5.11.3).
#[cfg(feature = "alloc")]
pub(crate) const fn details(request: u8, chunk: u16) -> [u8; 5] {
    [
        request,
        (chunk & 0x7F) as u8,
        (chunk >> 7 & 0x7F) as u8,
        0,
        0,
    ]
}

/// The most that a 14-bit length or count can hold.
const MAX_14: usize = 0x3FFF;

/// Why a Property Exchange message can't be cut into chunks.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::{ChunkError, Chunks};
///
/// // A header must fit the first chunk whole, because only data is split.
/// let header = [b'x'; 120];
/// assert_eq!(Chunks::new(1, &header, b"", 128).err(), Some(ChunkError::Header));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChunkError {
    /// The header doesn't fit one chunk, or is longer than 14 bits count.
    Header,
    /// The data needs more chunks than 14 bits count, or a chunk has no
    /// room for data, at a largest SysEx of [`CHUNK_OVERHEAD`] or less.
    Data,
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ChunkError::Header => "the header doesn't fit one chunk",
            ChunkError::Data => "the data doesn't fit the chunks that 14 bits count",
        })
    }
}

impl core::error::Error for ChunkError {}

/// The chunks of one Property Exchange message, each of which fits a
/// receiver's largest SysEx (MIDI-CI section 8.3).
///
/// The first chunk carries the header and as much data as fits beside it,
/// and each later chunk carries data alone. A message without data is one
/// chunk, numbered 1 of 1. The iterator borrows the header and the data and
/// allocates nothing.
///
/// # Examples
///
/// A reply of 300 bytes of data to a device that takes 128-byte SysEx:
///
/// ```
/// use hapto_ci::property::{CHUNK_OVERHEAD, Chunks};
/// use hapto_ci::{Address, Body, Message, Muid};
///
/// let header = br#"{"status":200}"#;
/// let data = [b'a'; 300];
/// let chunks = Chunks::new(7, header, &data, 128)?;
/// assert_eq!(chunks.total(), 4);
/// for chunk in chunks {
///     let reply = Message::new(0, Address::FunctionBlock, Muid::from_random(1), Muid::from_random(2), Body::PropertyGetReply(chunk));
///     assert!(reply.wire_len()? + 2 <= 128);
///     assert_eq!((chunk.request, chunk.chunks), (7, 4));
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
pub struct Chunks<'a> {
    request: u8,
    header: &'a [u8],
    data: &'a [u8],
    /// The data that the first chunk carries, and each later one.
    first: usize,
    later: usize,
    count: u16,
    next: u16,
}

impl<'a> Chunks<'a> {
    /// Returns the chunks of a message with request id `request`, `header`
    /// and `data`, for a receiver whose largest SysEx is `max_sysex` bytes
    /// with its `F0` and `F7`.
    ///
    /// # Errors
    ///
    /// [`ChunkError::Header`] when the header doesn't fit a chunk beside
    /// [`CHUNK_OVERHEAD`], and [`ChunkError::Data`] when the data needs more
    /// than `0x3FFF` chunks, or a chunk has no room for any.
    pub fn new(
        request: u8,
        header: &'a [u8],
        data: &'a [u8],
        max_sysex: u32,
    ) -> Result<Chunks<'a>, ChunkError> {
        let room = usize::try_from(max_sysex)
            .unwrap_or(usize::MAX)
            .saturating_sub(CHUNK_OVERHEAD);
        if header.len() > MAX_14 || header.len() > room {
            return Err(ChunkError::Header);
        }
        if room == 0 && !data.is_empty() {
            return Err(ChunkError::Data);
        }
        // Each chunk carries at least one byte of data, and no more than a
        // 14-bit length counts.
        let later = room.clamp(1, MAX_14);
        let first = room.saturating_sub(header.len()).min(MAX_14);
        let rest = data.len().saturating_sub(first);
        let count = 1_usize.saturating_add(rest.div_ceil(later));
        let count = u16::try_from(count)
            .ok()
            .filter(|&count| usize::from(count) <= MAX_14)
            .ok_or(ChunkError::Data)?;
        Ok(Chunks {
            request,
            header,
            data,
            first,
            later,
            count,
            next: 1,
        })
    }

    /// Returns how many chunks the message has.
    #[must_use]
    pub const fn total(&self) -> u16 {
        self.count
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = PropertyChunk<'a>;

    fn next(&mut self) -> Option<PropertyChunk<'a>> {
        if self.next > self.count {
            return None;
        }
        let number = self.next;
        let (header, room) = if number == 1 {
            (self.header, self.first)
        } else {
            (&[][..], self.later)
        };
        let (data, rest) = self.data.split_at(room.min(self.data.len()));
        self.data = rest;
        self.next = number.saturating_add(1);
        Some(PropertyChunk {
            request: self.request,
            header,
            chunks: self.count,
            chunk: number,
            data,
        })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = usize::from(self.count.saturating_add(1).saturating_sub(self.next));
        (left, Some(left))
    }
}

impl ExactSizeIterator for Chunks<'_> {}
