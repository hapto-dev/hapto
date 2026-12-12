//! The Default Control Change Mapping Profile, which maps a device's control
//! changes to their default functions while it's on.
//!
//! The profile is on one channel. A device offers it at [`level::MINIMUM`]
//! when it meets the profile's minimum requirements, or at
//! [`level::PARTIAL`]. It defines no details and no Profile Specific Data.

use crate::{ProfileId, level};

/// The Default Control Change Mapping Profile, at the level that meets its
/// minimum requirements.
pub const ID: ProfileId = ProfileId::standard(0x21, 0x00, 0x01, level::MINIMUM);
