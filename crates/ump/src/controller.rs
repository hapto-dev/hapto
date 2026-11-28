//! The MIDI 1.0 controllers that the translation between the protocols
//! depends on. These are bank select, which a MIDI 2.0 program change carries,
//! and the parameter-number controllers, which become one registered or
//! assignable controller. The ones that an exporter ranks are public, and the
//! rest serve only the translation.
//!
//! # Examples
//!
//! ```
//! use hapto_ump::controller;
//!
//! // `Upgrade` consumes data entry and the address bytes to build an RPN or
//! // NRPN.
//! assert!(controller::is_parameter_number(controller::DATA_ENTRY));
//! assert!(controller::is_parameter_number(controller::RPN_MSB));
//! // The mod wheel, controller 1, passes through unchanged.
//! assert!(!controller::is_parameter_number(1));
//! ```

/// Bank select's most significant byte.
pub(crate) const BANK_SELECT: u8 = 0;
/// Data entry's most significant byte, the high byte of an RPN or NRPN value.
pub const DATA_ENTRY: u8 = 6;
/// Bank select's least significant byte.
pub(crate) const BANK_SELECT_LSB: u8 = 32;
/// Data entry's least significant byte, the low byte of an RPN or NRPN value.
pub(crate) const DATA_ENTRY_LSB: u8 = 38;
/// Data increment, which steps the selected parameter up.
pub(crate) const DATA_INCREMENT: u8 = 96;
/// Data decrement, which steps the selected parameter down.
pub(crate) const DATA_DECREMENT: u8 = 97;
/// An NRPN's least significant byte, its index.
pub const NRPN_LSB: u8 = 98;
/// An NRPN's most significant byte, its bank.
pub(crate) const NRPN_MSB: u8 = 99;
/// An RPN's least significant byte, its index.
pub(crate) const RPN_LSB: u8 = 100;
/// An RPN's most significant byte, its bank.
pub const RPN_MSB: u8 = 101;
/// Reset All Controllers, which also sets the parameter number to null
/// (RP-015).
pub(crate) const RESET_ALL_CONTROLLERS: u8 = 121;
/// Both bytes of the null parameter number, which selects nothing.
pub(crate) const NULL: u8 = 127;

/// Returns whether `controller` is one of MIDI 1.0's parameter-number
/// controllers.
///
/// These are data entry, its low byte and the four address bytes, which
/// [`Upgrade`](crate::Upgrade) assembles into an RPN or NRPN, and increment
/// and decrement, which step one.
///
/// # Examples
///
/// ```
/// use hapto_ump::controller::{NRPN_LSB, is_parameter_number};
///
/// assert!(is_parameter_number(NRPN_LSB));
/// // Bank select goes to the next program change instead.
/// assert!(!is_parameter_number(0));
/// ```
pub const fn is_parameter_number(controller: u8) -> bool {
    matches!(
        controller,
        DATA_ENTRY | DATA_ENTRY_LSB | DATA_INCREMENT..=RPN_MSB
    )
}
