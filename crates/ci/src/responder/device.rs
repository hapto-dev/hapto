//! What a responder answers for: the device, the profiles that it offers, and
//! a change that an initiator asks for.

use alloc::string::String;
use alloc::vec::Vec;

use crate::{Address, Identity, Muid, ProfileId, RuleError};

/// What a [`Responder`](crate::Responder) announces, and where it answers.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Config, Identity};
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0] };
/// let mut config = Config::new(identity);
/// config.max_sysex = 4096;
/// config.product_instance_id = Some("AIMP-0001".into());
/// assert_eq!(config.groups, 1);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Config {
    /// Who the device is.
    pub identity: Identity,
    /// The largest SysEx that the device takes, in bytes with its `F0` and
    /// `F7`, at least 128. 512 by default.
    pub max_sysex: u32,
    /// The function block that the responder answers for, 0 to 31, or `None`
    /// when the device declares none, as over a MIDI 1.0 connection. `None`
    /// by default.
    pub function_block: Option<u8>,
    /// The first UMP group that the responder answers on. 0 by default.
    pub first_group: u8,
    /// How many groups it answers on, from the first, at least 1. 1 by
    /// default.
    pub groups: u8,
    /// The product instance id that an Inquiry: Endpoint Information gets, 1
    /// to 42 printable ASCII characters. `None` by default, which gets a NAK.
    pub product_instance_id: Option<String>,
}

impl Config {
    /// Returns a configuration with the defaults that each field gives.
    #[must_use]
    pub const fn new(identity: Identity) -> Config {
        Config {
            identity,
            max_sysex: 512,
            function_block: None,
            first_group: 0,
            groups: 1,
            product_instance_id: None,
        }
    }

    /// Checks the fields against MIDI-CI's rules, which [`Responder::new`]
    /// needs.
    pub(super) fn check(&self) -> Result<(), RuleError> {
        if self.max_sysex < 128 {
            return Err(RuleError::SysExSize);
        }
        if self.function_block.is_some_and(|block| block > 0x1F) {
            return Err(RuleError::FunctionBlock);
        }
        if self.groups == 0 || self.first_group.saturating_add(self.groups) > 16 {
            return Err(RuleError::Address);
        }
        match &self.product_instance_id {
            Some(id)
                if id.is_empty()
                    || id.len() > 42
                    || !id.bytes().all(|byte| (0x20..=0x7E).contains(&byte)) =>
            {
                Err(RuleError::ProductInstanceId)
            }
            _ => Ok(()),
        }
    }
}

/// A profile that a device offers at one address, on or off.
///
/// # Examples
///
/// An MPE synth offers MPE on channel 1 as its manager channel, for up to 16
/// channels, and has it on for 8:
///
/// ```
/// use hapto_ci::{Offer, ProfileId};
///
/// let mpe = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
/// let offer = Offer { channels: 8, max_channels: 16, ..Offer::channel(mpe, 0, 0, true) };
/// assert_eq!(offer.channels, 8);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Offer {
    /// The profile, at the level that the device supports.
    pub profile: ProfileId,
    /// The UMP group of a channel's or a group's profile. A function block's
    /// profile goes out on the responder's first group, so it ignores this.
    pub group: u8,
    /// Where the device offers it: a channel, which is the manager channel of
    /// a profile on several channels, a group, or the function block.
    pub address: Address,
    /// Whether it's on.
    pub on: bool,
    /// How many channels it plays on at a channel, its manager included, and
    /// 0 at a group or the function block.
    pub channels: u16,
    /// The most channels that it can play on, which an initiator asks for
    /// before it turns a profile of several channels on.
    pub max_channels: u16,
}

impl Offer {
    /// Returns a profile that plays on one channel, 0 to 15.
    #[must_use]
    pub const fn channel(profile: ProfileId, group: u8, channel: u8, on: bool) -> Offer {
        Offer {
            profile,
            group,
            address: Address::Channel(channel),
            on,
            channels: 1,
            max_channels: 1,
        }
    }

    /// Returns a profile of a whole group.
    #[must_use]
    pub const fn group(profile: ProfileId, group: u8, on: bool) -> Offer {
        Offer {
            profile,
            group,
            address: Address::Group,
            on,
            channels: 0,
            max_channels: 0,
        }
    }

    /// Returns a profile of the whole function block.
    #[must_use]
    pub const fn function_block(profile: ProfileId, on: bool) -> Offer {
        Offer {
            profile,
            group: 0,
            address: Address::FunctionBlock,
            on,
            channels: 0,
            max_channels: 0,
        }
    }

    /// Returns whether the offer is at `address` on `group`.
    pub(super) fn is_at(&self, group: u8, address: Address) -> bool {
        self.address == address && (address == Address::FunctionBlock || self.group == group)
    }

    /// Returns whether two offers are the same profile at the same place.
    pub(super) fn same_place(&self, other: &Offer) -> bool {
        self.profile == other.profile && other.is_at(self.group, self.address)
    }
}

/// A profile that an initiator asks a device to turn on or off.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Muid, Offer, ProfileChange, ProfileId};
///
/// let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// let change = ProfileChange {
///     offer: Offer::channel(piano, 0, 0, false),
///     // The highest level that the device supports.
///     requested: piano.with_level(0x7F),
///     on: true,
///     channels: 1,
///     from: Muid::from_random(1),
/// };
/// assert!(change.offer.profile.same_profile(change.requested));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProfileChange {
    /// The device's offer that the request names.
    pub offer: Offer,
    /// The profile as the request names it, whose level may differ from the
    /// offer's, such as `0x7F` for the highest that the device supports.
    pub requested: ProfileId,
    /// Whether to turn it on.
    pub on: bool,
    /// The channels asked for at a channel, the manager included, or 0 when
    /// the request doesn't say, as from MIDI-CI version 1.
    pub channels: u16,
    /// The initiator that asks.
    pub from: Muid,
}

/// The device that a [`Responder`](crate::Responder) answers for.
///
/// # Examples
///
/// A piano with the Piano Profile on channel 1, which an initiator can turn
/// off and on:
///
/// ```
/// use hapto_ci::{Device, Offer, ProfileChange, ProfileId};
///
/// struct Piano {
///     on: bool,
/// }
///
/// impl Device for Piano {
///     fn offers(&self, offers: &mut Vec<Offer>) {
///         let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
///         offers.push(Offer::channel(piano, 0, 0, self.on));
///     }
///
///     fn set_profile(&mut self, change: &ProfileChange) {
///         self.on = change.on;
///     }
/// }
///
/// let mut offers = Vec::new();
/// Piano { on: true }.offers(&mut offers);
/// assert!(offers[0].on);
/// ```
pub trait Device {
    /// Adds every profile that the device offers, on or off, to `offers`.
    fn offers(&self, offers: &mut Vec<Offer>);

    /// Turns a profile on or off, as an initiator asks.
    ///
    /// The responder calls [`Device::offers`] afterwards and reports what it
    /// lists, so the change must show there when this returns. A device that
    /// can't make it leaves the offer as it was. A device that turns another
    /// profile off to turn this one on, because the two can't play together,
    /// changes both offers.
    fn set_profile(&mut self, change: &ProfileChange);

    /// Writes the details of an offer for `target` into `reply`, and returns
    /// whether it has them.
    ///
    /// The profile defines targets `0x40` to `0x7F`, such as the Piano
    /// Profile's features at `0x40`. The responder answers target `0x00`, the
    /// number of channels, from the offer itself. The default has no details,
    /// which gets a NAK.
    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        let _ = (offer, target, reply);
        false
    }

    /// Takes Profile Specific Data for an offer from the initiator `from`, and
    /// writes any data to send back into `reply`.
    ///
    /// The default ignores it.
    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        let _ = (offer, data, from, reply);
    }
}
