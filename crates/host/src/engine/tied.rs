//! The registered controllers that a plugin ties to its parameters
//! ([`PluginInfo::registered_controllers`][tied]), which move their
//! parameters on the audio thread in every format.
//!
//! Each such controller in the host's MIDI of a block, as MIDI 2.0's
//! registered controller or as MIDI 1.0's RPN, which the block upgrades to
//! 32 bits, writes its parameter and leaves the block, as a VST3 host's
//! mapping takes it. The route runs after MIDI-CI's take and before learn
//! and the processor, which read the moved parameter in the same block. A
//! relative registered controller, and the MIDI that the plugin sends to
//! itself, stay in the block and move nothing.
//!
//! The parameter takes the controller's value as [`RegisteredController`]
//! says, stepped by [`listed_steps`]. The write is a sync
//! ([`AudioParams::sync`]), so the host shows the value and records no
//! automation of it, because it recorded the controller.
//!
//! A tied controller that follows a Program Change keeps its value when the
//! preset that the Program Change asks for loads at the next tick
//! ([`Tied::after_program`]), so the later message wins.
//!
//! A controller that a profile claims moves its parameter only on the
//! channels where an offer of that profile is on, which the main thread
//! keeps up to date ([`Tied::follow`]).
//!
//! A VST3 host that reads the plugin's list of controllers may send one to
//! its parameter itself, as Cubase does, among the block's parameter changes.
//! Such a host records the controller and may not display the value, so once
//! it has read the list ([`Tied::map`]), it's shown each value that it writes
//! to a tied parameter in a block.
//!
//! [tied]: crate::PluginInfo::registered_controllers
//! [`RegisteredController`]: crate::RegisteredController

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};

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
    /// The steps that its value selects by the bins of MIDI 2.0's bit
    /// scaling, or `None` for a value that the parameter takes as its 0 to
    /// 1.
    steps: Option<u32>,
    /// The channels where it moves the parameter, a bit each with channel 1
    /// the lowest, for each UMP group. The main thread writes them and the
    /// audio thread reads them, each on its own.
    channels: [AtomicU16; 16],
    /// The value of its last message, which the tick writes again after the
    /// preset that a Program Change asked for loads, while `pending` is set.
    /// A Program Change clears `pending`, so only a message after it
    /// counts.
    after_program: AtomicU32,
    pending: AtomicBool,
}

impl Route {
    /// Returns a route of `bank` and `index` to the parameter `id` of
    /// `kind`, on every channel.
    fn new(bank: u8, index: u8, id: ParamId, kind: Kind) -> Route {
        Route {
            bank,
            index,
            id,
            kind,
            steps: listed_steps(&kind),
            channels: std::array::from_fn(|_| AtomicU16::new(EVERY_CHANNEL)),
            after_program: AtomicU32::new(0),
            pending: AtomicBool::new(false),
        }
    }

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
                step as f64 / f64::from(steps.saturating_sub(1).max(1))
            }
            // As the VST3 exporter's host sends it through `IMidiMapping2`.
            None => hapto_ump::scale::unit_of_32(bits),
        };
        self.kind.denormalize(normalized)
    }
}

/// The registered controllers that a plugin ties to its parameters, as the
/// audio thread moves them.
#[derive(Debug, Default)]
pub(super) struct Tied {
    routes: Box<[Route]>,
    /// Set from a block that holds a Program Change until the tick that
    /// loads its preset.
    program: AtomicBool,
    /// Whether the host has read the list of these controllers, so it may
    /// write their parameters from its MIDI itself.
    mapped: AtomicBool,
}

impl Tied {
    /// Returns a list of `routes` with nothing moved yet.
    fn with(routes: Box<[Route]>) -> Tied {
        Tied {
            routes,
            program: AtomicBool::new(false),
            mapped: AtomicBool::new(false),
        }
    }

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
                Some(Route::new(tied.bank(), tied.index(), id, set.decl(id).kind))
            })
            .collect();
        Tied::with(routes)
    }

    /// Returns a list of one controller, which moves the parameter `id` of
    /// `kind`.
    #[cfg(test)]
    pub(super) fn to(id: ParamId, kind: Kind) -> Tied {
        Tied::with(Box::new([Route::new(0x3D, 0, id, kind)]))
    }

    /// Notes that the host has read the list of these controllers, for as
    /// long as the instance lives. Thread: any.
    #[cfg(feature = "vst3")]
    pub(super) fn map(&self) {
        self.mapped.store(true, Ordering::Relaxed);
    }

    /// Returns the list if the host has read it. Thread: any.
    pub(super) fn mapped(&self) -> Option<&Tied> {
        let mapped = !self.routes.is_empty() && self.mapped.load(Ordering::Relaxed);
        mapped.then_some(self)
    }

    /// Returns whether one of the controllers moves the parameter `id`.
    pub(super) fn moves(&self, id: ParamId) -> bool {
        self.routes.iter().any(|route| route.id == id)
    }

    /// Moves the parameter of each tied controller in `events`, in order, so
    /// a parameter that several messages reach ends at the last, and takes
    /// each such message out of `events`.
    ///
    /// Each message is kept for [`after_program`](Self::after_program), and
    /// a Program Change forgets those before it. Thread: audio. It allocates
    /// nothing.
    pub(super) fn apply(&self, events: &mut EventList, params: &AudioParams) {
        if self.routes.is_empty() {
            return;
        }
        let mut program = false;
        events.retain(|event| {
            let Some(voice) = event.channel_voice() else {
                return true;
            };
            match voice.message {
                ChannelMessage::ProgramChange { .. } => {
                    // Only what follows it counts.
                    for route in &*self.routes {
                        route.pending.store(false, Ordering::Relaxed);
                    }
                    program = true;
                    true
                }
                ChannelMessage::RegisteredController { bank, index, value } => {
                    let mut taken = false;
                    for route in &*self.routes {
                        if route.bank == bank
                            && route.index == index
                            && route.applies_on(voice.group, voice.channel)
                        {
                            params.sync(route.id, route.value(value));
                            route.after_program.store(value, Ordering::Relaxed);
                            route.pending.store(true, Ordering::Release);
                            taken = true;
                        }
                    }
                    !taken
                }
                _ => true,
            }
        });
        if program {
            self.program.store(true, Ordering::Release);
        }
    }

    /// Writes again each tied parameter that a controller moved after a
    /// Program Change, once the preset that the Program Change asked for has
    /// `loaded`, so the later message wins, and forgets them either way.
    ///
    /// Thread: main, at the tick that takes the Program Change's request,
    /// after the preset loads. The block sets what this reads before it
    /// asks for the program, so the tick that reads the request reads them
    /// too.
    pub(super) fn after_program(&self, params: &AudioParams, loaded: bool) {
        if !self.program.swap(false, Ordering::AcqRel) {
            return;
        }
        for route in &*self.routes {
            let bits = route.after_program.load(Ordering::Relaxed);
            if route.pending.swap(false, Ordering::Acquire) && loaded {
                params.sync(route.id, route.value(bits));
            }
        }
    }

    /// Sets the channels on which each controller moves its parameter.
    ///
    /// A controller that a profile claims moves it on the channels that the
    /// profile's offers in `offers` that are on reach, and on none while
    /// every such offer is off. Any other controller, and a claimed one
    /// whose profile isn't offered, moves it on every channel. Thread: main.
    /// It allocates nothing.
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
