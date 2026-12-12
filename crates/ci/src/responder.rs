//! A responder, which answers MIDI-CI for one device.
//!
//! [`Responder::receive`] reads each SysEx that reaches the device and
//! answers management and Profile Configuration. It refuses the rest with a
//! NAK. The [`Device`] lists the profiles that it offers and turns them on and
//! off, and the responder keeps the last list that it read, so that
//! [`Responder::tick`] can report what changed since.

use alloc::vec::Vec;
use core::mem;

use crate::message::sub;
use crate::muid::Renewal;
use crate::{
    Acknowledgement, Address, Body, Categories, Discovery, Header, Message, Muid, ProfileId,
    ReadError, RuleError, nak,
};

mod device;
mod profiles;

pub use device::{Config, Device, Offer, ProfileChange};

/// The most initiators that a responder remembers the largest SysEx of.
const PEERS: usize = 32;

/// An initiator that sent a Discovery, and the largest SysEx that it takes.
#[derive(Clone, Copy, Debug)]
struct Peer {
    muid: Muid,
    max_sysex: u32,
}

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

/// Answers MIDI-CI for one device: management and Profile Configuration.
///
/// It answers Discovery with the device's [`Config`], and resolves a
/// collision with an initiator's MUID as MIDI-CI section 5.9.1 says, by
/// taking a new MUID before or after it has used the old one. It answers an
/// Inquiry: Endpoint Information with the product instance id, and takes a
/// new MUID when an Invalidate MUID names its own. It answers a Profile
/// Inquiry at a channel, a group or the function block, in the order that
/// the common rules for profiles give, then Set Profile On and Off with the
/// reports that they ask for, a Profile Details Inquiry, and Profile Specific
/// Data.
///
/// It refuses what it doesn't support with a NAK, such as Property Exchange,
/// a profile that the device doesn't offer at that address, a reserved
/// version or a malformed message. It sends no NAK to a message for every
/// device, because every device would send one. It ignores replies, reports
/// and messages from its own MUID, which a port that echoes what it sends
/// would bring back.
///
/// A reply that is larger than the initiator's largest SysEx, or that holds
/// what the device wrote but can't be written, goes out as a NAK instead.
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
/// // An initiator broadcasts a Discovery, and the responder replies to it.
/// let daw = Muid::from_random(0xDA3);
/// let asks = Discovery { identity, categories: Categories::PROFILES, max_sysex: 4096, output_path: 0 };
/// let mut sysex = Vec::new();
/// Message::new(0, Address::FunctionBlock, daw, Muid::BROADCAST, Body::Discovery(asks)).write(&mut sysex)?;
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
    /// Whether the MUID has been sent in any message, which decides how a
    /// collision is resolved.
    used: bool,
    /// Whether the responder has answered a Profile Inquiry since it took its
    /// MUID. A report that no initiator asked for goes out only after one.
    inquired: bool,
    peers: Vec<Peer>,
    /// The offers that the device listed when the responder last read them.
    offers: Vec<Offer>,
    /// Whether `offers` holds a list that the device gave.
    read: bool,
    scratch: Scratch,
}

impl Responder {
    /// Returns a responder for a device that `config` describes, with a MUID
    /// made from `random`.
    ///
    /// The caller takes `random` from a source of randomness, as
    /// [`Muid::from_random`] says. The MUIDs that the responder takes later,
    /// after a collision or an Invalidate MUID, come from a generator that it
    /// seeds with the same bits.
    ///
    /// # Errors
    ///
    /// A [`RuleError`] for a field of `config` that MIDI-CI doesn't allow:
    /// [`RuleError::SysExSize`] for a largest SysEx under 128 bytes,
    /// [`RuleError::FunctionBlock`] for a function block past 31,
    /// [`RuleError::Address`] for groups past the sixteenth or none, and
    /// [`RuleError::ProductInstanceId`] for a product instance id that isn't 1
    /// to 42 printable ASCII characters.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Config, Identity, Responder, RuleError};
    ///
    /// let mut config = Config::new(Identity::default());
    /// config.function_block = Some(32);
    /// assert_eq!(Responder::new(config, 1).err(), Some(RuleError::FunctionBlock));
    /// ```
    pub fn new(config: Config, random: u32) -> Result<Responder, RuleError> {
        config.check()?;
        Ok(Responder {
            config,
            muid: Muid::from_random(random),
            renewal: Renewal::new(random),
            used: false,
            inquired: false,
            peers: Vec::new(),
            offers: Vec::new(),
            read: false,
            scratch: Scratch::default(),
        })
    }

    /// Returns the responder's MUID, which changes after a collision or an
    /// Invalidate MUID.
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
    /// `F7`, and passes each reply to `out` with the group that it goes out
    /// on, also without its `F0` and `F7`.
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
        if !self.answers_on(group) {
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
        let for_me = message.destination == self.muid || message.destination.is_broadcast();
        if !for_me || message.source.is_broadcast() {
            return;
        }
        if let Body::Discovery(theirs) = message.body {
            return self.discovery(&message, theirs, out);
        }
        if message.source == self.muid {
            return;
        }
        self.answer(&message, device, out);
    }

    /// Reads the device's offers, and reports what changed since the last
    /// read to every device.
    ///
    /// The reports go out only after the responder has answered a Profile
    /// Inquiry, because an initiator that hasn't asked has nothing to update.
    /// A profile that was added gets a Profile Added Report, then a Profile
    /// Enabled Report if it's on. One that was removed gets a Profile
    /// Disabled Report if it was on, then a Profile Removed Report. The
    /// first read only keeps the list.
    ///
    /// A host calls it once per tick, and [`Responder::receive`] calls it
    /// before it answers a message about profiles, so that the reports of a
    /// change go out before the answer.
    pub fn tick<D: Device + ?Sized>(&mut self, device: &D, out: &mut impl FnMut(u8, &[u8])) {
        let before = self.reread(device);
        if self.inquired {
            let after = mem::take(&mut self.offers);
            self.report_changes(&before, &after, None, true, out);
            self.offers = after;
        }
        self.scratch.offers = before;
    }

    /// Answers a message for this responder that isn't a Discovery.
    fn answer<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        device: &mut D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        match message.body {
            Body::EndpointInquiry { status } => self.endpoint(message, status, out),
            Body::InvalidateMuid { target } => self.invalidate(target),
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
            Body::PropertyCapabilities(_)
            | Body::PropertyGet(_)
            | Body::PropertySet(_)
            | Body::Subscription(_)
            | Body::ProcessCapabilities
            | Body::ReportInquiry { .. }
            | Body::Unknown { .. } => {
                self.refuse(message, nak::MESSAGE_NOT_SUPPORTED, [0; 5], out);
            }
            // A responder sends no inquiry, so a reply, a report, an ACK or a
            // NAK needs nothing from it. Notify asks for nothing back.
            Body::Discovery(_)
            | Body::DiscoveryReply { .. }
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

    /// Answers a Discovery, after resolving a collision with the initiator's
    /// MUID.
    fn discovery(
        &mut self,
        message: &Message<'_>,
        theirs: Discovery,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if message.source == self.muid {
            if self.used {
                // Option B: invalidate the MUID that both use and take
                // another. The initiator takes another too, and discovers
                // again.
                let invalidate = Message::new(
                    message.group,
                    Address::FunctionBlock,
                    self.muid,
                    Muid::BROADCAST,
                    Body::InvalidateMuid { target: self.muid },
                );
                self.emit(&invalidate, out);
                self.renew();
                return;
            }
            // Option A: nothing has used the MUID yet, so take another and
            // reply with it.
            self.renew();
        }
        self.remember(message.source, theirs.max_sysex);
        let ours = Discovery {
            identity: self.config.identity,
            categories: Categories::PROFILES,
            max_sysex: self.config.max_sysex,
            output_path: theirs.output_path,
        };
        let reply = Message::new(
            message.group,
            Address::FunctionBlock,
            self.muid,
            message.source,
            Body::DiscoveryReply {
                device: ours,
                function_block: self.config.function_block,
            },
        );
        self.emit(&reply, out);
    }

    /// Answers an Inquiry: Endpoint Information.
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

    /// Takes a new MUID if `target` is this responder's, and forgets an
    /// initiator's otherwise.
    fn invalidate(&mut self, target: Muid) {
        if target == self.muid {
            self.renew();
        } else {
            self.peers.retain(|peer| peer.muid != target);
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
        // A NAK for an ACK or a NAK could start two devices answering each
        // other without end.
        let answers = matches!(header.sub_id, sub::ACK | sub::NAK);
        if !for_me || !from_another || answers {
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

    /// Writes `message` and passes it to `out`. A message that holds what the
    /// device wrote but can't be written, or that is larger than its
    /// destination's largest SysEx, goes out as a NAK in its place.
    fn emit(&mut self, message: &Message<'_>, out: &mut impl FnMut(u8, &[u8])) {
        let bytes = &mut self.scratch.bytes;
        bytes.clear();
        let limit = self
            .peers
            .iter()
            .find(|peer| peer.muid == message.destination)
            .map_or(usize::MAX, |peer| {
                usize::try_from(peer.max_sysex).unwrap_or(usize::MAX)
            });
        // MIDI-CI counts a message with its `F0` and `F7`.
        let fits = message.write(bytes).is_ok() && bytes.len().saturating_add(2) <= limit;
        if !fits {
            bytes.clear();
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
            if nak.write(bytes).is_err() {
                return;
            }
        }
        self.used = true;
        out(message.group, bytes);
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
    /// held before.
    fn reread<D: Device + ?Sized>(&mut self, device: &D) -> Vec<Offer> {
        let mut now = mem::take(&mut self.scratch.offers);
        now.clear();
        device.offers(&mut now);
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

    /// Returns whether the responder answers on `group`.
    fn answers_on(&self, group: u8) -> bool {
        group
            .checked_sub(self.config.first_group)
            .is_some_and(|index| index < self.config.groups)
    }

    /// Remembers an initiator's largest SysEx, forgetting the one heard from
    /// longest ago when there are too many.
    fn remember(&mut self, muid: Muid, max_sysex: u32) {
        if let Some(peer) = self.peers.iter_mut().find(|peer| peer.muid == muid) {
            peer.max_sysex = max_sysex;
            return;
        }
        if self.peers.len() >= PEERS {
            self.peers.remove(0);
        }
        self.peers.push(Peer { muid, max_sysex });
    }

    /// Takes a new MUID, different from the old one and from every known
    /// initiator's, and starts again as a device that nobody has asked.
    fn renew(&mut self) {
        let old = self.muid;
        let peers = &self.peers;
        self.muid = self
            .renewal
            .next(|muid| muid == old || peers.iter().any(|peer| peer.muid == muid));
        self.used = false;
        self.inquired = false;
    }
}

/// Returns the Sub-ID#2 of the inquiry that a reply answers, or the reply's
/// own for a message that answers none.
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
