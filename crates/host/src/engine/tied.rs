//! The registered controllers that a plugin ties to its parameters
//! ([`PluginInfo::registered_controllers`][tied]), which move their
//! parameters on the audio thread in every format.
//!
//! [tied]: crate::PluginInfo::registered_controllers
//!
//! Each such controller in a block's MIDI, as MIDI 2.0's registered
//! controller or as MIDI 1.0's RPN, which the block upgrades to 32 bits,
//! writes its parameter before learn and the processor read the block. It
//! writes as the plugin's own sync, so the host re-reads the value at the
//! next tick and records no automation, because the host recorded the
//! message. The message still reaches the processor.
//!
//! A parameter that the controller lists give steps ([`listed_steps`]) takes
//! the bins of MIDI 2.0's bit scaling: of `n` steps, step `k` is every value
//! from `k * 2^32 / n` up to the next. Any other parameter takes the 32 bits as
//! its 0 to 1. A controller that a profile claims moves its parameter only on
//! the channels where an offer of that profile is on, as the VST3 exporter
//! lists it, which the main thread keeps up to date ([`Tied::follow`]).

use std::sync::atomic::{AtomicU16, Ordering};

use hapto_ci::Offer;
use hapto_params::{AudioParams, Kind, ParamId, ParamSet};
use hapto_ump::{ChannelMessage, EventList};

use crate::Plugin;
use crate::controllers::{claims, listed_steps};

/// Every channel of a group.
const EVERY_CHANNEL: u16 = u16::MAX;

/// A registered controller that the plugin ties to a parameter.
#[derive(Debug)]
struct Route {
    bank: u8,
    index: u8,
    /// The parameter that it moves.
    id: ParamId,
    kind: Kind,
    /// The steps that its value selects by the bins of MIDI 2.0's bit scaling,
    /// or `None` for a value that the parameter takes as its 0 to 1.
    steps: Option<u32>,
    /// The channels where it moves the parameter, a bit each with channel 1
    /// the lowest, for each UMP group. The main thread writes them and the
    /// audio thread reads them, each on its own.
    channels: [AtomicU16; 16],
}

impl Route {
    /// Returns whether the controller moves the parameter on `channel` of
    /// `group`.
    fn applies_on(&self, group: u8, channel: u8) -> bool {
        self.channels
            .get(usize::from(group))
            .zip(1_u16.checked_shl(u32::from(channel)))
            .is_some_and(|(mask, bit)| mask.load(Ordering::Relaxed) & bit != 0)
    }

    /// Returns the parameter's value, in real units, for the controller's
    /// 32 bits.
    fn value(&self, bits: u32) -> f32 {
        let normalized = match self.steps {
            Some(steps) => {
                // As MIDI 2.0's bit scaling receives a stepped value:
                // TRUNC(value * steps / 2^32).
                let step = (u64::from(bits) * u64::from(steps)) >> 32;
                let last = steps.saturating_sub(1).max(1);
                step as f64 / f64::from(last)
            }
            // As the VST3 exporter's host sends it through `IMidiMapping2`.
            None => hapto_ump::scale::unit_of_32(bits),
        };
        self.kind.denormalize(normalized.clamp(0.0, 1.0))
    }
}

/// The registered controllers that plugin `P` ties to its parameters, as the
/// audio thread moves them.
#[derive(Debug, Default)]
pub(super) struct Tied {
    routes: Box<[Route]>,
}

impl Tied {
    /// Returns the routes of plugin `P`'s tied controllers, each to its
    /// parameter in `set`, on every channel until [`follow`](Self::follow)
    /// reads the plugin's profiles. A key that names no parameter, which the
    /// engine refuses before it gets here, has no route.
    pub(super) fn of<P: Plugin>(set: &ParamSet) -> Tied {
        let routes = P::INFO
            .registered_controllers
            .iter()
            .filter_map(|tied| {
                let id = set.id(tied.key())?;
                let kind = set.decl(id).kind;
                Some(Route {
                    bank: tied.bank(),
                    index: tied.index(),
                    id,
                    kind,
                    steps: listed_steps(&kind),
                    channels: std::array::from_fn(|_| AtomicU16::new(EVERY_CHANNEL)),
                })
            })
            .collect();
        Tied { routes }
    }

    /// Moves the parameter of each tied controller in `events` as the
    /// plugin's own sync through `params`, in order, so a parameter that
    /// several messages reach ends at the last. Thread: audio. It allocates
    /// nothing.
    pub(super) fn apply(&self, events: &EventList, params: &AudioParams) {
        if self.routes.is_empty() {
            return;
        }
        for event in events.as_slice() {
            let Some(voice) = event.channel_voice() else {
                continue;
            };
            let ChannelMessage::RegisteredController { bank, index, value } = voice.message else {
                continue;
            };
            for route in &*self.routes {
                if route.bank == bank
                    && route.index == index
                    && route.applies_on(voice.group, voice.channel)
                {
                    params.sync(route.id, route.value(value));
                }
            }
        }
    }

    /// Limits each controller that a profile claims to the channels where an
    /// offer of that profile in `offers`, the plugin's offers as it listed
    /// them, is on, while one of them is of that profile, and to none while
    /// that offer is off. Any other controller moves its parameter on every
    /// channel. Thread: main. It allocates nothing.
    pub(super) fn follow(&self, offers: &[Offer]) {
        for route in &*self.routes {
            let mut masks = [EVERY_CHANNEL; 16];
            if let Some(profile) = claims::registered(route.bank, route.index)
                && offers.iter().any(|offer| claims::is(offer, profile))
            {
                masks = [0; 16];
                claims::reached(offers, profile, |group, channels| {
                    if let Some(mask) = masks.get_mut(usize::from(group)) {
                        *mask |= channels;
                    }
                });
            }
            for (cell, mask) in route.channels.iter().zip(masks) {
                cell.store(mask, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests;
