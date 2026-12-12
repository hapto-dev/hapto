//! The General MIDI 2 Profile, for a device that plays General MIDI 2 on every
//! channel of its function block.
//!
//! The profile is a function block's, so its messages go to
//! [`Address::FunctionBlock`](crate::Address::FunctionBlock), at level 1, the
//! one level that it defines. It plays on 16 channels for each group of the
//! function block, or on the 16 of a MIDI 1.0 connection. It defines no
//! details and no Profile Specific Data. A device that also turns General
//! MIDI on with General MIDI's own System On message reports the profile on.

use crate::{ProfileId, level};

/// The General MIDI 2 Profile, at level 1.
pub const ID: ProfileId = ProfileId::standard(0x00, 0x00, 0x01, level::MINIMUM);
