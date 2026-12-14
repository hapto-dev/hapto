//! The initiator's Property Exchange: the capabilities inquiry, Get, Set and
//! subscriptions, with the replies joined from their chunks, decoded, and
//! timed out.

use alloc::vec::{Drain, Vec};
use core::fmt;
use core::time::Duration;

use super::Initiator;
use crate::message::sub;
use crate::property::assembly::Assembly;
use crate::property::{Chunks, Command, DataError, Header, HeaderError, details, mcoded7, status};
use crate::{Acknowledgement, Address, Body, Message, Muid, PropertyCapabilities, WriteError, nak};

/// How long a request waits for its reply or its next chunk (the common
/// rules for Property Exchange, section 12.2).
const TIMEOUT: Duration = Duration::from_secs(3);

/// How many Subscription messages a device may have under way to the
/// initiator at once, which its capabilities inquiry announces.
const REQUESTS: u8 = 8;

/// The most Subscription messages in several chunks that the initiator
/// follows at once, from every device.
const INCOMING: usize = 32;

/// The most devices whose requests at once the initiator keeps. Past it,
/// the one that announced them first is dropped, and the initiator sends it
/// one request at a time.
const PEERS: usize = 32;

/// The most events that the initiator keeps until
/// [`Initiator::property_events`] hands them out. Past it, the oldest is
/// dropped.
const EVENTS: usize = 1024;

/// The most bytes of data that a reply may carry, decoded, unless
/// [`Initiator::set_data_cap`] gives another cap.
pub(crate) const DATA_CAP: usize = 1 << 20;

/// Returns the most bytes on the wire that data of at most `cap` bytes
/// takes in any encoding: an eighth byte for each seven in Mcoded7, and
/// zlib's framing of data that doesn't compress.
pub(crate) const fn wire_cap(cap: usize) -> usize {
    mcoded7::encoded_len(cap.saturating_add(cap / 4096).saturating_add(16))
}

/// What a request asked for.
///
/// # Examples
///
/// A Get that no device answers fails as a Get:
///
/// ```
/// use core::time::Duration;
/// use hapto_ci::property::Header;
/// use hapto_ci::{Categories, Discovery, Identity, Initiator, Muid, PropertyEvent, PropertyRequest};
///
/// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
/// let mut initiator = Initiator::new(me, 1)?;
/// initiator.get(0, Muid::from_random(2), &Header::request("DeviceInfo"), &mut |_, _: &[u8]| {})?;
/// initiator.set_time(Duration::from_secs(3));
/// initiator.tick(&mut |_, _: &[u8]| {});
/// assert!(matches!(initiator.property_events().next(), Some(PropertyEvent::Failed { kind: PropertyRequest::Get, .. })));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyRequest {
    /// Inquiry: Get Property Data.
    Get,
    /// Inquiry: Set Property Data.
    Set,
    /// A Subscription message that starts or ends a subscription.
    Subscription,
}

impl PropertyRequest {
    /// Returns the Sub-ID#2 of the inquiry.
    const fn sub_id(self) -> u8 {
        match self {
            PropertyRequest::Get => sub::PROPERTY_GET,
            PropertyRequest::Set => sub::PROPERTY_SET,
            PropertyRequest::Subscription => sub::SUBSCRIPTION,
        }
    }
}

/// A whole Property Exchange message from a device: a reply to one of the
/// initiator's requests, or a device's update to a subscription.
///
/// # Examples
///
/// A device's reply to a Get, as the initiator hands it out:
///
/// ```
/// use hapto_ci::property::{Header, status};
/// use hapto_ci::{Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid, PropertyChunk, PropertyEvent, PropertyRequest};
///
/// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
/// let mut initiator = Initiator::new(me, 1)?;
/// let device = Muid::from_random(2);
/// let request = initiator.get(0, device, &Header::request("DeviceInfo"), &mut |_, _: &[u8]| {})?;
/// let chunk = PropertyChunk { request, header: br#"{"status":200}"#, chunks: 1, chunk: 1, data: b"{}" };
/// let mut bytes = Vec::new();
/// Message::new(0, Address::FunctionBlock, device, initiator.muid(), Body::PropertyGetReply(chunk)).write(&mut bytes)?;
/// initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
/// let Some(PropertyEvent::Reply(reply)) = initiator.property_events().next() else { return Err("no reply".into()) };
/// assert_eq!((reply.kind, reply.data.as_slice()), (PropertyRequest::Get, &b"{}"[..]));
/// assert!(reply.succeeded());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PropertyReply {
    /// The device's MUID.
    pub device: Muid,
    /// The request id that the message carried.
    pub request: u8,
    /// What the request asked for, or [`PropertyRequest::Subscription`] for an
    /// update.
    pub kind: PropertyRequest,
    /// The message's header.
    pub header: Header,
    /// The message's data, decoded as its header's `mutualEncoding` says.
    pub data: Vec<u8>,
}

impl PropertyReply {
    /// Returns whether the header's status is a success, `200` to `299`.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.header.status.is_some_and(status::is_success)
    }
}

/// Why a request ended without a reply, or a device's message couldn't be
/// read.
///
/// # Examples
///
/// ```
/// use hapto_ci::PropertyFailure;
///
/// assert_eq!(PropertyFailure::Timeout.to_string(), "no reply came in time");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PropertyFailure {
    /// No reply or next chunk came within three seconds and the waits that
    /// the device asked for.
    Timeout,
    /// The device ended the transaction, or an Invalidate MUID named either
    /// side.
    Ended,
    /// The device refused it with a NAK of this status, one of
    /// [`nak`](crate::nak)'s codes.
    Nak(u8),
    /// A chunk came out of order.
    OutOfSequence,
    /// The device ended the data early, because it was bad.
    Incomplete,
    /// The header can't be read.
    Header(HeaderError),
    /// The data can't be decoded, or is larger than the initiator's cap.
    Data(DataError),
}

impl core::error::Error for PropertyFailure {}

impl fmt::Display for PropertyFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PropertyFailure::Timeout => f.write_str("no reply came in time"),
            PropertyFailure::Ended => f.write_str("the transaction ended"),
            PropertyFailure::Nak(code) => write!(f, "a NAK with status {code:#04X}"),
            PropertyFailure::OutOfSequence => f.write_str("a chunk came out of order"),
            PropertyFailure::Incomplete => f.write_str("the data ended early"),
            PropertyFailure::Header(error) => error.fmt(f),
            PropertyFailure::Data(error) => error.fmt(f),
        }
    }
}

/// What happened in the initiator's Property Exchange, which
/// [`Initiator::property_events`] hands out in order.
///
/// # Examples
///
/// ```
/// use hapto_ci::{PropertyFailure, Muid, PropertyEvent, PropertyRequest};
///
/// let event = PropertyEvent::Failed { device: Muid::from_random(1), request: 3, kind: PropertyRequest::Get, failure: PropertyFailure::Timeout };
/// assert!(matches!(event, PropertyEvent::Failed { request: 3, .. }));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PropertyEvent {
    /// A device's reply to the capabilities inquiry.
    Capabilities {
        /// The device's MUID.
        device: Muid,
        /// What it replied.
        capabilities: PropertyCapabilities,
    },
    /// A reply to a request, whole.
    Reply(PropertyReply),
    /// A device's Subscription message, such as a notify, which the
    /// initiator has replied to.
    Update(PropertyReply),
    /// A request that ended without a reply, or a device's message that
    /// can't be read.
    Failed {
        /// The device's MUID.
        device: Muid,
        /// The request id.
        request: u8,
        /// What the request asked for.
        kind: PropertyRequest,
        /// Why.
        failure: PropertyFailure,
    },
}

/// Why a request can't be sent.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Categories, Discovery, Identity, Initiator, PropertyError};
/// use hapto_ci::property::Header;
///
/// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
/// let mut initiator = Initiator::new(me, 1)?;
/// let device = hapto_ci::Muid::from_random(2);
/// // A device takes one request at a time until it says otherwise.
/// initiator.get(0, device, &Header::request("DeviceInfo"), &mut |_, _: &[u8]| {})?;
/// let second = initiator.get(0, device, &Header::request("ChannelList"), &mut |_, _: &[u8]| {});
/// assert_eq!(second, Err(PropertyError::Busy));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PropertyError {
    /// The device already has as many of the initiator's requests under way
    /// as it takes at once.
    Busy,
    /// The header doesn't fit the device's largest SysEx, or the data needs
    /// more chunks than 14 bits count.
    TooLong,
    /// The data has a byte past 7 bits, which the ASCII encoding can't
    /// carry.
    NotSevenBit,
}

impl fmt::Display for PropertyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PropertyError::Busy => "the device takes no more requests now",
            PropertyError::TooLong => "the request doesn't fit the device's largest SysEx",
            PropertyError::NotSevenBit => {
                "the data has a byte past 7 bits, which ASCII can't carry"
            }
        })
    }
}

impl core::error::Error for PropertyError {}

/// A request that waits for its reply.
#[derive(Debug)]
struct Pending {
    device: Muid,
    request: u8,
    kind: PropertyRequest,
    /// The reply's chunks so far.
    assembly: Option<Assembly>,
    deadline: Duration,
}

/// A device's Subscription message that came in several chunks.
#[derive(Debug)]
struct Incoming {
    device: Muid,
    request: u8,
    assembly: Assembly,
    deadline: Duration,
}

/// The initiator's Property Exchange between calls.
#[derive(Debug)]
pub(super) struct State {
    now: Duration,
    cap: usize,
    pending: Vec<Pending>,
    incoming: Vec<Incoming>,
    /// The requests at once that each device announced.
    theirs: Vec<(Muid, u8)>,
    events: Vec<PropertyEvent>,
    /// The request id that the next request tries first, so that an id
    /// isn't used again soon after its request ended.
    next: u8,
}

mod receive;

impl Default for State {
    fn default() -> State {
        State {
            now: Duration::ZERO,
            cap: DATA_CAP,
            pending: Vec::new(),
            incoming: Vec::new(),
            theirs: Vec::new(),
            events: Vec::new(),
            next: 0,
        }
    }
}

impl State {
    /// Ends every transaction with `device`, as an Invalidate MUID that
    /// names it does.
    pub(super) fn forget(&mut self, device: Muid) {
        let mut ended = Vec::new();
        self.pending.retain(|pending| {
            let keep = pending.device != device;
            if !keep {
                ended.push(failed(pending, PropertyFailure::Ended));
            }
            keep
        });
        for event in ended {
            self.event(event);
        }
        self.incoming.retain(|incoming| incoming.device != device);
        self.theirs.retain(|&(muid, _)| muid != device);
    }

    /// Ends every transaction, as a new MUID of the initiator's own does.
    pub(super) fn forget_all(&mut self) {
        let pending = core::mem::take(&mut self.pending);
        for pending in &pending {
            self.event(failed(pending, PropertyFailure::Ended));
        }
        self.incoming.clear();
        self.theirs.clear();
    }

    /// Keeps `event` for [`Initiator::property_events`], dropping the
    /// oldest past [`EVENTS`].
    fn event(&mut self, event: PropertyEvent) {
        if self.events.len() >= EVENTS {
            self.events.remove(0);
        }
        self.events.push(event);
    }

    /// Keeps the requests at once that `device` announced, dropping the
    /// oldest device's past [`PEERS`].
    fn announced(&mut self, device: Muid, requests: u8) {
        self.theirs.retain(|&(muid, _)| muid != device);
        if self.theirs.len() >= PEERS {
            self.theirs.remove(0);
        }
        self.theirs.push((device, requests));
    }
}

/// Returns the event of a request that failed.
fn failed(pending: &Pending, failure: PropertyFailure) -> PropertyEvent {
    PropertyEvent::Failed {
        device: pending.device,
        request: pending.request,
        kind: pending.kind,
        failure,
    }
}

impl Initiator {
    /// Sends an Inquiry: Property Exchange Capabilities to `device` on
    /// `group`, which MIDI-CI asks an initiator to send before its first
    /// request.
    ///
    /// Until the device replies, the initiator sends it one request at a
    /// time. The reply comes as [`PropertyEvent::Capabilities`].
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn inquire_properties(&mut self, group: u8, device: Muid, out: &mut impl FnMut(u8, &[u8])) {
        let ours = PropertyCapabilities {
            requests: REQUESTS,
            major: 0,
            minor: 0,
        };
        // The inquiry has fields of fixed width, so it can be written.
        let _ = self.send(
            group,
            Address::FunctionBlock,
            device,
            Body::PropertyCapabilities(ours),
            out,
        );
    }

    /// Sends a Get with `header` to `device` on `group`, and returns its
    /// request id.
    ///
    /// The reply comes as [`PropertyEvent::Reply`], its data decoded, or
    /// the failure as [`PropertyEvent::Failed`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::property::Header;
    /// use hapto_ci::{Categories, Discovery, Identity, Initiator, Message, Muid, Body};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// let mut sent = Vec::new();
    /// let request = initiator.get(0, Muid::from_random(2), &Header::request("DeviceInfo"), &mut |_, bytes: &[u8]| sent = bytes.to_vec())?;
    /// let Body::PropertyGet(chunk) = Message::read(0, &sent)?.body else { return Err("not a Get".into()) };
    /// assert_eq!((chunk.request, chunk.header), (request, &br#"{"resource":"DeviceInfo"}"#[..]));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PropertyError::Busy`] when the device has as many requests under
    /// way as it takes, and [`PropertyError::TooLong`] when the header
    /// doesn't fit the device's largest SysEx.
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn get(
        &mut self,
        group: u8,
        device: Muid,
        header: &Header,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<u8, PropertyError> {
        self.request(group, device, PropertyRequest::Get, header, &[], out)
    }

    /// Sends a Set with `header` and `data` to `device` on `group`, in
    /// chunks that fit the device's largest SysEx, and returns its request
    /// id.
    ///
    /// The data is encoded as the header's `mutualEncoding` says. The reply
    /// comes as [`PropertyEvent::Reply`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::property::{Encoding, Header};
    /// use hapto_ci::{Categories, Discovery, Identity, Initiator, Muid, PropertyError};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// let device = Muid::from_random(2);
    /// let mut set = Header::request("X-Tuning");
    /// // ASCII carries only 7-bit bytes.
    /// assert_eq!(initiator.set(0, device, &set, &[0xC3, 0xA9], &mut |_, _: &[u8]| {}), Err(PropertyError::NotSevenBit));
    /// set.mutual_encoding = Some(Encoding::Mcoded7);
    /// let mut sent = 0;
    /// initiator.set(0, device, &set, &[0xC3, 0xA9], &mut |_, _: &[u8]| sent += 1)?;
    /// assert_eq!(sent, 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PropertyError::Busy`] and [`PropertyError::TooLong`], as
    /// [`Initiator::get`] returns them, and [`PropertyError::NotSevenBit`]
    /// when the data has a byte past 7 bits and the header names no encoding
    /// or ASCII. Nothing is sent then.
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn set(
        &mut self,
        group: u8,
        device: Muid,
        header: &Header,
        data: &[u8],
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<u8, PropertyError> {
        let encoded = header.mutual_encoding.unwrap_or_default().encode(data);
        self.request(group, device, PropertyRequest::Set, header, &encoded, out)
    }

    /// Starts a subscription to the resource that `header` names on
    /// `device`, and returns the request id.
    ///
    /// The header's command is set to `start`. The reply's header carries
    /// the subscription's id, and each update comes as
    /// [`PropertyEvent::Update`], which the initiator has replied to. An
    /// update whose command is `notify` asks for a Get of the resource, and
    /// one whose command is `end` says that the device ended the
    /// subscription.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::property::{Command, Header};
    /// use hapto_ci::{Body, Categories, Discovery, Identity, Initiator, Message, Muid};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// let mut sent = Vec::new();
    /// initiator.subscribe(0, Muid::from_random(2), &Header::request("ChannelList"), &mut |_, bytes: &[u8]| sent = bytes.to_vec())?;
    /// let Body::Subscription(chunk) = Message::read(0, &sent)?.body else { return Err("not a Subscription message".into()) };
    /// assert_eq!(Header::read(chunk.header)?.command, Some(Command::Start));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PropertyError::Busy`] and [`PropertyError::TooLong`], as
    /// [`Initiator::get`] returns them.
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn subscribe(
        &mut self,
        group: u8,
        device: Muid,
        header: &Header,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<u8, PropertyError> {
        let mut start = header.clone();
        start.command = Some(Command::Start);
        self.request(
            group,
            device,
            PropertyRequest::Subscription,
            &start,
            &[],
            out,
        )
    }

    /// Ends the subscription `subscribe_id` on `device`, and returns the
    /// request id. The device's reply comes as [`PropertyEvent::Reply`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::property::{Command, Header};
    /// use hapto_ci::{Body, Categories, Discovery, Identity, Initiator, Message, Muid};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// let mut sent = Vec::new();
    /// initiator.end_subscription(0, Muid::from_random(2), "sub1", &mut |_, bytes: &[u8]| sent = bytes.to_vec())?;
    /// let Body::Subscription(chunk) = Message::read(0, &sent)?.body else { return Err("not a Subscription message".into()) };
    /// let end = Header::read(chunk.header)?;
    /// assert_eq!((end.command, end.subscribe_id.as_deref()), (Some(Command::End), Some("sub1")));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`PropertyError::Busy`] and [`PropertyError::TooLong`], as
    /// [`Initiator::get`] returns them.
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn end_subscription(
        &mut self,
        group: u8,
        device: Muid,
        subscribe_id: &str,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<u8, PropertyError> {
        let mut end = Header::subscription(Command::End);
        end.subscribe_id = Some(subscribe_id.into());
        self.request(group, device, PropertyRequest::Subscription, &end, &[], out)
    }

    /// Sets the time, as a duration since any fixed start, which Property
    /// Exchange's timeouts read, as
    /// [`Responder::set_time`](crate::Responder::set_time) does for a
    /// responder. A time before the last one set is ignored, so a clock
    /// that goes back ends nothing early.
    ///
    /// # Examples
    ///
    /// ```
    /// use core::time::Duration;
    /// use hapto_ci::property::Header;
    /// use hapto_ci::{Categories, Discovery, Identity, Initiator, Muid};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// initiator.set_time(Duration::from_secs(10));
    /// initiator.get(0, Muid::from_random(2), &Header::request("DeviceInfo"), &mut |_, _: &[u8]| {})?;
    /// // The Get waits three seconds from 10, whatever time comes later.
    /// initiator.set_time(Duration::from_secs(1));
    /// initiator.set_time(Duration::from_millis(12_999));
    /// initiator.tick(&mut |_, _: &[u8]| {});
    /// assert_eq!(initiator.property_events().count(), 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn set_time(&mut self, now: Duration) {
        self.property.now = self.property.now.max(now);
    }

    /// Sets the most bytes of data that a reply may carry, decoded, and
    /// inflate to. A reply past it fails with [`DataError::TooLarge`]. 1 MiB
    /// by default. The initiator keeps a little more than this of a reply's
    /// encoded data while it comes, because Mcoded7 adds a byte for each
    /// seven.
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn set_data_cap(&mut self, bytes: usize) {
        self.property.cap = bytes;
    }

    /// Ends each request whose reply hasn't come in time, with a NAK that
    /// says so to the device, and a [`PropertyFailure::Timeout`].
    ///
    /// A host calls it once a tick, after [`Initiator::set_time`].
    ///
    /// # Examples
    ///
    /// ```
    /// use core::time::Duration;
    /// use hapto_ci::property::Header;
    /// use hapto_ci::{Categories, Discovery, PropertyFailure, Identity, Initiator, Muid, PropertyEvent};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// initiator.get(0, Muid::from_random(2), &Header::request("DeviceInfo"), &mut |_, _: &[u8]| {})?;
    /// initiator.set_time(Duration::from_secs(3));
    /// let mut sent = 0;
    /// initiator.tick(&mut |_, _: &[u8]| sent += 1);
    /// assert_eq!(sent, 1);
    /// assert!(matches!(initiator.property_events().next(), Some(PropertyEvent::Failed { failure: PropertyFailure::Timeout, .. })));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn tick(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        let now = self.property.now;
        let mut expired = Vec::new();
        let mut events = Vec::new();
        self.property.pending.retain(|pending| {
            let alive = pending.deadline > now;
            if !alive {
                events.push(failed(pending, PropertyFailure::Timeout));
                let last = pending
                    .assembly
                    .as_ref()
                    .map_or(0, |assembly| assembly.last);
                expired.push((pending.device, pending.kind.sub_id(), pending.request, last));
            }
            alive
        });
        for event in events {
            self.property.event(event);
        }
        self.property
            .incoming
            .retain(|incoming| incoming.deadline > now);
        let group = self.discovered.first().map_or(0, |device| device.group);
        for (device, original, request, last) in expired {
            let group = self
                .discovered
                .iter()
                .find(|known| known.muid == device)
                .map_or(group, |known| known.group);
            let timeout = Acknowledgement {
                original,
                status: nak::TIMEOUT,
                details: details(request, last),
                ..Acknowledgement::default()
            };
            // A NAK has fields of fixed width, so it can be written.
            let _ = self.send(
                group,
                Address::FunctionBlock,
                device,
                Body::Nak(timeout),
                out,
            );
        }
    }

    /// Hands out what happened in Property Exchange since the last call, in
    /// order.
    ///
    /// A host calls it once a tick. The initiator keeps at most 1,024 events
    /// between calls, and drops the oldest past that. With the `pe` feature
    /// on, the initiator replies to a device's Property Exchange messages
    /// and keeps their events even when its host asked for none, as one that
    /// uses only Profile Configuration does in a build where another crate
    /// turned the feature on.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid, PropertyCapabilities, PropertyEvent};
    ///
    /// let me = Discovery { identity: Identity::default(), categories: Categories::PROPERTY_EXCHANGE, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 1)?;
    /// let device = Muid::from_random(2);
    /// initiator.inquire_properties(0, device, &mut |_, _: &[u8]| {});
    /// let theirs = PropertyCapabilities { requests: 4, major: 0, minor: 0 };
    /// let mut bytes = Vec::new();
    /// Message::new(0, Address::FunctionBlock, device, initiator.muid(), Body::PropertyCapabilitiesReply(theirs)).write(&mut bytes)?;
    /// initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    /// let events: Vec<PropertyEvent> = initiator.property_events().collect();
    /// assert_eq!(events, [PropertyEvent::Capabilities { device, capabilities: theirs }]);
    /// assert_eq!(initiator.property_events().count(), 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn property_events(&mut self) -> Drain<'_, PropertyEvent> {
        self.property.events.drain(..)
    }

    /// Sends a request, in chunks, and keeps it until its reply comes.
    fn request(
        &mut self,
        group: u8,
        device: Muid,
        kind: PropertyRequest,
        header: &Header,
        data: &[u8],
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<u8, PropertyError> {
        let theirs = self
            .property
            .theirs
            .iter()
            .find(|&&(muid, _)| muid == device)
            .map_or(1, |&(_, requests)| requests.max(1));
        let used: Vec<u8> = self
            .property
            .pending
            .iter()
            .filter(|pending| pending.device == device)
            .map(|pending| pending.request)
            .collect();
        if used.len() >= usize::from(theirs) {
            return Err(PropertyError::Busy);
        }
        let next = self.property.next;
        let request = (0..=0x7F_u8)
            .map(|offset| next.wrapping_add(offset) & 0x7F)
            .find(|request| !used.contains(request))
            .ok_or(PropertyError::Busy)?;
        let mut line = Vec::new();
        header.write(&mut line);
        // A device that supports Property Exchange takes at least 512 bytes.
        let theirs_max = self
            .discovered
            .iter()
            .find(|known| known.muid == device)
            .map_or(512, |known| known.device.max_sysex);
        let chunks =
            Chunks::new(request, &line, data, theirs_max).map_err(|_| PropertyError::TooLong)?;
        // Every chunk is written before the first goes out, so a request
        // that can't be written sends nothing.
        let mut written = Vec::new();
        for chunk in chunks {
            let body = match kind {
                PropertyRequest::Get => Body::PropertyGet(chunk),
                PropertyRequest::Set => Body::PropertySet(chunk),
                PropertyRequest::Subscription => Body::Subscription(chunk),
            };
            let mut bytes = Vec::new();
            Message::new(group, Address::FunctionBlock, self.muid, device, body)
                .write(&mut bytes)
                .map_err(|error| match error {
                    WriteError::NotSevenBit => PropertyError::NotSevenBit,
                    _ => PropertyError::TooLong,
                })?;
            written.push(bytes);
        }
        for bytes in &written {
            out(group, bytes);
        }
        self.property.next = request.wrapping_add(1) & 0x7F;
        let deadline = self.property.now.saturating_add(TIMEOUT);
        self.property.pending.push(Pending {
            device,
            request,
            kind,
            assembly: None,
            deadline,
        });
        Ok(request)
    }
}
