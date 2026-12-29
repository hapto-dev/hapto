//! The Default Control Change Mapping Profile, which maps a device's control
//! changes to their default functions while it's on, and the values that
//! Reset All Controllers sets them to.
//!
//! The profile is on one channel. A device offers it at [`level::MINIMUM`]
//! when it meets the profile's minimum requirements, or at
//! [`level::PARTIAL`]. It defines no details and no Profile Specific Data.
//!
//! The profile requires a device to send a Profile Disabled Report once its
//! controllers no longer do what the profile's Appendix A says, such as when
//! the user maps the volume (7) to another function. [`is_defined`] returns
//! whether the appendix defines a controller.

use crate::{ProfileId, level};

/// The Default Control Change Mapping Profile, at the level that meets its
/// minimum requirements.
pub const ID: ProfileId = ProfileId::standard(0x21, 0x00, 0x01, level::MINIMUM);

/// What Reset All Controllers sets a control change to while the profile is on,
/// a column of the Default Control Change Mapping Profile's Appendix A.
///
/// # Examples
///
/// A synth resets its controllers as the profile says, and keeps its own
/// default where the profile leaves the value to the device:
///
/// ```
/// use hapto_ci::profiles::cc_map::{RESET, Reset};
///
/// let mut values = [0_u8; 128];
/// values[11] = 40; // expression, turned down
/// values[16] = 90; // a general purpose controller
/// for (value, reset) in values.iter_mut().zip(RESET) {
///     match reset {
///         Reset::Value(default) => *value = default,
///         Reset::DoNotSet | Reset::DeviceSpecific => {}
///     }
/// }
/// assert_eq!((values[11], values[16]), (127, 90));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reset {
    /// This value, 0 to 127.
    Value(u8),
    /// None, so the control change keeps its value.
    DoNotSet,
    /// The device's own default, or none if the device ignores Reset All
    /// Controllers for the control change.
    DeviceSpecific,
}

/// What Reset All Controllers should set each control change to while the
/// profile is on, by control change number (the profile's Appendix A).
///
/// Every controller that the appendix leaves undefined is
/// [`Reset::DeviceSpecific`], and a device may use those controllers as it
/// chooses.
pub const RESET: [Reset; 128] = [
    // 0x00 to 0x07
    KEEP, ZERO, ZERO, OWN, ZERO, ZERO, KEEP, KEEP, // 0x08 to 0x0F
    MID, OWN, KEEP, MAX, ZERO, ZERO, OWN, OWN, // 0x10 to 0x17
    OWN, OWN, OWN, OWN, OWN, OWN, OWN, OWN, // 0x18 to 0x1F
    OWN, OWN, OWN, OWN, OWN, OWN, OWN, OWN, // 0x20 to 0x27
    KEEP, ZERO, ZERO, OWN, ZERO, ZERO, KEEP, KEEP, // 0x28 to 0x2F
    MID, OWN, KEEP, MAX, ZERO, ZERO, OWN, OWN, // 0x30 to 0x37
    OWN, OWN, OWN, OWN, OWN, OWN, OWN, OWN, // 0x38 to 0x3F
    OWN, OWN, OWN, OWN, OWN, OWN, OWN, OWN, // 0x40 to 0x47
    ZERO, ZERO, ZERO, ZERO, ZERO, ZERO, KEEP, KEEP, // 0x48 to 0x4F
    KEEP, KEEP, KEEP, KEEP, KEEP, KEEP, KEEP, KEEP, // 0x50 to 0x57
    OWN, OWN, OWN, OWN, KEEP, OWN, OWN, OWN, // 0x58 to 0x5F
    KEEP, OWN, OWN, KEEP, KEEP, KEEP, KEEP, KEEP, // 0x60 to 0x67
    KEEP, KEEP, MAX, MAX, MAX, MAX, OWN, OWN, // 0x68 to 0x6F
    OWN, OWN, OWN, OWN, OWN, OWN, OWN, OWN, // 0x70 to 0x77
    OWN, OWN, OWN, OWN, OWN, OWN, OWN, OWN, // 0x78 to 0x7F
    KEEP, KEEP, KEEP, KEEP, KEEP, KEEP, KEEP, KEEP,
];

/// Returns whether the profile's Appendix A defines `controller`.
///
/// A device may use a controller that the appendix marks as undefined for
/// anything while the profile is on. The appendix names the general purpose
/// controllers (16 to 19, their low bytes from 48 to 51, and 80 to 83) and
/// sound controller 10 (79), but gives them no fixed function. They count as
/// defined here, so a device that follows this turns the profile off rather
/// than keep it on against its rules. A number past 127 is no control change,
/// so it isn't defined.
///
/// # Examples
///
/// A synth keeps the profile on while its user has mapped only controllers
/// that the profile leaves undefined:
///
/// ```
/// use hapto_ci::profiles::cc_map;
///
/// let stays_on = |mapped: &[u8]| !mapped.iter().copied().any(cc_map::is_defined);
/// assert!(stays_on(&[20, 102]));
/// assert!(!stays_on(&[20, 7])); // the volume
/// ```
pub const fn is_defined(controller: u8) -> bool {
    !matches!(
        controller,
        3 | 9 | 14 | 15 | 20..=31
            // The low bytes of the controllers above.
            | 35 | 41 | 46 | 47 | 52..=63
            | 85..=87 | 89 | 90 | 102..=119
            | 128..
    )
}

/// No value.
const KEEP: Reset = Reset::DoNotSet;
/// The device's own value.
const OWN: Reset = Reset::DeviceSpecific;
/// 0.
const ZERO: Reset = Reset::Value(0);
/// 64, the middle.
const MID: Reset = Reset::Value(64);
/// 127, the most.
const MAX: Reset = Reset::Value(127);
