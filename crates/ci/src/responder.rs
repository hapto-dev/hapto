//! A responder, which replies to MIDI-CI for one device.
//!
//! [`Responder::receive`] reads each SysEx that reaches the device, and
//! replies to management, Profile Configuration and Process Inquiry. It
//! refuses the rest with a NAK. The [`Device`] lists the profiles that it
//! offers and turns them on and off, and the responder keeps the last list
//! that it read, so that [`Responder::tick`] can report what changed since.
//!
//! With the `pe` feature it also replies to Property Exchange, for a device
//! whose [`Config`] names what it serves.

use alloc::vec::Vec;
use core::mem;

use crate::message::sub;
use crate::muid::Renewal;
use crate::rules::broadcast_allowed;
use crate::{
    Acknowledgement, Address, Body, Categories, Discovery, Header, Message, Muid, ProfileId,
    PropertyChunk, ReadError, nak,
};

mod device;
mod peers;
mod process;
mod profiles;
#[cfg(feature = "pe")]
mod property;

pub use device::{Config, ConfigError, Device, Offer, ProfileChange};
#[cfg(feature = "pe")]
pub use property::{
    BankPc, ControllerBuilder, ControllerEntry, ControllerMessage, Controllers, ProgramBuilder,
    ProgramEntry, Programs, PropertyExchange, TypeHint, Usage, step_value,
};

/// How many of the MUIDs that it sent a Discovery from a responder keeps, so
/// that it can tell the echo of each Discovery.
const ANNOUNCED: usize = 4;

/// Lists that a responder reuses, so that it allocates only while they grow.
#[derive(Debug, Default)]
struct Scratch {
    bytes: Vec<u8>,
    data: Vec<u8>,
    offers: Vec<Offer>,
    places: Vec<(u8, Address)>,
    enabled: Vec<ProfileId>,
    disabled: Vec<ProfileId>,
}

/// Replies to MIDI-CI for one device: management, Profile Configuration and
/// Process Inquiry.
///
/// It replies to:
///
/// - a Discovery, with the device's [`Config`], on the Discovery's group;
/// - an Inquiry: Endpoint Information, with the product instance id;
/// - a Profile Inquiry at a channel, a group or the function block, in the
///   order that the common rules for profiles give;
/// - Set Profile On and Off, with the reports of what the device did;
/// - a Profile Details Inquiry, whose reply it also sends without an inquiry
///   when a drum map's details change, and Profile Specific Data that the
///   device writes a reply to;
/// - with the `pe` feature, Property Exchange, for a device whose
///   [`Config`] names what it serves, as `PropertyExchange` says;
/// - Process Inquiry Capabilities and a MIDI Message Report inquiry, for a
///   device whose [`Config::report`] names the kinds that it reports. The
///   device sends a report of data itself ([`Device::report`]).
///
/// A device calls [`Responder::announce`] when it starts, so that the
/// responder sends a Discovery from its MUID to every device, as MIDI-CI
/// section 5.5 asks.
///
/// When a Discovery comes from its own MUID, it resolves the collision as
/// MIDI-CI section 5.9.1 says. If it hasn't sent anything with its MUID yet,
/// it takes a new one and replies with it. If it has, it takes a new one and
/// sends an Invalidate MUID for the old one from the new one, without a
/// reply, so that the initiator takes a new MUID too and sends another
/// Discovery. It then sends a Discovery from the new MUID, as a device whose
/// MUID was invalidated does.
///
/// An Invalidate MUID for its own MUID makes it take a new MUID and, as
/// MIDI-CI section 5.9 asks, send a Discovery from it to every device, on the
/// group that the Invalidate MUID came on. So each initiator that knew the
/// old MUID can find the device again. It keeps what each Reply to Discovery
/// for its MUID announces, as it does from an initiator's Discovery, and sends
/// nothing for it. An Invalidate MUID for an initiator's MUID ends every
/// transaction with that initiator, and makes the responder forget what the
/// initiator announced. It acts on an Invalidate MUID whatever its source.
/// Some initiators send one from the broadcast MUID, which MIDI-CI defines for
/// a destination, not a source, and an initiator that holds the responder's
/// MUID sends one from that MUID.
///
/// It refuses what it doesn't support with a NAK, such as Property Exchange
/// for a device without it, a profile that the device doesn't offer at that
/// address, Process Inquiry for a device that reports nothing, a reserved
/// version or a malformed message. It sends no NAK to a message for every
/// device, because every device would send one, except to a Discovery that it
/// can't read, which every device replies to anyway. It ignores a message for
/// every device that MIDI-CI sends only to one, replies, reports, every other
/// message from the broadcast MUID, and every other message from its own
/// MUID, which a port that echoes what it sends brings back. It ignores a
/// Discovery from a MUID that it sent its own Discovery from, the current one
/// or one of the few before it, only when it announces what the responder's
/// own Discovery did, because that is its echo.
///
/// A reply that is larger than the initiator's largest SysEx, or that holds
/// what the device wrote but can't be written, goes out as a NAK instead.
///
/// Call it from one thread that may allocate, which in a plugin is the main
/// thread: its lists grow as they need to, and each tick asks the device for
/// its offers.
///
/// Open: a device with several function blocks needs a responder for each,
/// because MIDI-CI gives each its own MUID, and nothing joins them yet.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Categories, Config, Device, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId, Responder};
///
/// struct Piano;
///
/// impl Device for Piano {
///     fn offers(&self, offers: &mut Vec<Offer>) {
///         offers.push(Offer::channel(ProfileId::standard(0x20, 0x00, 0x01, 0x01), 0, 0, true));
///     }
///     fn set_profile(&mut self, _: &ProfileChange) {}
/// }
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0] };
/// let mut responder = Responder::new(Config::new(identity), 0x5EED)?;
///
/// // An initiator sends a Discovery to every device, and the responder
/// // replies to it.
/// let daw = Muid::from_random(0xDA3);
/// let theirs = Discovery { identity, categories: Categories::PROFILES, max_sysex: 4096, output_path: 0 };
/// let mut sysex = Vec::new();
/// Message::new(0, Address::FunctionBlock, daw, Muid::BROADCAST, Body::Discovery(theirs)).write(&mut sysex)?;
/// let mut sent = Vec::new();
/// responder.receive(0, &sysex, &mut Piano, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
///
/// let reply = Message::read(0, &sent[0].1)?;
/// assert_eq!((reply.source, reply.destination), (responder.muid(), daw));
/// assert!(matches!(reply.body, Body::DiscoveryReply { .. }));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Responder {
    config: Config,
    muid: Muid,
    renewal: Renewal,
    /// Whether the MUID has been sent in a reply, a report or a Discovery,
    /// which decides how a collision is resolved.
    used: bool,
    /// The last few MUIDs that the responder sent a Discovery from, each
    /// once, the latest last. A port may echo a Discovery after the responder
    /// has taken another MUID, so it keeps more than its current one.
    announced: Vec<Muid>,
    /// Whether the responder has replied to a Profile Inquiry since it took
    /// its MUID. Profile Added and Removed Reports go out only after one.
    inquired: bool,
    peers: peers::Peers,
    /// The offers that the device listed when the responder last read them.
    offers: Vec<Offer>,
    /// Whether `offers` holds a list that the device gave.
    read: bool,
    /// The details that the last tick read, for each offer whose details the
    /// responder sends when they change, or `None` when no initiator got them
    /// then.
    details: Option<Vec<profiles::ReadDetails>>,
    scratch: Scratch,
    #[cfg(feature = "pe")]
    property: property::State,
}

impl Responder {
    /// Returns a responder for a device that `config` describes, with a MUID
    /// made from `random`.
    ///
    /// The caller takes `random` from a source of randomness, as
    /// [`Muid::from_random`] says. The MUIDs that the responder takes later,
    /// after a collision or an Invalidate MUID, come from a generator that it
    /// seeds with the same bits, the product instance id and what its
    /// Discovery announces. So two devices that announce differently never
    /// take new MUIDs in step, even from the same bits, which would make each
    /// one's Discovery collide with the other's without end.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Config, ConfigError, Identity, Responder};
    ///
    /// let mut config = Config::new(Identity::default());
    /// config.function_block = Some(32);
    /// assert_eq!(Responder::new(config, 1).err(), Some(ConfigError::FunctionBlock));
    /// ```
    ///
    /// # Errors
    ///
    /// The [`ConfigError`] for the first field of `config` that MIDI-CI
    /// doesn't allow or that the wire can't carry.
    pub fn new(config: Config, random: u32) -> Result<Responder, ConfigError> {
        config.check()?;
        let mut responder = Responder {
            muid: Muid::from_random(random),
            renewal: Renewal::new(random),
            config,
            used: false,
            announced: Vec::new(),
            inquired: false,
            peers: peers::Peers::default(),
            offers: Vec::new(),
            read: false,
            details: None,
            scratch: Scratch::default(),
            #[cfg(feature = "pe")]
            property: property::State::default(),
        };
        let id = responder.config.product_instance_id.as_deref();
        let seed = random ^ hash(id.unwrap_or_default().as_bytes());
        responder.renewal = Renewal::new(seed ^ announced_hash(&responder.announcement(0)));
        Ok(responder)
    }

    /// Returns the responder's MUID.
    ///
    /// It changes after a collision or an Invalidate MUID. A host that sees
    /// it change after [`Responder::receive`] sends a Function Block Info
    /// Change Alert on the UMP endpoint, as MIDI-CI section 3.3.1 asks.
    #[must_use]
    pub const fn muid(&self) -> Muid {
        self.muid
    }

    /// Returns what the responder announces.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// Reads a SysEx that reached the device on `group`, without its `F0` and
    /// `F7`, and passes each message that it sends in reply to `out` with the
    /// group that it goes out on, also without its `F0` and `F7`.
    ///
    /// A SysEx that isn't MIDI-CI, or that is for another device or another
    /// group, gets no reply.
    pub fn receive<D: Device + ?Sized>(
        &mut self,
        group: u8,
        sysex: &[u8],
        device: &mut D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if !self.replies_on(group) {
            return;
        }
        let message = match Message::read(group, sysex) {
            Ok(message) => message,
            Err(ReadError::Version(header)) => {
                return self.refuse_unread(header, nak::VERSION_NOT_SUPPORTED, out);
            }
            Err(ReadError::Malformed(header)) => {
                return self.refuse_unread(header, nak::MALFORMED, out);
            }
            Err(_) => return,
        };
        let to_all = message.destination.is_broadcast();
        let for_me = message.destination == self.muid || to_all;
        // An Invalidate MUID ends every transaction with its target, so it
        // counts from any source. A reply to anything else from the broadcast
        // MUID would go to every device.
        let invalidates = matches!(message.body, Body::InvalidateMuid { .. });
        let from_all = message.source.is_broadcast() && !invalidates;
        // A message for every device that MIDI-CI sends only to one, such as
        // Set Profile On, would change every device on the port.
        if !for_me || from_all || (to_all && !broadcast_allowed(&message.body)) {
            return;
        }
        if let Body::Discovery(theirs) = message.body {
            // Another device would have to take one of those MUIDs and
            // announce the same identity, categories and largest SysEx to
            // pass for the echo.
            if self.announced.contains(&message.source) && theirs == self.announcement(0) {
                return;
            }
            return self.discovery(&message, theirs, out);
        }
        // The responder sends an Invalidate MUID only from a new MUID for an
        // old one, so one for its MUID from its MUID is no echo. An initiator
        // that holds the same MUID sends it, as JUCE 8.0.12's does.
        let mine = matches!(message.body, Body::InvalidateMuid { target } if target == self.muid);
        if message.source == self.muid && !mine {
            return;
        }
        self.reply(&message, device, out);
    }

    /// Reads the device's offers, and reports what changed since the last
    /// read to every device. Then sends the details of each drum map that
    /// changed to each initiator that supports them.
    ///
    /// A profile that the device turned on or off gets a Profile Enabled or
    /// Disabled Report, as the common rules for profiles require. A profile
    /// that it added gets a Profile Added Report, then an Enabled Report if
    /// it's on, and one that it removed gets a Disabled Report if it was on,
    /// then a Profile Removed Report. The Added and Removed Reports go out
    /// only after the responder has replied to a Profile Inquiry, as those
    /// rules ask. The first read only keeps the list.
    ///
    /// The [Default Drum Note Map Profile](crate::profiles::drum_map) asks a
    /// device to send its details when they change, such as after a change of
    /// program. So for each offer of that profile, on or off, the tick reads
    /// [`Device::details`] for target
    /// [`DETAILS`](crate::profiles::drum_map::DETAILS), and sends a Reply to
    /// Profile Details Inquiry when they differ from the last tick's. Details
    /// that the last tick didn't find, such as those of an offer that comes,
    /// count as changed. MIDI-CI allows no such message to every device at
    /// once, so it goes to each initiator that announced Profile
    /// Configuration, in a Discovery or a Reply to Discovery, at MIDI-CI
    /// version 1.2 or later. While there is no such initiator, no tick reads
    /// the details, and the first tick after one comes sends none. An
    /// initiator that takes no SysEx as large gets nothing.
    ///
    /// A host calls it once per tick. [`Responder::receive`] calls it before
    /// it replies to a message about profiles, so that the reports of a
    /// change go out before the reply.
    ///
    /// With the `pe` feature and Property Exchange configured, it also ends
    /// each Set whose next chunk hasn't come in time, with a NAK, ends each
    /// subscription whose notify went unanswered, and sends a notify to each
    /// subscriber of `ChannelList` or `ProgramList` whose list changed, which
    /// it finds by reading the device's
    /// [`programs`](crate::Device::programs). A tick that finds the offers,
    /// their details, the programs and the current program as they were
    /// allocates nothing.
    /// A reply to a Get, and the start of a subscription, call it first too,
    /// so that these messages may go out within [`Responder::receive`] as
    /// well.
    ///
    /// # Examples
    ///
    /// A piano turns its profile off itself, as a change of program might:
    ///
    /// ```
    /// use hapto_ci::{Body, Config, Device, Identity, Message, Muid, Offer, ProfileChange, ProfileId, Responder};
    ///
    /// struct Piano {
    ///     on: bool,
    /// }
    ///
    /// impl Device for Piano {
    ///     fn offers(&self, offers: &mut Vec<Offer>) {
    ///         offers.push(Offer::channel(ProfileId::standard(0x20, 0x00, 0x01, 0x01), 0, 0, self.on));
    ///     }
    ///     fn set_profile(&mut self, change: &ProfileChange) {
    ///         self.on = change.on;
    ///     }
    /// }
    ///
    /// let mut responder = Responder::new(Config::new(Identity::default()), 0x5EED)?;
    /// let mut piano = Piano { on: true };
    /// let mut sent = Vec::new();
    /// responder.tick(&piano, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
    /// assert!(sent.is_empty());
    ///
    /// piano.on = false;
    /// responder.tick(&piano, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
    /// let report = Message::read(sent[0].0, &sent[0].1)?;
    /// assert_eq!(report.destination, Muid::BROADCAST);
    /// assert!(matches!(report.body, Body::ProfileDisabled { channels: 1, .. }));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn tick<D: Device + ?Sized>(&mut self, device: &D, out: &mut impl FnMut(u8, &[u8])) {
        let before = self.reread(device);
        let after = mem::take(&mut self.offers);
        let block = self.config.first_group;
        self.report_changes(&before, &after, None, block, out);
        self.offers = after;
        self.scratch.offers = before;
        self.report_details(device, out);
        #[cfg(feature = "pe")]
        self.property_tick(device, out);
    }

    /// Sends a Discovery from the responder's MUID to every device, on its
    /// first group, so that each initiator that the message reaches can find
    /// the device.
    ///
    /// A device calls it once when it starts, as soon as it can send, because
    /// MIDI-CI section 5.5 says that a device should send a Discovery after it
    /// powers on. It may call it again when a person presses a MIDI-CI Start
    /// button or a similar control. The Discovery carries what the
    /// responder's Reply to Discovery carries, with output path 0, and counts
    /// as a use of the MUID, so a later collision with it is resolved with an
    /// Invalidate MUID. The responder drops the Discovery's echo, and sends
    /// nothing for the Replies to Discovery that come back.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Body, Config, Device, Identity, Message, Muid, Offer, ProfileChange, Responder};
    ///
    /// struct Piano;
    ///
    /// impl Device for Piano {
    ///     fn offers(&self, _: &mut Vec<Offer>) {}
    ///     fn set_profile(&mut self, _: &ProfileChange) {}
    /// }
    ///
    /// // The device starts, and announces itself.
    /// let mut responder = Responder::new(Config::new(Identity::default()), 0x5EED)?;
    /// let mut sent = Vec::new();
    /// responder.announce(&mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
    ///
    /// let discovery = Message::read(sent[0].0, &sent[0].1)?;
    /// assert_eq!((discovery.source, discovery.destination), (responder.muid(), Muid::BROADCAST));
    /// assert!(matches!(discovery.body, Body::Discovery(_)));
    ///
    /// // A port that echoes brings it back, and the responder drops it.
    /// let mut echoed = Vec::new();
    /// responder.receive(sent[0].0, &sent[0].1, &mut Piano, &mut |_, bytes: &[u8]| {
    ///     echoed.push(bytes.to_vec());
    /// });
    /// assert!(echoed.is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn announce(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        self.announce_on(self.config.first_group, out);
    }

    /// Sends an Invalidate MUID for the responder's MUID to every device, and
    /// takes a new MUID.
    ///
    /// A device does this when it shuts down, and when its function block
    /// changes groups, as MIDI-CI section 3.3.2 asks. The message goes out on
    /// the first group, from the new MUID, so that an initiator that has
    /// taken the old one doesn't drop it as an echo of its own. It sends no
    /// Discovery, because a device also calls it when it shuts down. After a
    /// move, a responder configured for the new groups sends one with
    /// [`Responder::announce`].
    pub fn invalidate(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        self.retire(self.config.first_group, out);
    }

    /// Replies to a message for this responder that isn't a Discovery.
    fn reply<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        device: &mut D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        #[cfg(feature = "pe")]
        if self.property(message, &*device, out) {
            return;
        }
        match message.body {
            Body::EndpointInquiry { status } => self.endpoint(message, status, out),
            Body::InvalidateMuid { target } => self.invalidated(message.group, target, out),
            Body::ProfileInquiry => self.profile_inquiry(message, &*device, out),
            Body::SetProfileOn { profile, channels } => {
                self.set_profile(message, profile, true, channels, device, out);
            }
            Body::SetProfileOff { profile } => {
                self.set_profile(message, profile, false, 0, device, out);
            }
            Body::DetailsInquiry { profile, target } => {
                self.details(message, profile, target, &*device, out);
            }
            Body::ProfileData { profile, data } => {
                self.profile_data(message, profile, data, device, out);
            }
            Body::PropertyGet(chunk) | Body::PropertySet(chunk) | Body::Subscription(chunk) => {
                let details = request_of(&chunk);
                self.refuse(message, nak::MESSAGE_NOT_SUPPORTED, details, out);
            }
            Body::ProcessCapabilities => self.process_capabilities(message, out),
            Body::ReportInquiry { control, kinds } => {
                self.report_inquiry(message, control, kinds, device, out);
            }
            Body::PropertyCapabilities(_) | Body::Unknown { .. } => {
                self.refuse(message, nak::MESSAGE_NOT_SUPPORTED, [0; 5], out);
            }
            Body::DiscoveryReply { device: theirs, .. } => self.peers.remember(message, &theirs),
            // A responder sends no inquiry but a Discovery, so any other
            // reply, a report, an ACK or a NAK needs nothing from it. Notify
            // needs no reply.
            Body::Discovery(_)
            | Body::EndpointReply { .. }
            | Body::Ack(_)
            | Body::Nak(_)
            | Body::ProfileReply { .. }
            | Body::ProfileEnabled { .. }
            | Body::ProfileDisabled { .. }
            | Body::ProfileAdded { .. }
            | Body::ProfileRemoved { .. }
            | Body::DetailsReply { .. }
            | Body::PropertyCapabilitiesReply(_)
            | Body::PropertyGetReply(_)
            | Body::PropertySetReply(_)
            | Body::SubscriptionReply(_)
            | Body::Notify(_)
            | Body::ProcessCapabilitiesReply { .. }
            | Body::ReportReply(_)
            | Body::ReportEnd => {}
        }
    }

    /// Replies to a Discovery, after resolving a collision with the
    /// initiator's MUID.
    fn discovery(
        &mut self,
        message: &Message<'_>,
        theirs: Discovery,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if message.source == self.muid {
            if self.used {
                // Option B: no reply, so that the initiator, which takes a new
                // MUID too, sends another Discovery. The responder announces
                // its new MUID, as a device whose MUID was invalidated does.
                self.retire(message.group, out);
                return self.announce_on(message.group, out);
            }
            // Option A: nothing has used the MUID yet, so take another and
            // reply with it.
            self.renew();
        }
        self.peers.remember(message, &theirs);
        let reply = Message::new(
            message.group,
            Address::FunctionBlock,
            self.muid,
            message.source,
            Body::DiscoveryReply {
                device: self.announcement(theirs.output_path),
                function_block: self.config.function_block,
            },
        );
        self.emit(&reply, out);
    }

    /// Returns what the responder announces in a Discovery or a Reply to
    /// Discovery, with `output_path`.
    fn announcement(&self, output_path: u8) -> Discovery {
        let mut categories = if self.config.profiles {
            Categories::PROFILES
        } else {
            Categories::NONE
        };
        #[cfg(feature = "pe")]
        if self.config.property_exchange.is_some() {
            categories = categories | Categories::PROPERTY_EXCHANGE;
        }
        if !self.reported().is_empty() {
            categories = categories | Categories::PROCESS_INQUIRY;
        }
        Discovery {
            identity: self.config.identity,
            categories,
            max_sysex: self.config.max_sysex,
            output_path,
        }
    }

    /// Sends a Discovery from the responder's MUID to every device on
    /// `group`, announcing what its Reply to Discovery does, with output path
    /// 0, which MIDI-CI section 5.5.4 gives a sender that doesn't tell its
    /// outputs apart. A host that copies it to several ports sends the same
    /// bytes to each.
    fn announce_on(&mut self, group: u8, out: &mut impl FnMut(u8, &[u8])) {
        let discovery = Message::new(
            group,
            Address::FunctionBlock,
            self.muid,
            Muid::BROADCAST,
            Body::Discovery(self.announcement(0)),
        );
        self.emit(&discovery, out);
        // Each MUID once, latest last, so another Discovery from the current
        // MUID pushes out no older one whose echo may still come.
        let muid = self.muid;
        self.announced.retain(|&announced| announced != muid);
        if self.announced.len() >= ANNOUNCED {
            self.announced.remove(0);
        }
        self.announced.push(muid);
    }

    /// Takes a new MUID, and sends an Invalidate MUID for the old one from it
    /// on `group`.
    fn retire(&mut self, group: u8, out: &mut impl FnMut(u8, &[u8])) {
        let old = self.muid;
        self.renew();
        let invalidate = Message::new(
            group,
            Address::FunctionBlock,
            self.muid,
            Muid::BROADCAST,
            Body::InvalidateMuid { target: old },
        );
        self.emit(&invalidate, out);
        // An Invalidate MUID starts no transaction, so the new MUID is still
        // unused.
        self.used = false;
    }

    /// Replies to an Inquiry: Endpoint Information.
    fn endpoint(&mut self, message: &Message<'_>, status: u8, out: &mut impl FnMut(u8, &[u8])) {
        let id = self.config.product_instance_id.take();
        match (status, &id) {
            (0, Some(id)) => {
                let reply = self.reply_to(
                    message,
                    Address::FunctionBlock,
                    Body::EndpointReply {
                        status,
                        data: id.as_bytes(),
                    },
                );
                self.emit(&reply, out);
            }
            _ => self.refuse(message, nak::NAK, [0; 5], out),
        }
        self.config.product_instance_id = id;
    }

    /// Takes a new MUID if `target` is this responder's, and sends a
    /// Discovery from it on `group`, the Invalidate MUID's. Forgets an
    /// initiator's MUID otherwise.
    fn invalidated(&mut self, group: u8, target: Muid, out: &mut impl FnMut(u8, &[u8])) {
        if target == self.muid {
            self.renew();
            // The Discovery starts a transaction, so the new MUID is used,
            // and a later collision with it is resolved with an Invalidate
            // MUID.
            self.announce_on(group, out);
        } else {
            self.peers.forget(target);
            #[cfg(feature = "pe")]
            self.property.forget(target);
        }
    }

    /// Sends a NAK for `message`, unless it went to every device.
    fn refuse(
        &mut self,
        message: &Message<'_>,
        status: u8,
        details: [u8; 5],
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if message.destination.is_broadcast() {
            return;
        }
        let refusal = Acknowledgement {
            original: message.body.sub_id(),
            status,
            details,
            ..Acknowledgement::default()
        };
        let nak = self.reply_to(message, message.address, Body::Nak(refusal));
        self.emit(&nak, out);
    }

    /// Sends a NAK for a message whose body couldn't be read, if it was for
    /// this responder. A Discovery goes to every device, so it gets one too.
    fn refuse_unread(&mut self, header: Header, status: u8, out: &mut impl FnMut(u8, &[u8])) {
        let for_me = header.destination == self.muid
            || (header.destination.is_broadcast() && header.sub_id == sub::DISCOVERY);
        let from_another = header.source != self.muid && !header.source.is_broadcast();
        // A NAK for an ACK or a NAK could start two devices sending NAKs to
        // each other without end.
        let acknowledges = matches!(header.sub_id, sub::ACK | sub::NAK);
        if !for_me || !from_another || acknowledges {
            return;
        }
        let refusal = Acknowledgement {
            original: header.sub_id,
            status,
            ..Acknowledgement::default()
        };
        let nak = Message::new(
            header.group,
            header.address,
            self.muid,
            header.source,
            Body::Nak(refusal),
        );
        self.emit(&nak, out);
    }

    /// Returns a reply to `message` from `address`.
    fn reply_to<'b>(&self, message: &Message<'_>, address: Address, body: Body<'b>) -> Message<'b> {
        Message::new(message.group, address, self.muid, message.source, body)
    }

    /// Writes `message` and passes it to `out`.
    ///
    /// A message that holds what the device wrote but can't be written, or
    /// that is larger than its destination's largest SysEx or the device's
    /// [`Config::max_reply`], goes out as a NAK in its place. One for every
    /// device is dropped instead, because a NAK goes to one device.
    fn emit(&mut self, message: &Message<'_>, out: &mut impl FnMut(u8, &[u8])) {
        if self.emit_if_it_fits(message, out) || message.destination.is_broadcast() {
            return;
        }
        let refusal = Acknowledgement {
            original: inquiry_of(message.body.sub_id()),
            status: nak::NAK,
            details: profile_of(&message.body),
            ..Acknowledgement::default()
        };
        let nak = Message {
            body: Body::Nak(refusal),
            ..*message
        };
        let bytes = &mut self.scratch.bytes;
        bytes.clear();
        if nak.write(bytes).is_ok() {
            self.used = true;
            out(nak.group, bytes);
        }
    }

    /// Writes `message` and passes it to `out`, and returns whether it did. It
    /// passes nothing for a message that can't be written, or that is larger
    /// than [`limit`](Self::limit) allows for its destination.
    fn emit_if_it_fits(&mut self, message: &Message<'_>, out: &mut impl FnMut(u8, &[u8])) -> bool {
        let limit = self.limit(message.destination);
        let bytes = &mut self.scratch.bytes;
        bytes.clear();
        // MIDI-CI counts a message with its `F0` and `F7`.
        let fits = message.write(bytes).is_ok() && bytes.len().saturating_add(2) <= limit;
        if fits {
            self.used = true;
            out(message.group, bytes);
        }
        fits
    }

    /// Returns the largest message that the responder sends to `to`, in
    /// bytes with its `F0` and `F7`: the smaller of the initiator's largest
    /// SysEx and [`Config::max_reply`].
    fn limit(&self, to: Muid) -> usize {
        let theirs = self.peers.max_sysex(to);
        self.config.max_reply.map_or(theirs, |ours| {
            theirs.min(usize::try_from(ours).unwrap_or(usize::MAX))
        })
    }

    /// Returns the offer at the message's address that names `profile`.
    fn find(&self, message: &Message<'_>, profile: ProfileId) -> Option<Offer> {
        self.offers
            .iter()
            .find(|offer| {
                offer.is_at(message.group, message.address) && offer.profile.same_profile(profile)
            })
            .copied()
    }

    /// Reads the device's offers into `offers`, and returns the list that it
    /// held before. It drops an offer on a group that the responder doesn't
    /// reply on, and the second of two at one place.
    fn reread<D: Device + ?Sized>(&mut self, device: &D) -> Vec<Offer> {
        let mut now = mem::take(&mut self.scratch.offers);
        now.clear();
        device.offers(&mut now);
        let mut kept = 0;
        while let Some(offer) = now.get(kept).copied() {
            let here = offer.address == Address::FunctionBlock || self.replies_on(offer.group);
            let earlier = now.iter().take(kept).any(|was| was.same_place(&offer));
            if here && !earlier {
                kept = kept.saturating_add(1);
            } else {
                now.remove(kept);
            }
        }
        let before = mem::replace(&mut self.offers, now);
        if self.read {
            before
        } else {
            self.read = true;
            // The first read has nothing to compare with, so it compares with
            // itself.
            let mut same = before;
            same.clear();
            same.extend_from_slice(&self.offers);
            same
        }
    }

    /// Returns whether the responder replies on `group`.
    fn replies_on(&self, group: u8) -> bool {
        group
            .checked_sub(self.config.first_group)
            .is_some_and(|index| index < self.config.groups)
    }

    /// Takes a new MUID, different from the old one, from every known
    /// initiator's and from those that the responder sent a Discovery from,
    /// and starts again as a device that no initiator has sent a message to.
    fn renew(&mut self) {
        let old = self.muid;
        let (peers, announced) = (&self.peers, &self.announced);
        self.muid = self
            .renewal
            .next(|muid| muid == old || peers.has(muid) || announced.contains(&muid));
        self.used = false;
        self.inquired = false;
        #[cfg(feature = "pe")]
        self.property.forget_all();
    }
}

/// Returns the Sub-ID#2 of the inquiry that a reply is for, or the message's
/// own for a message that isn't a reply.
const fn inquiry_of(reply: u8) -> u8 {
    match reply {
        sub::DISCOVERY_REPLY => sub::DISCOVERY,
        sub::ENDPOINT_REPLY => sub::ENDPOINT_INQUIRY,
        sub::PROFILE_REPLY => sub::PROFILE_INQUIRY,
        sub::DETAILS_REPLY => sub::DETAILS_INQUIRY,
        other => other,
    }
}

/// Returns the ID of the profile that a message is about, which a NAK's
/// details carry, or zeros.
fn profile_of(body: &Body<'_>) -> [u8; 5] {
    match body {
        Body::SetProfileOn { profile, .. }
        | Body::SetProfileOff { profile }
        | Body::ProfileEnabled { profile, .. }
        | Body::ProfileDisabled { profile, .. }
        | Body::ProfileAdded { profile }
        | Body::ProfileRemoved { profile }
        | Body::DetailsInquiry { profile, .. }
        | Body::DetailsReply { profile, .. }
        | Body::ProfileData { profile, .. } => profile.0,
        _ => [0; 5],
    }
}

/// Returns a NAK's details for a Property Exchange request: its request id,
/// then its chunk number in 14 bits, lowest first (MIDI-CI section 5.11.3).
fn request_of(chunk: &PropertyChunk<'_>) -> [u8; 5] {
    crate::property::details(chunk.request, chunk.chunk)
}

/// Returns the FNV-1a hash of `bytes`, which mixes a product instance id
/// into the seed of later MUIDs.
fn hash(bytes: &[u8]) -> u32 {
    if bytes.is_empty() {
        return 0;
    }
    bytes.iter().fold(0x811C_9DC5, |hash: u32, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Returns the hash of every field of `discovery` that tells the echo of a
/// responder's Discovery apart from another device's, which mixes what a
/// responder announces into the seed of later MUIDs.
fn announced_hash(discovery: &Discovery) -> u32 {
    let Discovery {
        identity,
        categories,
        max_sysex,
        ..
    } = discovery;
    let mut bytes = [0; 16];
    let fields = [
        &identity.manufacturer[..],
        &identity.family.to_le_bytes(),
        &identity.model.to_le_bytes(),
        &identity.revision,
        &[categories.bits()],
        &max_sysex.to_le_bytes(),
    ];
    for (byte, field) in bytes.iter_mut().zip(fields.into_iter().flatten()) {
        *byte = *field;
    }
    hash(&bytes)
}
