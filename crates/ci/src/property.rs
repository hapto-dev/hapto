//! Property Exchange's messages.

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
