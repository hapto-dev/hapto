//! The rules of MIDI-CI that a message can break and still be written.

use core::fmt;

use crate::read::RESERVED_VERSION_BITS;
use crate::{Address, Body, Message};

/// A rule of MIDI-CI that a message breaks, though its bytes can be written.
///
/// [`Message::check_rules`] returns the first one that it finds. A responder
/// or a conformance check looks for them in what it receives.
/// [`Message::write`] doesn't refuse them, so that a test can send a message
/// that breaks one on purpose.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Message, Muid, RuleError};
///
/// // The Process Inquiry capabilities go only to the function block.
/// let me = Muid::from_random(1);
/// let get = Message::new(0, Address::Channel(0), me, Muid::from_random(2), Body::ProcessCapabilities);
/// assert_eq!(get.check_rules(), Err(RuleError::Address));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RuleError {
    /// The version is `0x00`, which MIDI-CI deprecates, or it sets a bit that
    /// MIDI-CI reserves for a later major version (MIDI-CI section 5.4).
    Version,
    /// The source is the broadcast MUID or a reserved one, or the destination
    /// is a reserved one (MIDI-CI section 3.3).
    Muid,
    /// The message goes to an address that MIDI-CI doesn't allow for it
    /// (MIDI-CI Appendix E), such as Property Exchange at a channel, or a MIDI
    /// Message Report of system messages anywhere but the function block.
    Address,
    /// The message goes to one device where MIDI-CI sends it to every device,
    /// or to every device where MIDI-CI allows only one (MIDI-CI section
    /// 3.3.3).
    Destination,
    /// [`Body::Unknown`] has a Sub-ID#2 that MIDI-CI defines, so its bytes
    /// read as that message.
    SubId,
    /// Discovery or its reply announces a largest SysEx under 128 bytes
    /// (MIDI-CI section 5.5.3).
    SysExSize,
    /// A Reply to Discovery names a function block past 31.
    FunctionBlock,
    /// A message for a profile at a group or a function block counts
    /// channels, which MIDI-CI keeps at 0 there.
    Channels,
    /// A Get, or a Reply to Set, isn't chunk 1 of 1 without data (MIDI-CI
    /// Tables 33 and 36).
    Chunk,
    /// A product instance id isn't 1 to 42 printable ASCII characters (MIDI-CI
    /// section 5.8).
    ProductInstanceId,
    /// A MIDI Message Report inquiry asks for a report that MIDI-CI reserves
    /// (MIDI-CI Table 44).
    Report,
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleError::Version => "a deprecated or reserved version",
            RuleError::Muid => "a broadcast or reserved MUID where a device's own is needed",
            RuleError::Address => "an address that MIDI-CI doesn't allow for this message",
            RuleError::Destination => "the wrong destination for this message",
            RuleError::SubId => "an unknown message with a Sub-ID#2 that MIDI-CI defines",
            RuleError::SysExSize => "a largest SysEx under 128 bytes",
            RuleError::FunctionBlock => "a function block past 31",
            RuleError::Channels => "a channel count at a group or a function block",
            RuleError::Chunk => "a Get or a Reply to Set that isn't chunk 1 of 1",
            RuleError::ProductInstanceId => "a product instance id that isn't printable ASCII",
            RuleError::Report => "a reserved kind of MIDI Message Report",
        })
    }
}

impl core::error::Error for RuleError {}

/// Where a message's destination must be the broadcast MUID.
enum Broadcast {
    /// Always, for a report or a message to every device.
    Always,
    /// Where the message allows it.
    Allowed,
    /// Never.
    Never,
}

impl Message<'_> {
    /// Checks the message against the rules of MIDI-CI that it could break
    /// and still be written: its version, its MUIDs, its address and
    /// destination, and the values that MIDI-CI fixes for some fields.
    ///
    /// A message that [`Message::read`] returned can break them, because
    /// reading is lenient, so that a responder can reply to what it can
    /// read.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, Body, Message, Muid, RuleError};
    ///
    /// let me = Muid::from_random(1);
    /// let them = Muid::from_random(2);
    /// let inquiry = Message::new(0, Address::Channel(0), me, them, Body::ProfileInquiry);
    /// assert_eq!(inquiry.check_rules(), Ok(()));
    /// let old = hapto_ci::Message { version: 0x00, ..inquiry };
    /// assert_eq!(old.check_rules(), Err(RuleError::Version));
    /// ```
    ///
    /// # Errors
    ///
    /// The first [`RuleError`] that the message breaks.
    pub fn check_rules(&self) -> Result<(), RuleError> {
        if self.version == 0 || self.version & RESERVED_VERSION_BITS != 0 {
            return Err(RuleError::Version);
        }
        if self.source.is_broadcast() || self.source.is_reserved() || self.destination.is_reserved()
        {
            return Err(RuleError::Muid);
        }
        let sub_id = self.body.sub_id();
        if matches!(self.body, Body::Unknown { .. }) && defined(sub_id) {
            return Err(RuleError::SubId);
        }
        if !address_allowed(&self.body, self.address) {
            return Err(RuleError::Address);
        }
        let to_all = self.destination.is_broadcast();
        match broadcast(&self.body) {
            Broadcast::Always if !to_all => return Err(RuleError::Destination),
            Broadcast::Never if to_all => return Err(RuleError::Destination),
            _ => {}
        }
        values(&self.body, self.address)
    }
}

/// Returns whether MIDI-CI v1.2 defines a message with this Sub-ID#2
/// (MIDI-CI Appendix E).
const fn defined(sub_id: u8) -> bool {
    matches!(
        sub_id,
        0x20..=0x29 | 0x2F | 0x30 | 0x31 | 0x34..=0x39 | 0x3F | 0x40..=0x44 | 0x70..=0x73 | 0x7D..=0x7F
    )
}

/// Returns whether MIDI-CI allows the message at `address`.
fn address_allowed(body: &Body<'_>, address: Address) -> bool {
    let to_block = address == Address::FunctionBlock;
    match body {
        // Discovery, the Endpoint messages, Invalidate MUID, Property
        // Exchange and the Process Inquiry capabilities.
        Body::Discovery(_)
        | Body::DiscoveryReply { .. }
        | Body::EndpointInquiry { .. }
        | Body::EndpointReply { .. }
        | Body::InvalidateMuid { .. }
        | Body::PropertyCapabilities(_)
        | Body::PropertyCapabilitiesReply(_)
        | Body::PropertyGet(_)
        | Body::PropertyGetReply(_)
        | Body::PropertySet(_)
        | Body::PropertySetReply(_)
        | Body::Subscription(_)
        | Body::SubscriptionReply(_)
        | Body::Notify(_)
        | Body::ProcessCapabilities
        | Body::ProcessCapabilitiesReply { .. } => to_block,
        // A report of system messages covers the whole function block
        // (MIDI-CI section 9.5).
        Body::ReportInquiry { kinds, .. } => to_block || kinds.system == 0,
        _ => true,
    }
}

/// Returns whether MIDI-CI lets the message go to the broadcast MUID.
#[cfg(feature = "alloc")]
pub(crate) fn broadcast_allowed(body: &Body<'_>) -> bool {
    !matches!(broadcast(body), Broadcast::Never)
}

/// Returns where the message's destination must be the broadcast MUID
/// (MIDI-CI section 3.3.3).
fn broadcast(body: &Body<'_>) -> Broadcast {
    match body {
        Body::Discovery(_)
        | Body::InvalidateMuid { .. }
        | Body::ProfileEnabled { .. }
        | Body::ProfileDisabled { .. }
        | Body::ProfileAdded { .. }
        | Body::ProfileRemoved { .. } => Broadcast::Always,
        Body::ProfileData { .. } | Body::Unknown { .. } => Broadcast::Allowed,
        _ => Broadcast::Never,
    }
}

/// Checks the values that MIDI-CI fixes for some fields.
fn values(body: &Body<'_>, address: Address) -> Result<(), RuleError> {
    let at_channel = matches!(address, Address::Channel(_));
    match body {
        Body::Discovery(device) | Body::DiscoveryReply { device, .. } if device.max_sysex < 128 => {
            Err(RuleError::SysExSize)
        }
        Body::DiscoveryReply {
            function_block: Some(block),
            ..
        } if *block > 0x1F => Err(RuleError::FunctionBlock),
        Body::SetProfileOn { channels, .. }
        | Body::ProfileEnabled { channels, .. }
        | Body::ProfileDisabled { channels, .. }
            if !at_channel && *channels != 0 =>
        {
            Err(RuleError::Channels)
        }
        Body::PropertyGet(chunk) | Body::PropertySetReply(chunk)
            if chunk.chunks != 1 || chunk.chunk != 1 || !chunk.data.is_empty() =>
        {
            Err(RuleError::Chunk)
        }
        Body::EndpointReply { status: 0, data }
            if data.is_empty()
                || data.len() > 42
                || !data.iter().all(|byte| (0x20..=0x7E).contains(byte)) =>
        {
            Err(RuleError::ProductInstanceId)
        }
        Body::ReportInquiry { control, .. } if !matches!(control, 0x00 | 0x01 | 0x7F) => {
            Err(RuleError::Report)
        }
        _ => Ok(()),
    }
}
