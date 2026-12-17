//! Which of MIDI's profiles claims a registered controller or a registered
//! per-note controller, by the rule that
//! [`Plugin::profiles`](crate::Plugin::profiles) states. The VST3 exporter
//! lists a claimed item only where its profile is on, and so do MIDI-CI's
//! controller lists.

use hapto_ci::{Address, Offer, ProfileId};

// The four profiles, at the level that meets each one's minimum
// requirements. A match compares every byte but the level.

/// The Note-On Orchestral Articulation Profile.
pub(crate) const ORCHESTRAL: ProfileId = ProfileId::standard(0x21, 0x01, 0x01, 0x01);
/// The Piano Profile.
pub(crate) const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// The Drawbar Organ Profile.
pub(crate) const DRAWBAR_ORGAN: ProfileId = ProfileId::standard(0x20, 0x01, 0x01, 0x01);
/// The Rotary Speaker Profile.
pub(crate) const ROTARY_SPEAKER: ProfileId = ProfileId::standard(0x22, 0x00, 0x01, 0x01);

/// Returns the profile that claims registered controller `index` of `bank`,
/// if one does.
///
/// Bank 0x20 holds MPE's controllers too, so the Orchestral Articulation
/// Profile claims its two indexes alone. No other profile's specification
/// uses banks 0x40, 0x41 or 0x60, so each claims its whole bank.
pub(crate) const fn registered(bank: u8, index: u8) -> Option<ProfileId> {
    match (bank, index) {
        (0x20, 0x22 | 0x23) => Some(ORCHESTRAL),
        (0x41, _) => Some(PIANO),
        (0x40, _) => Some(DRAWBAR_ORGAN),
        (0x60, _) => Some(ROTARY_SPEAKER),
        _ => None,
    }
}

/// Returns the profile that claims registered per-note controller `number`,
/// if one does.
pub(crate) const fn note_controller(number: u8) -> Option<ProfileId> {
    match number {
        12 => Some(ORCHESTRAL),
        13..=15 => Some(PIANO),
        _ => None,
    }
}

/// Returns whether `offer` is of `profile`, at any level.
pub(crate) fn is(offer: &Offer, profile: ProfileId) -> bool {
    offer.profile.same_profile(profile)
}

/// Calls `reach` with each UMP group and the channels on it, a bit each with
/// channel 1 the lowest, that an offer of `profile` that is on reaches.
pub(crate) fn reached(offers: &[Offer], profile: ProfileId, mut reach: impl FnMut(u8, u16)) {
    for offer in offers.iter().filter(|offer| offer.on && is(offer, profile)) {
        match offer.address {
            Address::Channel(first) => {
                for step in 0..offer.channels.max(1) {
                    let at = u16::from(first).saturating_add(step);
                    let group = offer
                        .group
                        .saturating_add(u8::try_from(at / 16).unwrap_or(16));
                    if group < 16 {
                        reach(group, 1 << (at % 16));
                    }
                }
            }
            Address::Group => reach(offer.group, u16::MAX),
            Address::FunctionBlock => (0..16).for_each(|group| reach(group, u16::MAX)),
        }
    }
}
