//! The DAW's part in MIDI-CI, which the dev host plays in VST3.
//!
//! A VST3 host replies to MIDI-CI for its plugins, and VST3 has no interface
//! that lists a plugin's profiles. So the host can only tell a profile from
//! the items that the plugin lists through VST3's other interfaces, its
//! articulations, note expressions and MIDI 2.0 controllers. [`Lists`] holds
//! what the dev host reads there, and [`Daw`] replies from it with
//! `hapto-ci`'s responder, under a MUID and an identity of its own.
//!
//! The dev host takes a profile to be on at each channel where the plugin
//! lists one of the profile's items. That has two limits, which the page
//! says. A profile that is off lists nothing, so it looks like one that the
//! plugin lacks. And the items of a profile that the plugin doesn't offer list
//! on every channel, so that profile looks on there.

use hapto_host::ci::profiles::{drawbar_organ, orchestral, piano, rotary_speaker};
use hapto_host::ci::{Config, Device, Identity, Offer, ProfileChange, ProfileId, Responder};
use hapto_host::{Plugin, vst3};
use serde_json::{Value as Json, json};

use super::{MAX_SYSEX, TAB_IDENTITY, random};

/// The most event buses that a plugin has, one for each group of MIDI.
const BUSES: usize = 16;
/// The channels of a bus.
const CHANNELS: u8 = 16;

/// The identity that the DAW names: the tab's own, with a model of its own.
/// A VST3 host can't read the identity that the plugin names for MIDI-CI, so
/// the DAW doesn't name that one.
const IDENTITY: Identity = Identity {
    model: 1,
    ..TAB_IDENTITY
};

/// The profiles that have items in VST3's interfaces, each with its name.
const PROFILES: [(ProfileId, &str); 4] = [
    (orchestral::ID, "Note-On Orchestral Articulation"),
    (piano::ID, "Piano"),
    (drawbar_organ::ID, "Drawbar Organ"),
    (rotary_speaker::ID, "Rotary Speaker"),
];

/// Returns the profile whose specification defines registered per-note
/// controller `number`, if one of [`PROFILES`] does.
const fn of_note_controller(number: u8) -> Option<ProfileId> {
    match number {
        12 => Some(orchestral::ID),
        13..=15 => Some(piano::ID),
        _ => None,
    }
}

/// Returns the profile whose specification defines registered controller
/// `index` of `bank`, if one of [`PROFILES`] does. Bank 0x20 holds MPE's
/// controllers too, so two of its indexes alone are the orchestral profile's.
const fn of_registered(bank: u8, index: u8) -> Option<ProfileId> {
    match (bank, index) {
        (0x20, 0x22 | 0x23) => Some(orchestral::ID),
        (0x40, _) => Some(drawbar_organ::ID),
        (0x41, _) => Some(piano::ID),
        (0x60, _) => Some(rotary_speaker::ID),
        _ => None,
    }
}

/// The VST3 interface that lists an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Through {
    /// `NoteOnOrchestralArticulation::IInfo`.
    Articulations,
    /// `INoteExpressionController`.
    NoteExpressions,
    /// `IMidiMapping2`.
    Controllers,
}

impl Through {
    /// Returns the interface's name.
    const fn name(self) -> &'static str {
        match self {
            Through::Articulations => "NoteOnOrchestralArticulation::IInfo",
            Through::NoteExpressions => "INoteExpressionController",
            Through::Controllers => "IMidiMapping2",
        }
    }
}

/// What tells one item of the lists from another, whatever their names.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Key {
    /// The articulations of a channel, in words.
    Articulations(String),
    /// A note expression's VST3 type.
    NoteExpression(u32),
    /// A controller mapped to the parameter `id`.
    Controller {
        registered: bool,
        bank: u8,
        index: u8,
        id: u32,
    },
}

impl Key {
    /// Returns the interface that lists the item.
    const fn through(&self) -> Through {
        match self {
            Key::Articulations(_) => Through::Articulations,
            Key::NoteExpression(_) => Through::NoteExpressions,
            Key::Controller { .. } => Through::Controllers,
        }
    }
}

/// One thing that the plugin lists through VST3's interfaces, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    key: Key,
    name: String,
    /// The profile that it is a sign of, if one defines it.
    profile: Option<ProfileId>,
    /// The channels where the plugin lists it, a bit each with channel 1 the
    /// lowest, for each event bus.
    places: [u16; BUSES],
}

/// What a VST3 host reads of a plugin that can say which MIDI-CI profiles it
/// has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lists {
    /// The event input buses, one for each group of MIDI that the plugin
    /// takes.
    buses: u8,
    /// In the order that the plugin lists them, by interface.
    items: Vec<Item>,
}

impl Lists {
    /// Reads the lists of `host`'s plugin on every channel of every event
    /// input bus, as a VST3 host does.
    ///
    /// Thread: main.
    pub(crate) fn read<P: Plugin>(host: &vst3::TestHost<P>) -> Lists {
        let buses = u8::try_from(host.event_inputs().min(BUSES)).unwrap_or(0);
        let mut lists = Lists {
            buses,
            items: Vec::new(),
        };
        let everywhere = || (0..buses).flat_map(|bus| (0..CHANNELS).map(move |at| (bus, at)));
        for (bus, channel) in everywhere() {
            let table = host.articulation_table(bus.into(), channel.into());
            if let Some(text) = table.as_ref().and_then(articulations) {
                let key = Key::Articulations(text.clone());
                lists.add(key, bus, channel, || (text, Some(orchestral::ID)));
            }
        }
        for (bus, channel) in everywhere() {
            for listed in host.listed_note_expressions(bus.into(), channel.into()) {
                let key = Key::NoteExpression(listed.kind);
                lists.add(key, bus, channel, || {
                    match (listed.registered, listed.articulation) {
                        (Some(number), _) => (
                            format!("{} (per-note controller {number})", listed.title),
                            of_note_controller(number),
                        ),
                        (None, Some(kind)) => (
                            format!(
                                "{} (note-on attribute type 0x{:02X})",
                                listed.title,
                                kind.attribute_type()
                            ),
                            Some(orchestral::ID),
                        ),
                        (None, None) => (listed.title, None),
                    }
                });
            }
        }
        let titles: Vec<(u32, String)> = (0..host.parameter_count())
            .filter_map(|index| host.parameter(index))
            .map(|parameter| (parameter.id, parameter.title))
            .collect();
        for mapped in host.midi2_controllers() {
            let Ok(bus) = u8::try_from(mapped.bus) else {
                continue;
            };
            let (bank, index) = (mapped.bank, mapped.index);
            let key = Key::Controller {
                registered: mapped.registered,
                bank,
                index,
                id: mapped.id,
            };
            lists.add(key, bus, mapped.channel, || {
                let kind = if mapped.registered {
                    "Registered"
                } else {
                    "Assignable"
                };
                let mut name = format!("{kind} controller 0x{bank:02X}/0x{index:02X}");
                if let Some((_, title)) = titles.iter().find(|(id, _)| *id == mapped.id) {
                    name.push_str(", to ");
                    name.push_str(title);
                }
                let profile = mapped
                    .registered
                    .then(|| of_registered(bank, index))
                    .flatten();
                (name, profile)
            });
        }
        lists
    }

    /// Adds the item of `key` on `channel` of `bus`, or the place to the item
    /// if the lists have it already. `describe` returns a new item's name and
    /// the profile that it is a sign of.
    fn add(
        &mut self,
        key: Key,
        bus: u8,
        channel: u8,
        describe: impl FnOnce() -> (String, Option<ProfileId>),
    ) {
        let known = self.items.iter().position(|item| item.key == key);
        let index = known.unwrap_or_else(|| {
            let (name, profile) = describe();
            self.items.push(Item {
                key,
                name,
                profile,
                places: [0; BUSES],
            });
            self.items.len() - 1
        });
        let item = self.items.get_mut(index);
        if let Some(channels) = item.and_then(|item| item.places.get_mut(usize::from(bus))) {
            *channels |= 1_u16.checked_shl(channel.into()).unwrap_or(0);
        }
    }

    /// Returns the lists as the page shows them.
    pub(super) fn json(&self) -> Json {
        let items = self.items.iter().map(|item| {
            json!({
                "name": item.name,
                "through": item.key.through().name(),
                "where": places(&item.places, self.buses),
                "profile": item.profile.and_then(|profile| {
                    let known = PROFILES.iter().find(|(id, _)| *id == profile);
                    known.map(|(_, name)| *name)
                }),
            })
        });
        Json::Array(items.collect())
    }
}

/// The DAW's profiles, each at a channel where the plugin lists an item of
/// it, and on.
impl Device for Lists {
    fn offers(&self, offers: &mut Vec<Offer>) {
        for (profile, _) in PROFILES {
            for bus in 0..self.buses {
                let channels = self
                    .items
                    .iter()
                    .filter(|item| item.profile == Some(profile))
                    .filter_map(|item| item.places.get(usize::from(bus)))
                    .fold(0, |all, channels| all | channels);
                for channel in (0..CHANNELS).filter(|channel| channels >> channel & 1 != 0) {
                    offers.push(Offer::channel(profile, bus, channel, true));
                }
            }
        }
    }

    /// Does nothing, because VST3 gives a host no call that turns a plugin's
    /// profile on or off. The responder then reports the profile as the
    /// plugin's lists show it.
    fn set_profile(&mut self, _: &ProfileChange) {}
}

/// The DAW that the dev host plays: a responder that replies from what the
/// plugin lists.
#[derive(Debug)]
pub(super) struct Daw {
    responder: Responder,
    lists: Lists,
}

impl Daw {
    /// Returns a DAW that has read `lists`.
    pub(super) fn new(lists: Lists) -> Daw {
        let mut config = Config::new(IDENTITY);
        config.max_sysex = MAX_SYSEX;
        config.function_block = Some(0);
        config.groups = lists.buses.clamp(1, 16);
        // The DAW's own configuration is one that MIDI-CI allows.
        let Ok(mut responder) = Responder::new(config, random()) else {
            unreachable!("a responder with 1 to 16 groups that takes 4,096 bytes");
        };
        // The first read keeps the offers and reports nothing.
        responder.tick(&lists, &mut |_, _| {});
        Daw { responder, lists }
    }

    /// Returns what the DAW read of the plugin last.
    pub(super) fn lists(&self) -> &Lists {
        &self.lists
    }

    /// Takes `lists`, which the plugin asked the DAW to read again, and
    /// passes `out` a report of each profile that they turn on or off.
    pub(super) fn read_again(&mut self, lists: Lists, out: &mut impl FnMut(u8, &[u8])) {
        self.lists = lists;
        self.responder.tick(&self.lists, out);
    }

    /// Takes a SysEx on `group`, without its `F0` and `F7`, and passes `out`
    /// each reply with its group.
    pub(super) fn receive(&mut self, group: u8, sysex: &[u8], out: &mut impl FnMut(u8, &[u8])) {
        self.responder.receive(group, sysex, &mut self.lists, out);
    }
}

/// Returns the articulations of `IInfo`'s `table` in words, or `None` for a
/// table that holds none.
fn articulations(table: &[[u8; 16]; 17]) -> Option<String> {
    let sounds: u32 = table.iter().flatten().map(|&count| u32::from(count)).sum();
    let kinds = table
        .iter()
        .filter(|row| row.iter().any(|&count| count > 0))
        .count();
    let count = |count: u32, noun: &str| match count {
        1 => format!("1 {noun}"),
        _ => format!("{count} {noun}s"),
    };
    let kinds = u32::try_from(kinds).unwrap_or(0);
    (sounds > 0).then(|| {
        format!(
            "{} in {}",
            count(sounds, "articulation"),
            count(kinds, "classification")
        )
    })
}

/// Returns `places` in words, for a plugin with `buses` event buses: "every
/// channel", or "channels 1 to 3 and 5 of group 1".
pub(super) fn places(places: &[u16; BUSES], buses: u8) -> String {
    let used = places.get(..usize::from(buses)).unwrap_or(places);
    if used.iter().all(|&channels| channels == u16::MAX) {
        return "every channel".to_owned();
    }
    let of_group = (1_u8..).zip(used).filter(|(_, channels)| **channels != 0);
    let texts: Vec<String> = of_group
        .map(|(group, &channels)| match channels {
            u16::MAX => format!("every channel of group {group}"),
            _ => format!("{} of group {group}", runs(channels)),
        })
        .collect();
    texts.join(", ")
}

/// Returns `channels`, a bit each with channel 1 the lowest, in words.
fn runs(channels: u16) -> String {
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for channel in (0..CHANNELS).filter(|channel| channels >> channel & 1 != 0) {
        match runs.last_mut() {
            Some((_, last)) if *last == channel => *last = channel + 1,
            _ => runs.push((channel + 1, channel + 1)),
        }
    }
    let words: Vec<String> = runs
        .iter()
        .flat_map(|&(first, last)| match last - first {
            0 => vec![first.to_string()],
            1 => vec![first.to_string(), last.to_string()],
            _ => vec![format!("{first} to {last}")],
        })
        .collect();
    let noun = if channels.count_ones() == 1 {
        "channel"
    } else {
        "channels"
    };
    match words.split_last() {
        Some((last, [])) => format!("{noun} {last}"),
        Some((last, rest)) => format!("{noun} {} and {last}", rest.join(", ")),
        None => "no channel".to_owned(),
    }
}
