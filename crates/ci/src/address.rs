//! Where a MIDI-CI message goes.

/// Where a MIDI-CI message goes, which is the Device ID byte of its header
/// (MIDI-CI section 3.2).
///
/// An inquiry's address is where it's going, and a reply's is where it comes
/// from. Discovery, Property Exchange and most of MIDI-CI's other messages go
/// to the function block. Profile Configuration's messages go to the channel,
/// group or function block that the profile is on.
/// [`Message::check_rules`](crate::Message::check_rules) checks the address
/// that each message allows.
///
/// # Examples
///
/// ```
/// use hapto_ci::Address;
///
/// assert_eq!(Address::from_byte(0x00), Some(Address::Channel(0)));
/// assert_eq!(Address::from_byte(0x7E), Some(Address::Group));
/// assert_eq!(Address::from_byte(0x40), None);
/// assert_eq!(Address::FunctionBlock.to_byte(), Some(0x7F));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Address {
    /// One channel of the message's group, 0 to 15, which is `0x00` to `0x0F`
    /// on the wire.
    Channel(u8),
    /// The whole group, `0x7E`.
    Group,
    /// The whole function block, `0x7F`. Over MIDI 1.0 it's the whole port.
    FunctionBlock,
}

impl Address {
    /// Returns the address that a Device ID byte names, or `None` for any
    /// other byte, such as the `0x10` to `0x7D` that MIDI-CI reserves.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Address> {
        match byte {
            0x00..=0x0F => Some(Address::Channel(byte)),
            0x7E => Some(Address::Group),
            0x7F => Some(Address::FunctionBlock),
            _ => None,
        }
    }

    /// Returns the address's Device ID byte, or `None` for a channel past 15.
    #[must_use]
    pub const fn to_byte(self) -> Option<u8> {
        match self {
            Address::Channel(channel) if channel <= 0x0F => Some(channel),
            Address::Channel(_) => None,
            Address::Group => Some(0x7E),
            Address::FunctionBlock => Some(0x7F),
        }
    }
}
