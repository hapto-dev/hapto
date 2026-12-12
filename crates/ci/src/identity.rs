//! What a device says about itself in Discovery.

use core::ops::BitOr;

/// Who a device is, as Discovery and its reply say (MIDI-CI section 5.5).
///
/// A one-byte manufacturer ID goes on the wire as the ID and two zero bytes,
/// so `0x7D`, which MIDI reserves for research and development, is
/// `[0x7D, 0, 0]`. The family and the model are 14 bits each. The device
/// defines the four bytes of its software revision, and changes them when its
/// MIDI-CI support changes.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
///
/// let piano = Identity {
///     manufacturer: [0x7D, 0, 0],
///     family: 1,
///     model: 1,
///     // Version 0.1.0.
///     revision: [0, 1, 0, 0],
/// };
/// let device = Discovery { identity: piano, categories: Categories::PROFILES, max_sysex: 512, output_path: 0 };
/// let discovery = Message::new(0, Address::FunctionBlock, Muid::from_random(1), Muid::BROADCAST, Body::Discovery(device));
/// let mut bytes = Vec::new();
/// discovery.write(&mut bytes)?;
/// // The manufacturer, family and model follow the header's 13 bytes.
/// assert_eq!(&bytes[13..20], &[0x7D, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00]);
/// # Ok::<(), hapto_ci::WriteError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Identity {
    /// The SysEx manufacturer ID, three bytes, or one byte and two zeros.
    pub manufacturer: [u8; 3],
    /// The device family, 14 bits.
    pub family: u16,
    /// The model within the family, 14 bits.
    pub model: u16,
    /// The software revision, in a form that the device defines.
    pub revision: [u8; 4],
}

#[cfg(feature = "alloc")]
impl Identity {
    /// Returns whether the wire can carry every field: a family and a model
    /// of 14 bits, and bytes without their top bit.
    pub(crate) fn fits(&self) -> bool {
        self.family <= 0x3FFF
            && self.model <= 0x3FFF
            && self
                .manufacturer
                .iter()
                .chain(&self.revision)
                .all(|byte| *byte <= 0x7F)
    }
}

/// The MIDI-CI categories that a device supports, as Discovery announces them
/// (MIDI-CI section 5.5, Table 7).
///
/// Every device supports MIDI-CI's management messages, which have no bit. A
/// bit that MIDI-CI reserves is kept, so a message that carries one writes it
/// back.
///
/// # Examples
///
/// ```
/// use hapto_ci::Categories;
///
/// let piano = Categories::PROFILES | Categories::PROCESS_INQUIRY;
/// assert!(piano.contains(Categories::PROFILES));
/// assert!(!piano.contains(Categories::PROPERTY_EXCHANGE));
/// assert_eq!(piano.bits(), 0x14);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Categories(u8);

impl Categories {
    /// No category beyond management.
    pub const NONE: Categories = Categories(0);
    /// Protocol Negotiation, which MIDI-CI v1.2 deprecates (bit 1).
    pub const PROTOCOL_NEGOTIATION: Categories = Categories(0x02);
    /// Profile Configuration (bit 2).
    pub const PROFILES: Categories = Categories(0x04);
    /// Property Exchange (bit 3).
    pub const PROPERTY_EXCHANGE: Categories = Categories(0x08);
    /// Process Inquiry (bit 4).
    pub const PROCESS_INQUIRY: Categories = Categories(0x10);

    /// Returns the categories that a Discovery byte names, keeping its
    /// reserved bits, or `None` if its top bit is set, which no SysEx data
    /// byte may set.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Option<Categories> {
        if bits > 0x7F {
            None
        } else {
            Some(Categories(bits))
        }
    }

    /// Returns the categories as Discovery's byte.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns whether every category of `other` is in `self`.
    #[must_use]
    pub const fn contains(self, other: Categories) -> bool {
        self.0 & other.0 == other.0
    }
}

impl BitOr for Categories {
    type Output = Categories;

    fn bitor(self, other: Categories) -> Categories {
        Categories(self.0 | other.0)
    }
}
