//! A MIDI-CI message: its header, what it says, and why one can't be read or
//! written.

use core::fmt;

use crate::{
    Acknowledgement, Address, Categories, Identity, Muid, ProfileId, ProfileIds,
    PropertyCapabilities, PropertyChunk, ReportKinds,
};

/// The MIDI-CI version that [`Message::new`] gives a message, `0x02` for
/// MIDI-CI v1.2.
pub const VERSION: u8 = 0x02;

/// What a device announces in a Discovery and in the reply to one (MIDI-CI
/// sections 5.5 and 5.6).
///
/// # Examples
///
/// ```
/// use hapto_ci::{Categories, Discovery, Identity};
///
/// use hapto_ci::{Address, Body, Message, Muid};
///
/// let piano = Discovery {
///     identity: Identity { manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0] },
///     categories: Categories::PROFILES,
///     max_sysex: 8192,
///     output_path: 0,
/// };
/// let discovery = Message::new(0, Address::FunctionBlock, Muid::from_random(1), Muid::BROADCAST, Body::Discovery(piano));
/// // 32 bytes with the F0 and the F7, as MIDI-CI counts a Discovery.
/// assert_eq!(discovery.wire_len()? + 2, 32);
/// # Ok::<(), hapto_ci::WriteError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Discovery {
    /// Who the device is.
    pub identity: Identity,
    /// The categories that the device supports.
    pub categories: Categories,
    /// The largest SysEx that it takes, in bytes, up to 28 bits. MIDI-CI asks
    /// for at least 128, and at least 512 from a device that supports Profile
    /// Configuration or Property Exchange (its Appendix F).
    /// [`Message::wire_len`] says how a sender compares a message with it.
    pub max_sysex: u32,
    /// The initiator's output path, which the reply repeats. An initiator
    /// with one output sends 0. Version 2 added it.
    pub output_path: u8,
}

/// A MIDI-CI message, as one SysEx carries it.
///
/// [`Message::read`] reads one from a SysEx's bytes and [`Message::write`]
/// writes one back, both without the SysEx's `F0` and `F7`. The group is the
/// UMP group that it came on or goes out on, which the bytes don't carry.
///
/// # Examples
///
/// Ask a device which profiles it plays on channel 1:
///
/// ```
/// use hapto_ci::{Address, Body, Message, Muid};
///
/// let me = Muid::new(0x0123456).ok_or("past 28 bits")?;
/// let piano = Muid::new(0x0654321).ok_or("past 28 bits")?;
/// let inquiry = Message::new(0, Address::Channel(0), me, piano, Body::ProfileInquiry);
/// let mut bytes = Vec::new();
/// inquiry.write(&mut bytes)?;
/// assert_eq!(&bytes[..5], &[0x7E, 0x00, 0x0D, 0x20, 0x02]);
/// assert_eq!(Message::read(0, &bytes)?, inquiry);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Message<'a> {
    /// The UMP group, 0 to 15. The bytes don't carry it, so neither reading
    /// nor writing checks it.
    pub group: u8,
    /// Where the message goes, or where a reply comes from.
    pub address: Address,
    /// The sender's MIDI-CI version, [`VERSION`] for MIDI-CI v1.2.
    pub version: u8,
    /// The sender's MUID.
    pub source: Muid,
    /// The receiver's MUID, or [`Muid::BROADCAST`].
    pub destination: Muid,
    /// What it says.
    pub body: Body<'a>,
}

impl<'a> Message<'a> {
    /// Returns a message of this crate's [`VERSION`].
    #[must_use]
    pub const fn new(
        group: u8,
        address: Address,
        source: Muid,
        destination: Muid,
        body: Body<'a>,
    ) -> Message<'a> {
        Message {
            group,
            address,
            version: VERSION,
            source,
            destination,
            body,
        }
    }

    /// Returns the message's header.
    #[must_use]
    pub const fn header(&self) -> Header {
        Header {
            group: self.group,
            address: self.address,
            sub_id: self.body.sub_id(),
            version: self.version,
            source: self.source,
            destination: self.destination,
        }
    }
}

/// A MIDI-CI message's header, with the same fields as [`Message`].
///
/// [`ReadError::Version`] and [`ReadError::Malformed`] carry it, so that a
/// responder can send a NAK to a message whose body it can't read.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Acknowledgement, Address, Body, Message, ReadError, nak};
///
/// // A Profile Details Inquiry cut off before its target.
/// let bytes = [0x7E, 0x00, 0x0D, 0x28, 0x02, 1, 2, 3, 4, 5, 6, 7, 8, 0x7E, 0x20, 0x00, 0x01, 0x01];
/// let Err(ReadError::Malformed(header)) = Message::read(0, &bytes) else {
///     return Err("not malformed".into());
/// };
/// // The NAK goes back to the sender, from the address the inquiry went to.
/// let refusal = Acknowledgement { original: header.sub_id, status: nak::MALFORMED, ..Default::default() };
/// let reply = Message::new(header.group, header.address, header.destination, header.source, Body::Nak(refusal));
/// assert_eq!(reply.address, Address::Channel(0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Header {
    /// The UMP group, 0 to 15.
    pub group: u8,
    /// Where the message goes, or where a reply comes from.
    pub address: Address,
    /// The Sub-ID#2, which names the message.
    pub sub_id: u8,
    /// The sender's MIDI-CI version.
    pub version: u8,
    /// The sender's MUID.
    pub source: Muid,
    /// The receiver's MUID.
    pub destination: Muid,
}

/// What a MIDI-CI message says, one variant for each Sub-ID#2 of MIDI-CI's
/// Appendix E.
///
/// A message's fields are those of its version. A field that MIDI-CI
/// version 2 added reads as 0, or as `None` for a Reply to Discovery's
/// function block, from a message of an earlier version, and a message of an
/// earlier version is written without it, so its value isn't checked either.
/// Bytes after the last field are ignored when a message is read.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Body, ProfileId};
///
/// let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// let on = Body::SetProfileOn { profile: piano, channels: 1 };
/// assert_eq!(on.sub_id(), 0x22);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Body<'a> {
    /// Discovery (`0x70`), which an initiator broadcasts to find devices.
    Discovery(Discovery),
    /// Reply to Discovery (`0x71`).
    DiscoveryReply {
        /// What the device announces.
        device: Discovery,
        /// The function block that answers, 0 to 31, or `None` when the
        /// device names none. Version 2 added it.
        function_block: Option<u8>,
    },
    /// Inquiry: Endpoint Information (`0x72`).
    EndpointInquiry {
        /// The information asked for, such as `0x00` for the product
        /// instance id.
        status: u8,
    },
    /// Reply to Endpoint Information (`0x73`).
    EndpointReply {
        /// The inquiry's status, repeated.
        status: u8,
        /// The answer, such as the product instance id in ASCII.
        data: &'a [u8],
    },
    /// MIDI-CI ACK (`0x7D`).
    Ack(Acknowledgement<'a>),
    /// Invalidate MUID (`0x7E`), which tells every device that a MUID is no
    /// longer in use.
    InvalidateMuid {
        /// The MUID that is no longer in use.
        target: Muid,
    },
    /// MIDI-CI NAK (`0x7F`).
    Nak(Acknowledgement<'a>),
    /// Profile Inquiry (`0x20`).
    ProfileInquiry,
    /// Reply to Profile Inquiry (`0x21`).
    ProfileReply {
        /// The profiles that are on at the address.
        enabled: ProfileIds<'a>,
        /// The profiles that the device supports at the address but that are
        /// off.
        disabled: ProfileIds<'a>,
    },
    /// Set Profile On (`0x22`).
    SetProfileOn {
        /// The profile.
        profile: ProfileId,
        /// The number of channels to turn a multi-channel profile on for,
        /// its manager channel included, or 0 at a group or a function block.
        /// Version 2 added it.
        channels: u16,
    },
    /// Set Profile Off (`0x23`).
    SetProfileOff {
        /// The profile.
        profile: ProfileId,
    },
    /// Profile Enabled Report (`0x24`), sent to every device.
    ProfileEnabled {
        /// The profile.
        profile: ProfileId,
        /// How many channels it's on, or 0 at a group or a function block.
        /// Version 2 added it.
        channels: u16,
    },
    /// Profile Disabled Report (`0x25`), sent to every device.
    ProfileDisabled {
        /// The profile.
        profile: ProfileId,
        /// How many channels it was on, or 0 at a group or a function block.
        /// Version 2 added it.
        channels: u16,
    },
    /// Profile Added Report (`0x26`), sent to every device.
    ProfileAdded {
        /// The profile.
        profile: ProfileId,
    },
    /// Profile Removed Report (`0x27`), sent to every device.
    ProfileRemoved {
        /// The profile.
        profile: ProfileId,
    },
    /// Profile Details Inquiry (`0x28`).
    DetailsInquiry {
        /// The profile.
        profile: ProfileId,
        /// The details asked for. MIDI-CI keeps targets `0x00` to `0x3F` for
        /// registered data, whose format is the same for every profile, and
        /// leaves `0x40` to `0x7F` to each profile, though some profiles use
        /// `0x01`, as [`profiles`](crate::profiles) explains.
        target: u8,
    },
    /// Reply to Profile Details Inquiry (`0x29`).
    DetailsReply {
        /// The profile.
        profile: ProfileId,
        /// The inquiry's target, repeated.
        target: u8,
        /// The answer, as the target defines it.
        data: &'a [u8],
    },
    /// Profile Specific Data (`0x2F`), as the profile defines it.
    ProfileData {
        /// The profile.
        profile: ProfileId,
        /// The data.
        data: &'a [u8],
    },
    /// Inquiry: Property Exchange Capabilities (`0x30`).
    PropertyCapabilities(PropertyCapabilities),
    /// Reply to Property Exchange Capabilities (`0x31`).
    PropertyCapabilitiesReply(PropertyCapabilities),
    /// Inquiry: Get Property Data (`0x34`).
    PropertyGet(PropertyChunk<'a>),
    /// Reply to Get Property Data (`0x35`).
    PropertyGetReply(PropertyChunk<'a>),
    /// Inquiry: Set Property Data (`0x36`).
    PropertySet(PropertyChunk<'a>),
    /// Reply to Set Property Data (`0x37`).
    PropertySetReply(PropertyChunk<'a>),
    /// Subscription (`0x38`).
    Subscription(PropertyChunk<'a>),
    /// Reply to Subscription (`0x39`).
    SubscriptionReply(PropertyChunk<'a>),
    /// Notify (`0x3F`), which MIDI-CI v1.2 asks devices to act on but not to
    /// send, because ACK and NAK replaced it.
    Notify(PropertyChunk<'a>),
    /// Inquiry: Process Inquiry Capabilities (`0x40`).
    ProcessCapabilities,
    /// Reply to Process Inquiry Capabilities (`0x41`).
    ProcessCapabilitiesReply {
        /// The features that the device supports: bit 0 for the MIDI
        /// Message Report.
        features: u8,
    },
    /// Inquiry: MIDI Message Report (`0x42`).
    ReportInquiry {
        /// What to report, one of [`report`](crate::report)'s values.
        control: u8,
        /// The kinds of message to report.
        kinds: ReportKinds,
    },
    /// Reply to MIDI Message Report (`0x43`), which begins the report.
    ReportReply(ReportKinds),
    /// End of MIDI Message Report (`0x44`).
    ReportEnd,
    /// A Sub-ID#2 that MIDI-CI v1.2 doesn't define, such as one of the
    /// deprecated Protocol Negotiation messages. A responder replies to it with
    /// a [`nak::MESSAGE_NOT_SUPPORTED`](crate::nak::MESSAGE_NOT_SUPPORTED)
    /// NAK.
    ///
    /// It writes its Sub-ID#2 and its bytes as they are. With a Sub-ID#2 that
    /// MIDI-CI defines, its bytes read as that message, which a test can use
    /// to send a malformed one, and which [`Message::check_rules`] reports.
    Unknown {
        /// Its Sub-ID#2.
        sub_id: u8,
        /// The bytes after its header.
        data: &'a [u8],
    },
}

/// The Sub-ID#2 of each message.
pub(crate) mod sub {
    pub(crate) const PROFILE_INQUIRY: u8 = 0x20;
    pub(crate) const PROFILE_REPLY: u8 = 0x21;
    pub(crate) const SET_PROFILE_ON: u8 = 0x22;
    pub(crate) const SET_PROFILE_OFF: u8 = 0x23;
    pub(crate) const PROFILE_ENABLED: u8 = 0x24;
    pub(crate) const PROFILE_DISABLED: u8 = 0x25;
    pub(crate) const PROFILE_ADDED: u8 = 0x26;
    pub(crate) const PROFILE_REMOVED: u8 = 0x27;
    pub(crate) const DETAILS_INQUIRY: u8 = 0x28;
    pub(crate) const DETAILS_REPLY: u8 = 0x29;
    pub(crate) const PROFILE_DATA: u8 = 0x2F;
    pub(crate) const PROPERTY_CAPABILITIES: u8 = 0x30;
    pub(crate) const PROPERTY_CAPABILITIES_REPLY: u8 = 0x31;
    pub(crate) const PROPERTY_GET: u8 = 0x34;
    pub(crate) const PROPERTY_GET_REPLY: u8 = 0x35;
    pub(crate) const PROPERTY_SET: u8 = 0x36;
    pub(crate) const PROPERTY_SET_REPLY: u8 = 0x37;
    pub(crate) const SUBSCRIPTION: u8 = 0x38;
    pub(crate) const SUBSCRIPTION_REPLY: u8 = 0x39;
    pub(crate) const NOTIFY: u8 = 0x3F;
    pub(crate) const PROCESS_CAPABILITIES: u8 = 0x40;
    pub(crate) const PROCESS_CAPABILITIES_REPLY: u8 = 0x41;
    pub(crate) const REPORT_INQUIRY: u8 = 0x42;
    pub(crate) const REPORT_REPLY: u8 = 0x43;
    pub(crate) const REPORT_END: u8 = 0x44;
    pub(crate) const DISCOVERY: u8 = 0x70;
    pub(crate) const DISCOVERY_REPLY: u8 = 0x71;
    pub(crate) const ENDPOINT_INQUIRY: u8 = 0x72;
    pub(crate) const ENDPOINT_REPLY: u8 = 0x73;
    pub(crate) const ACK: u8 = 0x7D;
    pub(crate) const INVALIDATE_MUID: u8 = 0x7E;
    pub(crate) const NAK: u8 = 0x7F;
}

impl Body<'_> {
    /// Returns the Sub-ID#2 that names the message.
    #[must_use]
    pub const fn sub_id(&self) -> u8 {
        match self {
            Body::Discovery(_) => sub::DISCOVERY,
            Body::DiscoveryReply { .. } => sub::DISCOVERY_REPLY,
            Body::EndpointInquiry { .. } => sub::ENDPOINT_INQUIRY,
            Body::EndpointReply { .. } => sub::ENDPOINT_REPLY,
            Body::Ack(_) => sub::ACK,
            Body::InvalidateMuid { .. } => sub::INVALIDATE_MUID,
            Body::Nak(_) => sub::NAK,
            Body::ProfileInquiry => sub::PROFILE_INQUIRY,
            Body::ProfileReply { .. } => sub::PROFILE_REPLY,
            Body::SetProfileOn { .. } => sub::SET_PROFILE_ON,
            Body::SetProfileOff { .. } => sub::SET_PROFILE_OFF,
            Body::ProfileEnabled { .. } => sub::PROFILE_ENABLED,
            Body::ProfileDisabled { .. } => sub::PROFILE_DISABLED,
            Body::ProfileAdded { .. } => sub::PROFILE_ADDED,
            Body::ProfileRemoved { .. } => sub::PROFILE_REMOVED,
            Body::DetailsInquiry { .. } => sub::DETAILS_INQUIRY,
            Body::DetailsReply { .. } => sub::DETAILS_REPLY,
            Body::ProfileData { .. } => sub::PROFILE_DATA,
            Body::PropertyCapabilities(_) => sub::PROPERTY_CAPABILITIES,
            Body::PropertyCapabilitiesReply(_) => sub::PROPERTY_CAPABILITIES_REPLY,
            Body::PropertyGet(_) => sub::PROPERTY_GET,
            Body::PropertyGetReply(_) => sub::PROPERTY_GET_REPLY,
            Body::PropertySet(_) => sub::PROPERTY_SET,
            Body::PropertySetReply(_) => sub::PROPERTY_SET_REPLY,
            Body::Subscription(_) => sub::SUBSCRIPTION,
            Body::SubscriptionReply(_) => sub::SUBSCRIPTION_REPLY,
            Body::Notify(_) => sub::NOTIFY,
            Body::ProcessCapabilities => sub::PROCESS_CAPABILITIES,
            Body::ProcessCapabilitiesReply { .. } => sub::PROCESS_CAPABILITIES_REPLY,
            Body::ReportInquiry { .. } => sub::REPORT_INQUIRY,
            Body::ReportReply(_) => sub::REPORT_REPLY,
            Body::ReportEnd => sub::REPORT_END,
            Body::Unknown { sub_id, .. } => *sub_id,
        }
    }
}

/// Why a SysEx isn't a MIDI-CI message that can be read.
///
/// A responder replies to [`ReadError::Version`] with a
/// [`nak::VERSION_NOT_SUPPORTED`](crate::nak::VERSION_NOT_SUPPORTED) NAK and to
/// [`ReadError::Malformed`] with a [`nak::MALFORMED`](crate::nak::MALFORMED)
/// one, from the header that each carries. It ignores the other errors,
/// because they come before the sender's MUID.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Message, ReadError};
///
/// // A Universal SysEx that isn't MIDI-CI: an Identity Request.
/// assert_eq!(Message::read(0, &[0x7E, 0x7F, 0x06, 0x01]), Err(ReadError::NotCi));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReadError {
    /// A byte has its top bit set, which no SysEx data byte may.
    NotSevenBit,
    /// It isn't MIDI-CI, because it doesn't start with `7E`, a Device ID and
    /// `0D`.
    NotCi,
    /// Its Device ID is one that MIDI-CI reserves, `0x10` to `0x7D`.
    Address(u8),
    /// It's shorter than a MIDI-CI header.
    ShortHeader,
    /// Its version sets a bit that MIDI-CI reserves for a later major
    /// version.
    Version(Header),
    /// It's shorter than its fields say.
    Malformed(Header),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::NotSevenBit => f.write_str("a byte has its top bit set"),
            ReadError::NotCi => f.write_str("not a MIDI-CI message"),
            ReadError::Address(byte) => write!(f, "Device ID {byte:#04X} is reserved"),
            ReadError::ShortHeader => f.write_str("shorter than a MIDI-CI header"),
            ReadError::Version(header) => write!(
                f,
                "version {:#04X} of message {:#04X} sets a reserved bit",
                header.version, header.sub_id
            ),
            ReadError::Malformed(header) => write!(
                f,
                "message {:#04X} is shorter than its fields say",
                header.sub_id
            ),
        }
    }
}

impl core::error::Error for ReadError {}

/// Why a message's bytes can't be written.
///
/// It covers only what the wire can't carry. The rules of MIDI-CI that a
/// message can break and still be written are
/// [`RuleError`](crate::RuleError)'s.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Message, Muid, WriteError};
///
/// let me = Muid::from_random(1);
/// let past = Message::new(0, Address::Channel(16), me, Muid::BROADCAST, Body::ProfileInquiry);
/// assert_eq!(past.write(&mut Vec::new()), Err(WriteError::Address));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WriteError {
    /// A byte has its top bit set, which no SysEx data byte may.
    NotSevenBit,
    /// A value or a length is wider than its field, which is 14 bits for most
    /// counts and lengths and 28 bits for a size.
    TooLong,
    /// A channel past 15.
    Address,
    /// A Reply to Discovery that names function block `0x7F`, which the wire
    /// reads as none.
    FunctionBlock,
    /// The buffer given to [`Message::write_to`] is shorter than the message.
    NoRoom,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WriteError::NotSevenBit => "a byte has its top bit set",
            WriteError::TooLong => "a value or a length is wider than its field",
            WriteError::Address => "a channel past 15",
            WriteError::FunctionBlock => "function block 0x7F, which reads as none",
            WriteError::NoRoom => "the buffer is shorter than the message",
        })
    }
}

impl core::error::Error for WriteError {}
