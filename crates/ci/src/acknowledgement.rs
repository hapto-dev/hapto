//! MIDI-CI's ACK and NAK, and their status codes.

/// What an ACK or a NAK says about the message it answers (MIDI-CI sections
/// 5.10 and 5.11).
///
/// A NAK of MIDI-CI version 1 carries none of these fields, so it reads with
/// each of them zero and no text.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Acknowledgement, nak};
///
/// // A responder refuses a Profile Details Inquiry for a profile it lacks.
/// let refusal = Acknowledgement {
///     original: 0x28,
///     status: nak::PROFILE_NOT_SUPPORTED,
///     status_data: 0,
///     details: [0x7E, 0x21, 0x00, 0x01, 0x01],
///     text: b"No default CC mapping here",
/// };
/// assert_eq!(refusal.text_str(), Some("No default CC mapping here"));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Acknowledgement<'a> {
    /// The Sub-ID#2 of the message that it answers, such as `0x34` for a
    /// Property Exchange Get.
    pub original: u8,
    /// The status code, from [`ack`](crate::ack) for an ACK and from
    /// [`nak`](crate::nak) for a NAK.
    pub status: u8,
    /// Data for the status, such as the time to wait in units of 100 ms.
    pub status_data: u8,
    /// Five bytes that identify the transaction, such as a profile's ID, or
    /// a Property Exchange request's id and chunk number.
    pub details: [u8; 5],
    /// A message for a person, in 7-bit ASCII.
    pub text: &'a [u8],
}

impl<'a> Acknowledgement<'a> {
    /// Returns the text as a string, or `None` if it isn't ASCII.
    #[must_use]
    pub fn text_str(&self) -> Option<&'a str> {
        if self.text.is_ascii() {
            core::str::from_utf8(self.text).ok()
        } else {
            None
        }
    }
}

/// The status codes of an ACK (MIDI-CI's Table 14).
pub mod ack {
    /// The message was received, and the transaction may go on.
    pub const ACK: u8 = 0x00;
    /// Wait longer, by the status data in units of 100 ms, before the
    /// transaction times out.
    pub const TIMEOUT_WAIT: u8 = 0x10;
    /// Send the next chunk, in Property Exchange's flow control.
    pub const NEXT_CHUNK: u8 = 0x11;
}

/// The status codes of a NAK (MIDI-CI's Table 16).
///
/// MIDI-CI groups the codes. `0x00` to `0x1F` are failures that sending the
/// message again won't fix, `0x20` to `0x3F` ask for something else to be
/// done, and `0x40` to `0x5F` are failures that sending it again may fix.
/// [`RESEND_CHUNK`](crate::nak::RESEND_CHUNK) is in the first group, though
/// it asks for a chunk again.
pub mod nak {
    /// A refusal with no reason given.
    pub const NAK: u8 = 0x00;
    /// The receiver doesn't support this MIDI-CI message.
    pub const MESSAGE_NOT_SUPPORTED: u8 = 0x01;
    /// The receiver doesn't support the message's MIDI-CI version, because
    /// its version byte sets a reserved bit.
    pub const VERSION_NOT_SUPPORTED: u8 = 0x02;
    /// The channel, group or function block isn't in use.
    pub const ADDRESS_NOT_IN_USE: u8 = 0x03;
    /// The profile isn't supported at that channel, group or function block.
    pub const PROFILE_NOT_SUPPORTED: u8 = 0x04;
    /// Send the last chunk again, in Property Exchange's flow control.
    pub const RESEND_CHUNK: u8 = 0x12;
    /// The transaction ends. The status data is 0 when the responder ends
    /// it, and 1 when the initiator does.
    pub const TERMINATE: u8 = 0x20;
    /// Property Exchange chunks came out of order, which the receiver can't
    /// recover from.
    pub const OUT_OF_SEQUENCE: u8 = 0x21;
    /// An error happened, so try again.
    pub const ERROR: u8 = 0x40;
    /// The message was malformed.
    pub const MALFORMED: u8 = 0x41;
    /// The transaction timed out.
    pub const TIMEOUT: u8 = 0x42;
    /// The receiver is busy, so try again after the status data in units of
    /// 100 ms.
    pub const BUSY: u8 = 0x43;
}
