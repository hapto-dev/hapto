//! The device that a responder replies for, the profiles that it offers, and
//! a change that an initiator requests.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::{Address, Identity, Muid, ProfileId, ReportKinds, ReportRequest};

/// What a [`Responder`](crate::Responder) announces, and the groups that it
/// replies on.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Config, Identity, Responder};
///
/// let identity = Identity { manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0] };
/// let mut config = Config::new(identity);
/// config.max_sysex = 4096;
/// config.function_block = Some(0);
/// config.product_instance_id = Some("UNIT-0001".into());
/// let responder = Responder::new(config, 0x5EED)?;
/// assert_eq!(responder.config().groups, 1);
/// # Ok::<(), hapto_ci::ConfigError>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Config {
    /// Who the device is.
    pub identity: Identity,
    /// The largest SysEx that the device takes, in bytes with its `F0` and
    /// `F7`, up to 28 bits. MIDI-CI asks for at least 512 from a device that
    /// announces Profile Configuration or Property Exchange, and 128 from one
    /// that announces neither. 512 by default.
    pub max_sysex: u32,
    /// Whether the Reply to Discovery announces Profile Configuration. A device
    /// that never offers a profile clears it, as MIDI-CI section 7.13 asks.
    /// Set by default.
    pub profiles: bool,
    /// The function block that the responder replies for, 0 to 31, or `None`
    /// when the device declares none, as over a MIDI 1.0 connection. `None`
    /// by default.
    pub function_block: Option<u8>,
    /// The first UMP group that the responder replies on. 0 by default.
    pub first_group: u8,
    /// How many groups it replies on, from the first, at least 1. A device
    /// that declares no function block has one group. 1 by default.
    pub groups: u8,
    /// The product instance id that an Inquiry: Endpoint Information gets, 1
    /// to 42 printable ASCII characters, such as a serial number. `None` by
    /// default, which gets a NAK. The responder also seeds the MUIDs that it
    /// takes after its first with it, as MIDI-CI's Appendix A suggests.
    pub product_instance_id: Option<String>,
    /// The largest message that the device can send, in bytes with its `F0`
    /// and `F7`, or `None` when only each destination's largest SysEx limits
    /// it. A longer reply goes out as a NAK, but a reply of Property
    /// Exchange goes out in chunks that fit. `None` by default.
    pub max_reply: Option<u32>,
    /// What the device's Property Exchange serves, or `None` for a device
    /// without it, which refuses Property Exchange with a NAK. With it, the
    /// Reply to Discovery announces Property Exchange. `None` by default.
    #[cfg(feature = "pe")]
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    pub property_exchange: Option<super::PropertyExchange>,
    /// The kinds of message that the device reports in a MIDI Message
    /// Report. With any, the Reply to Discovery announces Process Inquiry,
    /// the responder replies to it, and the device sends each report through
    /// [`Device::report`], which it then implements. With none, the
    /// responder refuses Process Inquiry with a NAK. Bits that MIDI-CI
    /// reserves are ignored. None by default.
    pub report: ReportKinds,
    /// The channels that the device uses on each of its groups, a bit each
    /// with channel 1 the lowest. A MIDI Message Report covers only these,
    /// and one at another channel gets a NAK. Every channel by default.
    pub channels: u16,
}

impl Config {
    /// Returns a configuration with the defaults that each field gives.
    #[must_use]
    pub const fn new(identity: Identity) -> Config {
        Config {
            identity,
            max_sysex: 512,
            profiles: true,
            function_block: None,
            first_group: 0,
            groups: 1,
            product_instance_id: None,
            max_reply: None,
            #[cfg(feature = "pe")]
            property_exchange: None,
            report: ReportKinds::NONE,
            channels: 0xFFFF,
        }
    }

    /// Checks the fields against MIDI-CI's rules and the widths that the wire
    /// carries.
    pub(super) fn check(&self) -> Result<(), ConfigError> {
        #[cfg(feature = "pe")]
        let properties = self.property_exchange.is_some();
        #[cfg(not(feature = "pe"))]
        let properties = false;
        let least = if self.profiles || properties {
            512
        } else {
            128
        };
        if self.max_sysex < least || self.max_sysex > 0x0FFF_FFFF {
            return Err(ConfigError::SysExSize);
        }
        if !self.identity.fits() {
            return Err(ConfigError::Identity);
        }
        if self.function_block.is_some_and(|block| block > 0x1F) {
            return Err(ConfigError::FunctionBlock);
        }
        let past = self.first_group.saturating_add(self.groups) > 16;
        let several = self.function_block.is_none() && self.groups > 1;
        if self.groups == 0 || past || several {
            return Err(ConfigError::Groups);
        }
        #[cfg(feature = "pe")]
        if self.property_exchange.as_ref().is_some_and(|pe| !pe.fits()) {
            return Err(ConfigError::PropertyExchange);
        }
        match &self.product_instance_id {
            Some(id)
                if id.is_empty()
                    || id.len() > 42
                    || !id.bytes().all(|byte| (0x20..=0x7E).contains(&byte)) =>
            {
                Err(ConfigError::ProductInstanceId)
            }
            _ => Ok(()),
        }
    }
}

/// Why a [`Config`] can't make a [`Responder`](crate::Responder), or a
/// [`Discovery`](crate::Discovery) an [`Initiator`](crate::Initiator).
///
/// # Examples
///
/// ```
/// use hapto_ci::{Config, ConfigError, Identity, Responder};
///
/// // A device that announces Profile Configuration takes at least 512 bytes.
/// let mut config = Config::new(Identity::default());
/// config.max_sysex = 256;
/// assert_eq!(Responder::new(config.clone(), 1).err(), Some(ConfigError::SysExSize));
/// config.profiles = false;
/// assert!(Responder::new(config, 1).is_ok());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConfigError {
    /// The largest SysEx is under the least that MIDI-CI allows, or wider
    /// than 28 bits.
    SysExSize,
    /// The identity has a family or a model wider than 14 bits, or a byte
    /// with its top bit set, which the wire can't carry.
    Identity,
    /// The function block is past 31.
    FunctionBlock,
    /// There is no group, a group is past the sixteenth, or there are several
    /// groups without a function block.
    Groups,
    /// The product instance id isn't 1 to 42 printable ASCII characters.
    ProductInstanceId,
    /// Property Exchange's configuration names the device with an empty
    /// name, or announces requests at once outside 1 to 127.
    PropertyExchange,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ConfigError::SysExSize => "a largest SysEx that MIDI-CI doesn't allow",
            ConfigError::Identity => "an identity wider than the wire carries",
            ConfigError::FunctionBlock => "a function block past 31",
            ConfigError::Groups => "groups that MIDI-CI doesn't allow",
            ConfigError::ProductInstanceId => "a product instance id that isn't printable ASCII",
            ConfigError::PropertyExchange => {
                "a Property Exchange configuration that MIDI-CI doesn't allow"
            }
        })
    }
}

impl core::error::Error for ConfigError {}

/// A profile that a device offers at one address, on or off.
///
/// # Examples
///
/// An MPE synth offers MPE with its manager on channel 1, for up to 16
/// channels, and has it on for 8:
///
/// ```
/// use hapto_ci::{Device, Offer, ProfileChange, ProfileId};
///
/// struct Synth {
///     voices: u16,
/// }
///
/// impl Device for Synth {
///     fn offers(&self, offers: &mut Vec<Offer>) {
///         let mpe = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
///         offers.push(Offer { channels: self.voices, max_channels: 16, ..Offer::channel(mpe, 0, 0, self.voices > 0) });
///     }
///     fn set_profile(&mut self, change: &ProfileChange) {
///         self.voices = if change.on { change.channels.clamp(2, 16) } else { 0 };
///     }
/// }
///
/// let mut offers = Vec::new();
/// Synth { voices: 8 }.offers(&mut offers);
/// assert_eq!((offers[0].on, offers[0].channels), (true, 8));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Offer {
    /// The profile, at the level that the device supports.
    pub profile: ProfileId,
    /// The UMP group of a channel's or a group's profile. A function block's
    /// profile ignores it.
    pub group: u8,
    /// Where the device offers it: a channel, which is the manager channel of
    /// a profile on several channels, a group, or the function block.
    pub address: Address,
    /// Whether it's on.
    pub on: bool,
    /// How many channels it plays on at a channel, its manager included. The
    /// reports of a profile at a group or the function block carry 0, so
    /// this is ignored there.
    pub channels: u16,
    /// The most channels that it can play on at a channel, which an initiator
    /// reads before it turns a profile of several channels on.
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

    /// Returns whether two offers are the same profile at the same place, at
    /// any level, so that an inquiry about one also names the other.
    pub(super) fn same_place_at_any_level(&self, other: &Offer) -> bool {
        self.profile.same_profile(other.profile) && other.is_at(self.group, self.address)
    }

    /// Returns the group that a message about the offer goes out on, which is
    /// `block` for a function block's offer.
    pub(super) fn group_or(&self, block: u8) -> u8 {
        if self.address == Address::FunctionBlock {
            block
        } else {
            self.group
        }
    }
}

/// A profile that an initiator requests a device to turn on or off, which
/// [`Device::set_profile`] takes.
///
/// # Examples
///
/// A piano turns its profile on at the level that it supports, whatever level
/// the request names:
///
/// ```
/// use hapto_ci::{Device, Offer, ProfileChange, ProfileId};
///
/// const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
///
/// struct Piano {
///     on: bool,
/// }
///
/// impl Device for Piano {
///     fn offers(&self, offers: &mut Vec<Offer>) {
///         offers.push(Offer::channel(PIANO, 0, 0, self.on));
///     }
///     fn set_profile(&mut self, change: &ProfileChange) {
///         // `0x7F` requests the highest level, and the offer has it.
///         if change.offer.profile.same_profile(change.requested) {
///             self.on = change.on;
///         }
///     }
/// }
///
/// let mut piano = Piano { on: false };
/// let change = ProfileChange {
///     offer: Offer::channel(PIANO, 0, 0, false),
///     requested: PIANO.with_level(0x7F),
///     on: true,
///     channels: 1,
///     from: hapto_ci::Muid::from_random(1),
/// };
/// piano.set_profile(&change);
/// assert!(piano.on);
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
    /// The channels requested at a channel, the manager included, or 0 when
    /// the request names none, as one of MIDI-CI version 1 doesn't.
    pub channels: u16,
    /// The MUID of the initiator that sent the request.
    pub from: Muid,
}

/// The device that a [`Responder`](crate::Responder) replies for.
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
    ///
    /// The responder ignores an offer on a group that it doesn't reply on,
    /// and the second of two offers of one profile at one place.
    fn offers(&self, offers: &mut Vec<Offer>);

    /// Turns a profile on or off, as an initiator requests.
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
    /// MIDI-CI keeps targets `0x00` to `0x3F` for registered data, whose
    /// format is the same for every profile, and leaves `0x40` to `0x7F` to
    /// each profile, though some profiles put their own details at `0x01`, as
    /// [`profiles`](crate::profiles) explains. The responder replies to target
    /// `0x00`, the number of channels, from the offer, and the device writes
    /// each other target that it has, in the format that its profile gives,
    /// which the profile's module in [`profiles`](crate::profiles) writes. The
    /// default returns `false`, so the inquiry gets a NAK.
    ///
    /// For an offer of the drum map, the responder also calls it at each tick
    /// while there is an initiator to send changed details to, as
    /// [`Responder::tick`](crate::Responder::tick) says. So it should write
    /// what the device already holds, and allocate nothing of its own.
    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        let _ = (offer, target, reply);
        false
    }

    /// Takes Profile Specific Data for an offer from the initiator `from`, and
    /// writes any data to send back into `reply`.
    ///
    /// The default ignores it and sends nothing back.
    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        let _ = (offer, data, from, reply);
    }

    /// Takes a MIDI Message Report that an initiator requests, and returns
    /// whether the device sends it.
    ///
    /// The device sends the report as [`ReportRequest`] says, now or later,
    /// in the stream that carries both its SysEx and its other MIDI, so the
    /// report stays in order. The responder calls it for a device whose
    /// [`Config::report`] names a kind, for every report that it accepts, in
    /// the order asked. That includes a report of no data, for which the
    /// device sends the beginning and the end alone, so that one never
    /// overtakes a report of data asked for before it.
    ///
    /// When this returns `false`, the responder sends a NAK with
    /// [`nak::ERROR`](crate::nak::ERROR), which asks the initiator to try
    /// again. The default returns `false`, so a device that names kinds in
    /// [`Config::report`] implements this too.
    fn report(&mut self, request: &ReportRequest) -> bool {
        let _ = request;
        false
    }

    /// Adds the device's programs to `programs`, in the order that
    /// `ProgramList` lists them, and marks the one that it plays now with
    /// [`Programs::set_current`](crate::Programs::set_current). An initiator
    /// selects a program with bank select and Program Change.
    ///
    /// The responder passes an empty list, and calls this as
    /// [`PropertyExchange`](crate::PropertyExchange) says, never at a tick
    /// without a subscriber. While the device lists at least one
    /// program, the responder serves `ProgramList` and names the current
    /// program in `ChannelList`. Because [`Programs`](crate::Programs) keeps
    /// its strings, a device that lists the same programs again allocates
    /// nothing, as long as this method allocates nothing of its own. The
    /// default lists none.
    ///
    /// # Examples
    ///
    /// An organ lists its two registrations, and plays the second:
    ///
    /// ```
    /// use hapto_ci::{BankPc, Device, Offer, ProfileChange, Programs};
    ///
    /// struct Organ;
    ///
    /// impl Device for Organ {
    ///     fn offers(&self, _: &mut Vec<Offer>) {}
    ///     fn set_profile(&mut self, _: &ProfileChange) {}
    ///
    ///     fn programs(&self, programs: &mut Programs) {
    ///         for (place, title) in ["Full", "Flutes"].into_iter().enumerate() {
    ///             let Some(bank_pc) = BankPc::from_place(place) else {
    ///                 break;
    ///             };
    ///             programs.push(title, bank_pc).category("Organ");
    ///         }
    ///         programs.set_current(1);
    ///     }
    /// }
    ///
    /// let mut programs = Programs::new();
    /// Organ.programs(&mut programs);
    /// let current = programs.current_entry().map(|program| program.title());
    /// assert_eq!(current, Some("Flutes"));
    /// ```
    #[cfg(feature = "pe")]
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    fn programs(&self, programs: &mut crate::Programs) {
        let _ = programs;
    }

    /// Adds the controllers that the device reads and sends to
    /// `controllers`, each with the labels of its values, if it has any.
    ///
    /// The responder passes an empty list, and calls this as
    /// [`PropertyExchange`](crate::PropertyExchange) says, never at a tick
    /// without a subscriber. While the device lists a controller, the
    /// responder serves the three lists and links `ChCtrlList` from
    /// `ChannelList`'s entry at channel 1. Because
    /// [`Controllers`](crate::Controllers) keeps its strings, a device that
    /// lists the same controllers again allocates nothing, as long as this
    /// method allocates nothing of its own. The default lists none.
    ///
    /// # Examples
    ///
    /// A synth lists the sustain pedal and the modulation wheel that it
    /// reads, the pedal first. A controller is one that the device reads and
    /// doesn't send unless the builder says otherwise:
    ///
    /// ```
    /// use hapto_ci::{ControllerMessage, Controllers, Device, Offer, ProfileChange, TypeHint};
    ///
    /// struct Synth;
    ///
    /// impl Device for Synth {
    ///     fn offers(&self, _: &mut Vec<Offer>) {}
    ///     fn set_profile(&mut self, _: &ProfileChange) {}
    ///
    ///     fn controllers(&self, controllers: &mut Controllers) {
    ///         controllers
    ///             .push("Sustain", ControllerMessage::ControlChange(64))
    ///             .priority(1)
    ///             .hint(TypeHint::Momentary);
    ///         controllers.push("Modulation", ControllerMessage::ControlChange(1));
    ///     }
    /// }
    ///
    /// let mut controllers = Controllers::new();
    /// Synth.controllers(&mut controllers);
    /// assert_eq!(controllers.len(), 2);
    /// ```
    #[cfg(feature = "pe")]
    #[cfg_attr(docsrs, doc(cfg(feature = "pe")))]
    fn controllers(&self, controllers: &mut crate::Controllers) {
        let _ = controllers;
    }
}
