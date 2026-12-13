//! The General MIDI 2 Profile, for a device that plays General MIDI 2 on every
//! channel of its function block.
//!
//! The profile has one level, level 1. It's a function block's profile, so
//! its messages go to
//! [`Address::FunctionBlock`](crate::Address::FunctionBlock), and it plays on
//! 16 channels for each group of the function block, or on the 16 of a MIDI
//! 1.0 connection. It defines no details and no Profile Specific Data.
//!
//! A device may also turn General MIDI on and off with General MIDI's own
//! messages. One that turns it on for a General MIDI 1 or a General MIDI 2
//! System On sends a Profile Enabled Report, and one that turns it off for a
//! General MIDI System Off sends a Profile Disabled Report.

use crate::{ProfileId, level};

/// The General MIDI 2 Profile, at level 1.
pub const ID: ProfileId = ProfileId::standard(0x00, 0x00, 0x01, level::MINIMUM);
