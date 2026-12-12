//! An initiator, which finds devices and sends them inquiries and requests.

use alloc::vec::Vec;

use crate::muid::Renewal;
use crate::{Address, Body, Categories, Discovery, Message, Muid, RuleError, WriteError};

/// A device that replied to a Discovery.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Discovered, Discovery, Muid};
///
/// let piano = Discovered { muid: Muid::from_random(2), group: 0, version: 0x02, device: Discovery::default(), function_block: Some(0) };
/// assert_eq!(piano.function_block, Some(0));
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
    /// The function block that it answers for, or `None` when it names none.
    pub function_block: Option<u8>,
}

/// Finds devices with Discovery, and sends them inquiries and requests.
///
/// [`Initiator::receive`] keeps a list of the devices that replied, which
/// [`Initiator::discovered`] returns. It takes a new MUID when an Invalidate
/// MUID names its own, and forgets a device whose MUID one names. When two
/// devices reply with the same MUID, it sends an Invalidate MUID for it, as
/// MIDI-CI section 5.9.2 says, so that both take new ones.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Categories, Discovery, Identity, Initiator, Message, ProfileId};
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 2, model: 1, revision: [0, 1, 0, 0] };
/// let me = Discovery { identity, categories: Categories::PROFILES, max_sysex: 4096, output_path: 0 };
/// let mut initiator = Initiator::new(me, 0x5EED)?;
///
/// let mut sent = Vec::new();
/// initiator.discovery(0, &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())))?;
/// let discovery = Message::read(0, &sent[0].1)?;
/// assert_eq!(discovery.source, initiator.muid());
///
/// // Once a device has replied, ask it which profiles it plays on channel 1.
/// let piano = hapto_ci::Muid::from_random(2);
/// initiator.send(0, Address::Channel(0), piano, Body::ProfileInquiry, &mut |_, _: &[u8]| {})?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Initiator {
    muid: Muid,
    /// What the initiator announces in its Discovery.
    device: Discovery,
    renewal: Renewal,
    discovered: Vec<Discovered>,
    bytes: Vec<u8>,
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
    /// [`RuleError::SysExSize`] if `device` announces a largest SysEx under
    /// 128 bytes, or under 512 with the profile or Property Exchange
    /// categories, which MIDI-CI asks of an initiator of either.
    pub fn new(device: Discovery, random: u32) -> Result<Initiator, RuleError> {
        let asks = Categories::PROFILES | Categories::PROPERTY_EXCHANGE;
        let least = if device.categories.bits() & asks.bits() != 0 {
            512
        } else {
            128
        };
        if device.max_sysex < least {
            return Err(RuleError::SysExSize);
        }
        Ok(Initiator {
            muid: Muid::from_random(random),
            device,
            renewal: Renewal::new(random),
            discovered: Vec::new(),
            bytes: Vec::new(),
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
    /// # Errors
    ///
    /// A [`WriteError`] if the identity that the initiator announces has a
    /// field wider than the wire carries.
    pub fn discovery(
        &mut self,
        group: u8,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<(), WriteError> {
        let body = Body::Discovery(self.device);
        self.send(group, Address::FunctionBlock, Muid::BROADCAST, body, out)
    }

    /// Sends `body` to the device `to` at `address` on `group`, passing its
    /// bytes to `out` without the SysEx's `F0` and `F7`.
    ///
    /// It doesn't check MIDI-CI's rules, so a test can send a message that
    /// breaks one. [`Message::check_rules`] checks them first.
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
    /// echoes would bring back.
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
        if let Body::InvalidateMuid { target } = message.body {
            if target == self.muid {
                self.renew();
            } else {
                self.discovered.retain(|known| known.muid != target);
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
        Some(message)
    }

    /// Keeps a device that replied to a Discovery, or invalidates its MUID if
    /// another device already replied with it.
    fn found(&mut self, found: Discovered, out: &mut impl FnMut(u8, &[u8])) {
        let Some(known) = self
            .discovered
            .iter_mut()
            .find(|known| known.muid == found.muid)
        else {
            self.discovered.push(found);
            return;
        };
        if known.device.identity == found.device.identity {
            *known = found;
            return;
        }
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

    /// Takes a new MUID, different from the old one and from every known
    /// device's, and forgets the devices, which knew the old one.
    fn renew(&mut self) {
        let old = self.muid;
        let known = &self.discovered;
        self.muid = self
            .renewal
            .next(|muid| muid == old || known.iter().any(|device| device.muid == muid));
        self.discovered.clear();
    }
}
