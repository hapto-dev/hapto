//! The General MIDI 2 Single Channel Profile, for a device that plays a
//! General MIDI 2 melody channel on one channel.
//!
//! The profile is on one channel, at level 1, the one level that it defines.
//! It doesn't include General MIDI 2's rhythm channel, and it defines no
//! details and no Profile Specific Data.

use crate::{ProfileId, level};

/// The General MIDI 2 Single Channel Profile, at level 1.
pub const ID: ProfileId = ProfileId::standard(0x20, 0x02, 0x01, level::MINIMUM);
