//! The responder's Property Exchange: the capabilities, Get, Set and
//! Subscription, chunked each way, the resources that a device's
//! configuration, offers, programs and controllers give, and the timeouts.
//!
//! A Get gets its whole reply at once, and a Subscription message from an
//! initiator comes in one chunk, so only a Set that comes in several chunks
//! stays under way between calls, beside the responder's own Subscription
//! messages that wait for their replies. A Set ends when its last chunk
//! comes, when a chunk comes out of order, when the initiator ends it, when
//! no chunk comes for three seconds, or when an Invalidate MUID names either
//! side. A subscription ends when its initiator ends it, when an Invalidate
//! MUID names either side, or when the initiator refuses a notify or doesn't
//! reply to it in time, which the responder follows with an end of its own.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use super::{Device, Responder};
use crate::message::sub;
use crate::property::{Chunks, Encoding, Header, HeaderError, status};
use crate::{
    Acknowledgement, Address, Body, Message, Muid, Offer, PropertyCapabilities, PropertyChunk, ack,
};

mod controller_lists;
mod controllers;
mod programs;
mod resources;
mod set;
mod subscriptions;

pub use controllers::{
    ControllerBuilder, ControllerEntry, ControllerMessage, Controllers, TypeHint, Usage, step_value,
};
pub use programs::{BankPc, ProgramBuilder, ProgramEntry, Programs};

/// How long a transaction waits for its next message (the common rules for
/// Property Exchange, section 12.2).
pub(crate) const TIMEOUT: Duration = Duration::from_secs(3);

/// The most initiators whose requests at once the responder keeps. Past it,
/// the one that announced them first is dropped, and the responder sends it
/// one Subscription message at a time.
const PEERS: usize = 32;

/// What a responder's Property Exchange serves, beside what its
/// [`Config`](crate::Config) already says.
///
/// The responder serves seven resources from it and from the device's
/// offers, programs and controllers: `ResourceList`, `DeviceInfo`,
/// `ChannelList`, `ProgramList`, `ChCtrlList`, `AllCtrlList` and
/// `CtrlMapList`. An initiator can subscribe to `ChannelList`, `ProgramList`
/// and the first two lists of controllers, and none of them can be set.
///
/// - `DeviceInfo` gives the configuration's identity, the names here and the
///   product instance id, if any, as its serial number.
/// - `ChannelList` has an entry for each channel at which the device offers a
///   profile that is on, from its first group. A profile that plays on more
///   than one channel has its Manager Channel there, and a cluster of the
///   channels after it. A profile at a group or the function block covers
///   every channel, so it adds no entry. While the device lists a program,
///   the entry at channel 1 names the current program, if any, and links to
///   `ProgramList`. With no profile on at a channel, that entry is the
///   device's in MIDI's Mode 1, Omni On, with a cluster of the group's 16
///   channels, and it is the only entry.
/// - `ProgramList` lists the device's [`Programs`] while it has any, as one
///   collection whose `resId` is `programs`. A Get or a subscription without
///   that `resId` gets status 400, and one with another `resId` 404. A Get
///   may ask for a page with `offset` and `limit`, and its reply carries
///   `totalCount`. When the device stops listing programs, the responder
///   ends each subscription to it.
/// - `ChCtrlList` lists the device's [`Controllers`] while it has any, as one
///   collection whose `resId` is `controllers`, which `ChannelList`'s entry
///   at channel 1 links to, and links again with the `role` `cluster` when
///   that entry has a cluster. It lists those that apply on channel 1 of the
///   first group. `AllCtrlList` lists each of them on every channel that the
///   device uses on the responder's groups, and that the controller applies
///   on ([`ControllerBuilder::only_on`]). `CtrlMapList` lists the labels of a
///   controller's values, by the `ctrlMapId` of its entry. Both lists of
///   controllers come in order of priority, and name a message once unless
///   one entry only sends it and the other only reads it, the first that
///   the device listed kept. When the device stops listing controllers, the
///   responder ends each subscription to the first two.
///
/// The responder reads the device's programs and controllers for a Get of
/// `ResourceList` or `ChannelList`, its programs for a Get of `ProgramList`,
/// its controllers for a Get of a controller list, the list's own at the
/// start of a subscription, and both at each tick while an initiator
/// subscribes to any resource. A tick without a subscriber reads neither.
///
/// A reply to a Get carries at most [`max_data`](Self::max_data) bytes of
/// data, and one that would carry more gets status 413.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Categories, Config, Identity, PropertyExchange, Responder};
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0] };
/// let mut config = Config::new(identity);
/// config.property_exchange = Some(PropertyExchange::new("Example", "Pianos", "Upright", "0.1.0"));
/// let responder = Responder::new(config, 0x5EED)?;
/// assert!(responder.config().property_exchange.is_some());
/// # Ok::<(), hapto_ci::ConfigError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PropertyExchange {
    /// The manufacturer's name, which `DeviceInfo` gives.
    pub manufacturer: String,
    /// The product family's name, which `DeviceInfo` gives.
    pub family: String,
    /// The model's name, which `DeviceInfo` gives.
    pub model: String,
    /// The version's name, which `DeviceInfo` gives.
    pub version: String,
    /// How many requests of its own that come in several chunks each
    /// initiator may have under way at once, 1 to 127, which the reply to
    /// the capabilities inquiry gives. A further one gets status 343. 4 by
    /// default.
    pub requests: u8,
    /// The most bytes of data, as encoded, that a reply to a Get carries,
    /// or `None` when only the count of chunks that a reply can take limits
    /// it. A Get of more gets status 413, so a device whose replies wait in
    /// a queue of its own can refuse one that wouldn't fit it. `None` by
    /// default.
    pub max_data: Option<usize>,
}

impl PropertyExchange {
    /// Returns what `DeviceInfo` names, each at least one character, with the
    /// other fields' defaults.
    #[must_use]
    pub fn new(manufacturer: &str, family: &str, model: &str, version: &str) -> PropertyExchange {
        PropertyExchange {
            manufacturer: manufacturer.into(),
            family: family.into(),
            model: model.into(),
            version: version.into(),
            requests: 4,
            max_data: None,
        }
    }

    /// Returns whether `DeviceInfo`'s rules and the wire allow the fields: no
    /// name empty, and 1 to 127 requests.
    pub(super) fn fits(&self) -> bool {
        let named = [&self.manufacturer, &self.family, &self.model, &self.version]
            .iter()
            .all(|name| !name.is_empty());
        named && (1..=0x7F).contains(&self.requests)
    }
}

/// A resource that the responder serves, besides `ResourceList`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resource {
    DeviceInfo,
    ChannelList,
    ProgramList,
    ChCtrlList,
    AllCtrlList,
    CtrlMapList,
}

impl Resource {
    /// Returns the resource that `name` names, or `None` for one that the
    /// responder doesn't serve. Names are case-sensitive.
    fn from_name(name: &str) -> Option<Resource> {
        match name {
            "DeviceInfo" => Some(Resource::DeviceInfo),
            "ChannelList" => Some(Resource::ChannelList),
            "ProgramList" => Some(Resource::ProgramList),
            "ChCtrlList" => Some(Resource::ChCtrlList),
            "AllCtrlList" => Some(Resource::AllCtrlList),
            "CtrlMapList" => Some(Resource::CtrlMapList),
            _ => None,
        }
    }
}

/// A message of Property Exchange that the responder sends.
#[derive(Clone, Copy, Debug)]
enum Kind {
    GetReply,
    SetReply,
    Subscription,
    SubscriptionReply,
}

impl Kind {
    /// Returns the body of this kind that carries `chunk`.
    fn body(self, chunk: PropertyChunk<'_>) -> Body<'_> {
        match self {
            Kind::GetReply => Body::PropertyGetReply(chunk),
            Kind::SetReply => Body::PropertySetReply(chunk),
            Kind::Subscription => Body::Subscription(chunk),
            Kind::SubscriptionReply => Body::SubscriptionReply(chunk),
        }
    }
}

/// Why a request is refused: its status, and the text for a person.
type Refusal = (u16, &'static str);

/// The responder's Property Exchange between calls.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The time that [`Responder::set_time`] last gave.
    now: Duration,
    inbound: Vec<set::Inbound>,
    subscriptions: Vec<subscriptions::Subscription>,
    /// The number of the last subscription started, from which the next
    /// one's id comes.
    started: u32,
    /// The `ChannelList` as its subscribers last heard of it, and the offers
    /// that it came from.
    channel_list: Vec<u8>,
    channel_offers: Vec<Offer>,
    /// The programs and the current one as the last read found them, which
    /// `channel_list` was built from.
    programs: Programs,
    /// The room that a tick reads the programs into, which keeps the strings
    /// of an earlier read.
    fresh: Programs,
    /// The controllers as the last read found them, and the room that a
    /// tick reads them into.
    controllers: Controllers,
    fresh_controllers: Controllers,
    /// The requests at once that each initiator announced.
    theirs: Vec<(Muid, u8)>,
    sent: Vec<subscriptions::Sent>,
}

impl State {
    /// Ends every transaction and subscription with `muid`, which an
    /// Invalidate MUID names.
    pub(super) fn forget(&mut self, muid: Muid) {
        self.inbound.retain(|inbound| inbound.from != muid);
        self.subscriptions
            .retain(|subscription| subscription.to != muid);
        self.sent.retain(|sent| sent.to != muid);
        self.theirs.retain(|&(theirs, _)| theirs != muid);
    }

    /// Ends every transaction and subscription, as a new MUID of the
    /// responder's own does.
    pub(super) fn forget_all(&mut self) {
        self.inbound.clear();
        self.subscriptions.clear();
        self.sent.clear();
        self.theirs.clear();
    }

    /// Returns the time `wait` from now.
    fn after(&self, wait: Duration) -> Duration {
        self.now.saturating_add(wait)
    }

    /// Marks each subscriber of `resource` as one to tell of a change.
    fn mark(&mut self, resource: Resource) {
        for subscription in &mut self.subscriptions {
            if subscription.resource == resource {
                subscription.changed = true;
            }
        }
    }
}

/// Checks that a request of `ProgramList` with `header` names the one
/// collection that the device's `programs` make, or returns why not. A device
/// without programs serves no `ProgramList`.
fn program_collection(header: &Header, programs: &Programs) -> Result<(), Refusal> {
    if programs.is_empty() {
        return Err((status::NOT_FOUND, "The device has no such resource."));
    }
    match header.res_id.as_deref() {
        None => Err((
            status::BAD_REQUEST,
            "ProgramList needs a resId, which ChannelList's link names.",
        )),
        Some(resources::PROGRAMS) => Ok(()),
        Some(_) => Err((
            status::NOT_FOUND,
            "The device has no such program collection.",
        )),
    }
}

/// Returns whether a Sub-ID#2 is one of Property Exchange's.
const fn is_property(sub_id: u8) -> bool {
    matches!(sub_id, 0x30..=0x3F)
}

/// Returns the refusal of a header that can't be read.
fn unreadable(error: HeaderError) -> Refusal {
    match error {
        HeaderError::Encoding => (
            status::UNSUPPORTED_ENCODING,
            "The device doesn't support that encoding.",
        ),
        _ => (
            status::BAD_REQUEST,
            "The header isn't one that the device can read.",
        ),
    }
}

impl Responder {
    /// Sets the time, as a duration since any fixed start, which Property
    /// Exchange's timeouts read.
    ///
    /// A host calls it before each [`Responder::tick`] with a clock that
    /// never goes back, and a test with the time that it wants. A
    /// transaction counts its three seconds from the time last set, and
    /// [`Responder::tick`] ends one whose time is up. Until the first call
    /// the time is zero, so nothing times out. A time before the last one
    /// set is ignored, so a clock that goes back ends nothing early.
    ///
    /// # Examples
    ///
    /// A Set whose second chunk never comes ends three seconds after its
    /// first:
    ///
    /// ```
    /// use core::time::Duration;
    /// use hapto_ci::{Address, Body, Config, Device, Identity, Message, Muid, Offer, ProfileChange, PropertyChunk, PropertyExchange, Responder, nak};
    ///
    /// struct Silent;
    ///
    /// impl Device for Silent {
    ///     fn offers(&self, _: &mut Vec<Offer>) {}
    ///     fn set_profile(&mut self, _: &ProfileChange) {}
    /// }
    ///
    /// let mut config = Config::new(Identity::default());
    /// config.property_exchange = Some(PropertyExchange::new("Example", "Pianos", "Upright", "0.1.0"));
    /// let mut responder = Responder::new(config, 1)?;
    /// responder.set_time(Duration::from_secs(10));
    /// let first = PropertyChunk { request: 1, header: br#"{"resource":"X-Tuning"}"#, chunks: 2, chunk: 1, data: b"[" };
    /// let mut bytes = Vec::new();
    /// Message::new(0, Address::FunctionBlock, Muid::from_random(2), responder.muid(), Body::PropertySet(first)).write(&mut bytes)?;
    /// responder.receive(0, &bytes, &mut Silent, &mut |_, _: &[u8]| {});
    /// responder.set_time(Duration::from_secs(13));
    /// let mut sent = Vec::new();
    /// responder.tick(&Silent, &mut |_, bytes: &[u8]| sent = bytes.to_vec());
    /// let Body::Nak(timeout) = Message::read(0, &sent)?.body else { return Err("not a NAK".into()) };
    /// assert_eq!(timeout.status, nak::TIMEOUT);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub fn set_time(&mut self, now: Duration) {
        self.property.now = self.property.now.max(now);
    }

    /// Replies to a Property Exchange message for a device that supports
    /// it, and returns whether the message was one.
    pub(super) fn property<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> bool {
        if self.config.property_exchange.is_none() {
            return false;
        }
        match message.body {
            Body::PropertyCapabilities(theirs) => self.capabilities(message, theirs, out),
            Body::PropertyGet(chunk) => self.get(message, &chunk, device, out),
            Body::PropertySet(chunk) => self.set(message, &chunk, out),
            Body::Subscription(chunk) => self.subscription(message, &chunk, device, out),
            Body::SubscriptionReply(chunk) => self.answered(message.source, &chunk, out),
            Body::Notify(chunk) => self.notified(message.source, &chunk),
            Body::Ack(acknowledgement) if is_property(acknowledgement.original) => {
                self.acknowledged(message.source, &acknowledgement);
            }
            Body::Nak(refusal) if is_property(refusal.original) => {
                self.refused(message.source, &refusal, out);
            }
            _ => return false,
        }
        true
    }

    /// Ends what the responder's Property Exchange waits for whose time is
    /// up, and tells each subscriber of a resource that changed. Called at
    /// the end of each tick.
    pub(super) fn property_tick<D: Device + ?Sized>(
        &mut self,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if self.config.property_exchange.is_none() {
            return;
        }
        self.expire_sets(out);
        self.expire_sent(out);
        self.follow_lists(device, out);
        self.notify_subscribers(out);
    }

    /// Replies to an Inquiry: Property Exchange Capabilities, and keeps how
    /// many requests at once the initiator takes.
    fn capabilities(
        &mut self,
        message: &Message<'_>,
        theirs: PropertyCapabilities,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let from = message.source;
        let property = &mut self.property;
        property.theirs.retain(|&(muid, _)| muid != from);
        if property.theirs.len() >= PEERS {
            property.theirs.remove(0);
        }
        property.theirs.push((from, theirs.requests));
        let requests = self
            .config
            .property_exchange
            .as_ref()
            .map_or(1, |pe| pe.requests);
        // MIDI-CI's Table 31 gives version 0.0 to the common rules for
        // Property Exchange 1.0 and 1.1, and lists no other version.
        let ours = PropertyCapabilities {
            requests,
            major: 0,
            minor: 0,
        };
        let reply = self.reply_to(
            message,
            Address::FunctionBlock,
            Body::PropertyCapabilitiesReply(ours),
        );
        self.emit(&reply, out);
    }

    /// Replies to a Get with the resource's data, or with why it can't.
    fn get<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        chunk: &PropertyChunk<'_>,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        // The reports of what the device changed go out first, and the
        // offers are fresh for `ChannelList`.
        self.tick(device, out);
        let reply = Header::read(chunk.header)
            .map_err(unreadable)
            .and_then(|header| self.get_data(&header, device));
        match reply {
            Ok((header, data)) => {
                let to = (message.group, message.source);
                self.send_property(to, Kind::GetReply, chunk.request, &header, &data, out);
            }
            Err(refusal) => {
                self.refuse_property(message, Kind::GetReply, chunk.request, refusal, out)
            }
        }
    }

    /// Returns the reply's header and data for a Get with `header`.
    fn get_data<D: Device + ?Sized>(
        &self,
        header: &Header,
        device: &D,
    ) -> Result<(Header, Vec<u8>), Refusal> {
        if header.flow_control {
            return Err((
                status::FLOW_CONTROL_NOT_SUPPORTED,
                "The device doesn't support flow control.",
            ));
        }
        let name = header
            .resource
            .as_deref()
            .ok_or((status::BAD_REQUEST, "The header names no resource."))?;
        let mut programs = Programs::new();
        let mut controllers = Controllers::new();
        let mut total = None;
        let json = match (name, Resource::from_name(name)) {
            ("ResourceList", _) => {
                device.programs(&mut programs);
                device.controllers(&mut controllers);
                resources::resource_list(!programs.is_empty(), &controllers)
            }
            (_, Some(Resource::DeviceInfo)) => resources::device_info(&self.config),
            (_, Some(Resource::ChannelList)) => {
                device.programs(&mut programs);
                device.controllers(&mut controllers);
                let has_controllers = !controllers.is_empty();
                resources::channel_list(&self.config, &self.offers, &programs, has_controllers)
            }
            (_, Some(Resource::ChCtrlList)) => {
                device.controllers(&mut controllers);
                controller_lists::collection(header, &controllers)?;
                controller_lists::channel_controllers(&self.config, &controllers)
            }
            (_, Some(Resource::AllCtrlList)) => {
                device.controllers(&mut controllers);
                controller_lists::listed(&controllers)?;
                controller_lists::all_controllers(&self.config, &controllers)
            }
            (_, Some(Resource::CtrlMapList)) => {
                device.controllers(&mut controllers);
                controller_lists::ctrl_map(header, &controllers)?
            }
            (_, Some(Resource::ProgramList)) => {
                device.programs(&mut programs);
                program_collection(header, &programs)?;
                let page = resources::page(programs.len(), header.offset, header.limit);
                total = Some(u32::try_from(programs.len()).unwrap_or(u32::MAX));
                resources::program_list(programs.as_slice().get(page).unwrap_or_default())
            }
            (_, None) => {
                return Err((status::NOT_FOUND, "The device has no such resource."));
            }
        };
        let encoding = header.mutual_encoding.unwrap_or(Encoding::Ascii);
        let mut reply = Header::reply(status::OK);
        // A reply of a list that can be paged carries how many entries the
        // whole list has, with a page or without (the common rules for
        // Property Exchange, section 8.6.2).
        reply.total_count = total;
        // A reply repeats the encoding that its request named (the common
        // rules for Property Exchange, Table 14).
        reply.mutual_encoding = header.mutual_encoding;
        Ok((reply, encoding.encode(&json)))
    }

    /// Ends the Set `request` from `from`, which a NAK or a Notify that ends
    /// it names.
    fn end_set(&mut self, from: Muid, request: u8) {
        self.property
            .inbound
            .retain(|inbound| inbound.from != from || inbound.request != request);
    }

    /// Follows an initiator's Reply to Subscription to one of the
    /// responder's Subscription messages. A notify whose reply has an error
    /// status ends its subscription.
    fn answered(&mut self, from: Muid, chunk: &PropertyChunk<'_>, out: &mut impl FnMut(u8, &[u8])) {
        let refused = Header::read(chunk.header)
            .ok()
            .and_then(|header| header.status)
            .is_some_and(|code| !status::is_success(code));
        self.end_sent(from, chunk.request, refused, out);
    }

    /// Follows a Notify, which MIDI-CI keeps for devices of earlier versions:
    /// status 144 ends a Set, 408 times it out, and 100 asks for three
    /// seconds more (the common rules for Property Exchange, section 12).
    fn notified(&mut self, from: Muid, chunk: &PropertyChunk<'_>) {
        let Ok(header) = Header::read(chunk.header) else {
            return;
        };
        match header.status {
            Some(144 | 408) => self.end_set(from, chunk.request),
            Some(100) => self.wait_longer(from, sub::PROPERTY_SET, chunk.request, TIMEOUT),
            _ => {}
        }
    }

    /// Follows an ACK from an initiator: a Timeout Wait gives what it names
    /// longer to come.
    fn acknowledged(&mut self, from: Muid, acknowledgement: &Acknowledgement<'_>) {
        if acknowledgement.status == ack::TIMEOUT_WAIT {
            let wait =
                Duration::from_millis(100).saturating_mul(u32::from(acknowledgement.status_data));
            let request = acknowledgement.details[0];
            self.wait_longer(from, acknowledgement.original, request, wait);
        }
    }

    /// Follows a NAK from an initiator, which ends the Set or the
    /// responder's Subscription message that it names. A notify that is
    /// refused ends its subscription.
    fn refused(
        &mut self,
        from: Muid,
        refusal: &Acknowledgement<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let request = refusal.details[0];
        match refusal.original {
            sub::PROPERTY_SET => self.end_set(from, request),
            sub::SUBSCRIPTION => self.end_sent(from, request, true, out),
            _ => {}
        }
    }

    /// Adds `wait` to the time that the transaction `request` with `from`
    /// has: an initiator's Set, if `original` is a Set's Sub-ID#2, or a
    /// Subscription message of the responder's own, if it is a Subscription
    /// message's.
    fn wait_longer(&mut self, from: Muid, original: u8, request: u8, wait: Duration) {
        let property = &mut self.property;
        let deadline = match original {
            sub::PROPERTY_SET => property
                .inbound
                .iter_mut()
                .find(|inbound| inbound.from == from && inbound.request == request)
                .map(|inbound| &mut inbound.deadline),
            sub::SUBSCRIPTION => property
                .sent
                .iter_mut()
                .find(|sent| sent.to == from && sent.request == request)
                .map(|sent| &mut sent.deadline),
            _ => None,
        };
        if let Some(deadline) = deadline {
            *deadline = deadline.saturating_add(wait);
        }
    }

    /// Sends a message with `header` and `data` to the initiator `to` on
    /// its group, in chunks that fit the initiator's largest SysEx. A reply
    /// that can't be cut into chunks, or whose data is past the configured
    /// [`max_data`](PropertyExchange::max_data), goes out with status 413
    /// instead.
    fn send_property(
        &mut self,
        (group, to): (u8, Muid),
        kind: Kind,
        request: u8,
        header: &Header,
        data: &[u8],
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let mut line = Vec::new();
        header.write(&mut line);
        let limit = u32::try_from(self.limit(to)).unwrap_or(u32::MAX);
        let mut data = data;
        let most = self
            .config
            .property_exchange
            .as_ref()
            .and_then(|pe| pe.max_data)
            .unwrap_or(usize::MAX);
        if data.len() > most || Chunks::new(request, &line, data, limit).is_err() {
            let mut too_large = Header::reply(status::PAYLOAD_TOO_LARGE);
            too_large.message = Some("The data is too large to send.".into());
            line.clear();
            too_large.write(&mut line);
            data = &[];
        }
        // A reply without data fits any SysEx that MIDI-CI allows.
        let Ok(chunks) = Chunks::new(request, &line, data, limit) else {
            return;
        };
        for chunk in chunks {
            let message = Message::new(
                group,
                Address::FunctionBlock,
                self.muid,
                to,
                kind.body(chunk),
            );
            self.emit(&message, out);
        }
    }

    /// Sends a reply without data to `message`, with the status and text of
    /// `refusal`.
    fn refuse_property(
        &mut self,
        message: &Message<'_>,
        kind: Kind,
        request: u8,
        (code, text): Refusal,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let mut header = Header::reply(code);
        header.message = Some(text.into());
        let to = (message.group, message.source);
        self.send_property(to, kind, request, &header, &[], out);
    }
}
