//! An initiator, which finds devices and sends them inquiries and requests.

use alloc::vec::Vec;

use crate::muid::Renewal;
use crate::{Address, Body, Categories, ConfigError, Discovery, Message, Muid, WriteError};

#[cfg(feature = "pe")]
mod property;

#[cfg(feature = "pe")]
pub(crate) use property::{DATA_CAP, wire_cap};
#[cfg(feature = "pe")]
pub use property::{PropertyError, PropertyEvent, PropertyFailure, PropertyReply, PropertyRequest};

/// A device that replied to a Discovery, which [`Initiator::discovered`]
/// lists.
///
/// # Examples
///
/// An initiator sends a Discovery to a piano, and reads the function block
/// that the piano replies for:
///
/// ```
/// use hapto_ci::{Categories, Config, Device, Discovery, Identity, Initiator, Offer, ProfileChange, Responder};
///
/// struct Piano;
///
/// impl Device for Piano {
///     fn offers(&self, _: &mut Vec<Offer>) {}
///     fn set_profile(&mut self, _: &ProfileChange) {}
/// }
///
/// let mut config = Config::new(Identity { model: 1, ..Identity::default() });
/// config.function_block = Some(0);
/// let mut piano = Responder::new(config, 0x5EED)?;
/// let me = Discovery { identity: Identity::default(), categories: Categories::PROFILES, max_sysex: 4096, output_path: 0 };
/// let mut initiator = Initiator::new(me, 0xDA3)?;
///
/// let mut sent = Vec::new();
/// initiator.discovery(0, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
/// let mut replies = Vec::new();
/// piano.receive(0, &sent[0].1, &mut Piano, &mut |group, bytes: &[u8]| replies.push((group, bytes.to_vec())));
/// initiator.receive(0, &replies[0].1, &mut |_, _: &[u8]| {});
///
/// let found = initiator.discovered()[0];
/// assert_eq!((found.muid, found.function_block), (piano.muid(), Some(0)));
/// # Ok::<(), hapto_ci::ConfigError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Discovered {
    /// The device's MUID.
    pub muid: Muid,
    /// The UMP group that its reply came on.
    pub group: u8,
    /// The MIDI-CI version of its reply, which is the version that it sends.
    pub version: u8,
    /// What it announced.
    pub device: Discovery,
    /// The function block that it replies for, or `None` when it names none.
    pub function_block: Option<u8>,
}

/// Finds devices with Discovery, and sends them inquiries and requests.
///
/// [`Initiator::receive`] keeps a list of the devices that replied, which
/// [`Initiator::discovered`] returns. It takes a new MUID when an Invalidate
/// MUID names its own, and forgets a device whose MUID one names. When two
/// replies with one MUID come on one group after one Discovery, or announce
/// two identities, it sends an Invalidate MUID for that MUID, as MIDI-CI
/// section 5.9.2 says, so that both devices take new ones. It replies to the
/// Discovery that a device sends, such as when the device starts.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid};
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 2, model: 1, revision: [0, 1, 0, 0] };
/// let me = Discovery { identity, categories: Categories::PROFILES, max_sysex: 4096, output_path: 0 };
/// let mut initiator = Initiator::new(me, 0x5EED)?;
///
/// let mut sent = Vec::new();
/// initiator.discovery(0, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
/// let discovery = Message::read(0, &sent[0].1)?;
/// assert_eq!(discovery.source, initiator.muid());
///
/// // A Profile Inquiry to a device that replied, for the profiles on
/// // channel 1.
/// let piano = Muid::from_random(2);
/// initiator.send(0, Address::Channel(0), piano, Body::ProfileInquiry, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())))?;
/// assert_eq!(Message::read(0, &sent[1].1)?.destination, piano);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Initiator {
    muid: Muid,
    /// What the initiator announces in its Discovery.
    device: Discovery,
    renewal: Renewal,
    discovered: Vec<Discovered>,
    /// The MUID and group of each reply since the last Discovery on its
    /// group.
    round: Vec<(Muid, u8)>,
    bytes: Vec<u8>,
    #[cfg(feature = "pe")]
    property: property::State,
}

impl Initiator {
    /// Returns an initiator that announces `device`, with a MUID made from
    /// `random`.
    ///
    /// The caller takes `random` from a source of randomness, as
    /// [`Muid::from_random`] says.
    ///
    /// # Errors
    ///
    /// [`ConfigError::SysExSize`] if `device` announces a largest SysEx under
    /// 128 bytes, under 512 with the Profile Configuration or Property
    /// Exchange categories, which MIDI-CI asks of a device that supports
    /// either, or wider than 28 bits. [`ConfigError::Identity`] if its
    /// identity has a field wider than the wire carries.
    pub fn new(device: Discovery, random: u32) -> Result<Initiator, ConfigError> {
        let either = Categories::PROFILES | Categories::PROPERTY_EXCHANGE;
        let least = if device.categories.bits() & either.bits() != 0 {
            512
        } else {
            128
        };
        if device.max_sysex < least || device.max_sysex > 0x0FFF_FFFF {
            return Err(ConfigError::SysExSize);
        }
        if !device.identity.fits() {
            return Err(ConfigError::Identity);
        }
        Ok(Initiator {
            muid: Muid::from_random(random),
            device,
            renewal: Renewal::new(random),
            discovered: Vec::new(),
            round: Vec::new(),
            bytes: Vec::new(),
            #[cfg(feature = "pe")]
            property: property::State::default(),
        })
    }

    /// Returns the initiator's MUID, which changes after an Invalidate MUID
    /// names it.
    #[must_use]
    pub const fn muid(&self) -> Muid {
        self.muid
    }

    /// Returns the devices that replied to a Discovery, in the order that
    /// they first replied.
    #[must_use]
    pub fn discovered(&self) -> &[Discovered] {
        &self.discovered
    }

    /// Sends a Discovery to every device on `group`, passing its bytes to
    /// `out` without the SysEx's `F0` and `F7`.
    ///
    /// MIDI-CI section 5.5.5 asks the caller to wait at least 3 seconds for
    /// the replies.
    pub fn discovery(&mut self, group: u8, out: &mut impl FnMut(u8, &[u8])) {
        self.round.retain(|&(_, heard_on)| heard_on != group);
        let body = Body::Discovery(self.device);
        // `new` checked every field of the Discovery, so it can be written.
        let _ = self.send(group, Address::FunctionBlock, Muid::BROADCAST, body, out);
    }

    /// Sends `body` to the device `to` at `address` on `group`, passing its
    /// bytes to `out` without the SysEx's `F0` and `F7`.
    ///
    /// It doesn't check MIDI-CI's rules, so that a test can send a message
    /// that breaks one. Call [`Message::check_rules`] first to check them.
    ///
    /// # Errors
    ///
    /// A [`WriteError`] if `body` can't be written.
    pub fn send(
        &mut self,
        group: u8,
        address: Address,
        to: Muid,
        body: Body<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<(), WriteError> {
        self.bytes.clear();
        Message::new(group, address, self.muid, to, body).write(&mut self.bytes)?;
        out(group, &self.bytes);
        Ok(())
    }

    /// Reads a SysEx that came in on `group`, without its `F0` and `F7`, and
    /// returns it if it's a MIDI-CI message for this initiator or for every
    /// device.
    ///
    /// It keeps each Reply to Discovery in [`Initiator::discovered`], and
    /// acts on an Invalidate MUID, which it returns whatever its source. A
    /// collision between two devices' MUIDs passes an Invalidate MUID to
    /// `out`. It ignores what the initiator itself sent, which a port that
    /// echoes brings back, and a message from the broadcast MUID.
    ///
    /// It passes a Reply to Discovery to `out` for each Discovery that a
    /// device sends, because MIDI-CI section 5.6 requires one from every
    /// device. A device sends a Discovery when it starts, for example, or
    /// after an Invalidate MUID for its MUID. The reply goes out on the
    /// Discovery's group. It carries what the initiator announces, the
    /// Discovery's output path and no function block. The Discovery is
    /// returned too, but it doesn't add the device to
    /// [`Initiator::discovered`]. A caller can send a Discovery of its own to
    /// list the device.
    ///
    /// With the `pe` feature, it also follows a device's Property Exchange
    /// messages to the initiator: it joins the replies to its requests, and
    /// replies to a device's Subscription messages through `out`. What
    /// happened comes out of [`Initiator::property_events`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid};
    ///
    /// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 2, model: 1, revision: [0, 1, 0, 0] };
    /// let me = Discovery { identity, categories: Categories::PROFILES, max_sysex: 4096, output_path: 0 };
    /// let mut initiator = Initiator::new(me, 0x5EED)?;
    ///
    /// // A piano replies to the initiator's Discovery.
    /// let piano = Muid::from_random(2);
    /// let reply = Body::DiscoveryReply { device: Discovery { max_sysex: 512, ..me }, function_block: None };
    /// let mut sysex = Vec::new();
    /// Message::new(0, Address::FunctionBlock, piano, initiator.muid(), reply).write(&mut sysex)?;
    /// assert!(initiator.receive(0, &sysex, &mut |_, _: &[u8]| {}).is_some());
    /// assert_eq!(initiator.discovered()[0].muid, piano);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn receive<'s>(
        &mut self,
        group: u8,
        sysex: &'s [u8],
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Option<Message<'s>> {
        let message = Message::read(group, sysex).ok()?;
        if message.source.is_broadcast() {
            return None;
        }
        if let Body::InvalidateMuid { target } = message.body {
            if target == self.muid {
                self.renew();
            } else {
                self.discovered.retain(|known| known.muid != target);
                #[cfg(feature = "pe")]
                self.property.forget(target);
            }
            return Some(message);
        }
        let for_me = message.destination == self.muid || message.destination.is_broadcast();
        if !for_me || message.source == self.muid {
            return None;
        }
        if let Body::DiscoveryReply {
            device,
            function_block,
        } = message.body
        {
            let found = Discovered {
                muid: message.source,
                group,
                version: message.version,
                device,
                function_block,
            };
            self.found(found, out);
        }
        if let Body::Discovery(theirs) = message.body {
            let reply = Body::DiscoveryReply {
                device: Discovery {
                    output_path: theirs.output_path,
                    ..self.device
                },
                function_block: None,
            };
            // `new` checked the initiator's own fields, and the output path
            // came from the wire, so the reply can be written.
            let _ = self.send(group, Address::FunctionBlock, message.source, reply, out);
        }
        #[cfg(feature = "pe")]
        if !message.destination.is_broadcast() {
            self.property_received(&message, out);
        }
        Some(message)
    }

    /// Keeps a device that replied to a Discovery, or invalidates its MUID if
    /// another device replied with it.
    fn found(&mut self, found: Discovered, out: &mut impl FnMut(u8, &[u8])) {
        let heard = (found.muid, found.group);
        let again = self.round.contains(&heard);
        let known = self
            .discovered
            .iter_mut()
            .find(|known| known.muid == found.muid);
        let collides = match known {
            // A second reply to one Discovery on one group comes from a second
            // device, even one of the same model.
            Some(_) if again => true,
            Some(known) if known.device.identity == found.device.identity => {
                *known = found;
                false
            }
            Some(_) => true,
            // The second device of a collision that this round already
            // invalidated.
            None if again => return,
            None => {
                self.discovered.push(found);
                false
            }
        };
        if !again {
            self.round.push(heard);
        }
        if collides {
            self.discovered.retain(|known| known.muid != found.muid);
            let body = Body::InvalidateMuid { target: found.muid };
            // The message is the initiator's own, so it can be written.
            let _ = self.send(
                found.group,
                Address::FunctionBlock,
                Muid::BROADCAST,
                body,
                out,
            );
        }
    }

    /// Takes a new MUID, different from the old one and from every known
    /// device's, and forgets the devices, because they hold the old one.
    fn renew(&mut self) {
        let old = self.muid;
        let known = &self.discovered;
        self.muid = self
            .renewal
            .next(|muid| muid == old || known.iter().any(|device| device.muid == muid));
        self.discovered.clear();
        self.round.clear();
        #[cfg(feature = "pe")]
        self.property.forget_all();
    }
}
