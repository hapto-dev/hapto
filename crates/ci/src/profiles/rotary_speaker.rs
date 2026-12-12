//! The Rotary Speaker Profile, for a rotating speaker, an effect that emulates
//! one, or an instrument's section that does.
//!
//! The profile's messages are a channel's, at level 1, the one level that it
//! defines. It defines no details and no Profile Specific Data.

use crate::{ProfileId, level};

/// The Rotary Speaker Profile, at level 1.
pub const ID: ProfileId = ProfileId::standard(0x22, 0x00, 0x01, level::MINIMUM);
