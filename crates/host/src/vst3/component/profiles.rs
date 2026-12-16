//! Which items of VST3's interfaces each of a plugin's MIDI-CI profiles
//! claims, and where each item lists, by the rule that
//! [`Plugin::profiles`](crate::Plugin::profiles) states.
//!
//! The lists come from the offers and the articulations that the host last
//! read, which the engine keeps on the main thread and changes only at a tick
//! that restarts the component with the flags of the lists that moved
//! ([`changed`]). While no offer that the host read claims an item, every
//! list is the one that the plugin's declarations make, on any thread.

use hapto_ci::{Address, Offer, ProfileId};
use hapto_midi::{Articulations, Channel, Group};

use super::Component;
use super::articulations::shown;
use super::expression::listed_on;
use super::mapping::registered_list;
use super::midi::CHANNELS;
use crate::Plugin;
use crate::engine::Restart;

// The four profiles, at the level that meets each one's minimum
// requirements. A match compares every byte but the level.

/// The Note-On Orchestral Articulation Profile.
const ORCHESTRAL: ProfileId = ProfileId::standard(0x21, 0x01, 0x01, 0x01);
/// The Piano Profile.
const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// The Drawbar Organ Profile.
const DRAWBAR_ORGAN: ProfileId = ProfileId::standard(0x20, 0x01, 0x01, 0x01);
/// The Rotary Speaker Profile.
const ROTARY_SPEAKER: ProfileId = ProfileId::standard(0x22, 0x00, 0x01, 0x01);

/// An item of VST3's interfaces that a profile can claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Item {
    /// The orchestral articulations: `IInfo`'s table, and the note-on
    /// attribute types that carry them.
    Articulations,
    /// A registered per-note controller, listed as a note expression.
    NoteController(u8),
    /// A registered controller, by bank and index, listed through
    /// `IMidiMapping2`.
    Registered(u8, u8),
}

impl Item {
    /// Returns the profile that claims the item, if one does.
    ///
    /// Bank 0x20 holds MPE's controllers too, so the Orchestral Articulation
    /// Profile claims its two indexes alone. No other profile's
    /// specification uses banks 0x40, 0x41 or 0x60, so each claims its whole
    /// bank.
    fn profile(self) -> Option<ProfileId> {
        match self {
            Item::Articulations
            | Item::NoteController(12)
            | Item::Registered(0x20, 0x22 | 0x23) => Some(ORCHESTRAL),
            Item::NoteController(13..=15) | Item::Registered(0x41, _) => Some(PIANO),
            Item::Registered(0x40, _) => Some(DRAWBAR_ORGAN),
            Item::Registered(0x60, _) => Some(ROTARY_SPEAKER),
            Item::NoteController(_) | Item::Registered(..) => None,
        }
    }
}

/// What the host last read of the plugin's profiles and articulations,
/// which says where each item lists.
#[derive(Debug, Clone, Copy)]
pub(super) struct Told<'a> {
    /// The profiles that the plugin offered.
    offers: &'a [Offer],
    /// The articulations that the plugin played, by group and then by
    /// channel.
    played: &'a [[Articulations; 16]],
}

impl<'a> Told<'a> {
    /// No profiles and no articulations, for a plugin whose offers, as the
    /// host last read them, claim no item.
    pub(super) const NOTHING: Told<'static> = Told {
        offers: &[],
        played: &[],
    };

    /// Returns what the host read of `offers` and `played`.
    pub(super) fn new(offers: &'a [Offer], played: &'a [[Articulations; 16]]) -> Told<'a> {
        Told { offers, played }
    }

    /// Returns whether `item` lists on `channel` of `group`'s bus: on every
    /// channel while no offer claims it, and otherwise where an offer of its
    /// profile that is on reaches.
    pub(super) fn lists(self, item: Item, group: Group, channel: Channel) -> bool {
        match item.profile() {
            Some(profile) if self.offers.iter().any(|offer| is(offer, profile)) => {
                self.reaches(item, group, channel)
            }
            _ => true,
        }
    }

    /// Returns whether an offer that is on, of the profile that claims
    /// `item`, reaches `channel` of `group`'s bus.
    pub(super) fn reaches(self, item: Item, group: Group, channel: Channel) -> bool {
        let Some(profile) = item.profile() else {
            return false;
        };
        self.offers.iter().any(|offer| {
            offer.on
                && is(offer, profile)
                && match offer.address {
                    Address::Channel(at) => offer.group == group.wire() && at == channel.wire(),
                    Address::Group => offer.group == group.wire(),
                    Address::FunctionBlock => true,
                }
        })
    }

    /// Returns the articulations that the plugin played on `channel` of
    /// `group`, or `None` for a group past those that were read.
    pub(super) fn played(self, group: Group, channel: Channel) -> Option<Articulations> {
        self.played
            .get(group.index())?
            .get(channel.index())
            .copied()
    }
}

impl<P: Plugin> Component<P> {
    /// Returns what `read` makes of what the host last read of the plugin's
    /// profiles and articulations.
    ///
    /// While no offer that the host read claims an item, which is always so
    /// for a plugin without a MIDI-CI identity and before `initialize`,
    /// `read` gets [`Told::NOTHING`] on any thread, without the engine. Once
    /// one does, the offers are the engine's main-thread state, so this
    /// returns `None` for a call that the threading rule refuses, which
    /// counts as a fault.
    pub(super) fn with_told<R>(&self, read: impl FnOnce(Told<'_>) -> R) -> Option<R> {
        match self.engine() {
            Some(engine) if engine.told_claims() => {
                engine.with_told(|offers, played| read(Told::new(offers, played)))
            }
            _ => Some(read(Told::NOTHING)),
        }
    }
}

/// Returns whether one of `offers` is of a profile that claims items.
pub(super) fn claims(offers: &[Offer]) -> bool {
    let claimants = [ORCHESTRAL, PIANO, DRAWBAR_ORGAN, ROTARY_SPEAKER];
    offers
        .iter()
        .any(|offer| claimants.iter().any(|profile| is(offer, *profile)))
}

/// Returns whether `offer` is of `profile`, at any level.
fn is(offer: &Offer, profile: ProfileId) -> bool {
    offer.profile.same_profile(profile)
}

/// Returns what a host must read again when plugin `P`'s profiles or
/// articulations change from what `before` holds to what `now` holds: the
/// note expressions, the articulations or the MIDI 2.0 controllers of any
/// channel where they list another item. A change that moves no item, such
/// as one of a profile that claims none of the plugin's items, or of
/// articulations that a profile keeps off every channel, returns no
/// restart.
pub(super) fn changed<P: Plugin>(before: Told<'_>, now: Told<'_>) -> Restart {
    let declared = P::INFO.note_controllers;
    let mut restart = Restart::default();
    for (group, channel) in event_channels::<P>() {
        let was = listed_on(declared, before, group, channel);
        restart.note_expressions |= !was.eq(listed_on(declared, now, group, channel));
        restart.articulations |= shown(before, group, channel) != shown(now, group, channel);
    }
    restart.controllers = !registered_list::<P>(before).eq(registered_list::<P>(now));
    restart
}

/// Returns each channel of each event bus of plugin `P`, group by group, or
/// none for a plugin that takes no MIDI.
fn event_channels<P: Plugin>() -> impl Iterator<Item = (Group, Channel)> {
    let groups = if P::INFO.midi_input {
        P::INFO.midi_groups
    } else {
        0
    };
    (0..groups).flat_map(|group| {
        (0..CHANNELS)
            .filter_map(|channel| u8::try_from(channel).ok())
            .map(move |channel| (Group::from_wire(group), Channel::from_wire(channel)))
    })
}

#[cfg(test)]
mod tests;
