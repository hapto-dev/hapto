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
//! says, stepped by [`listed_steps`]. The write tells the host nothing at
//! once. The tick asks the host to re-read every value at most every
//! [`RESCAN_TICKS`] ticks while tied controllers move, and once more at the
//! first tick after they stop ([`Tied::rescan_due`]), so a sweep costs the
//! host a few re-reads a second, and the host records no automation.
//!
//! A tied controller that follows a Program Change keeps its value when the
//! preset that the Program Change asks for loads at the next tick
//! ([`Tied::after_program`]), so the later message wins. A write that is newer
//! than the controller stands ([`Tied::forget_replaced`]).
//!
//! A controller that a profile claims moves its parameter only on the
//! channels where an offer of that profile is on, which the main thread
//! keeps up to date ([`Tied::follow`]).
//!
//! [tied]: crate::PluginInfo::registered_controllers
//! [`RegisteredController`]: crate::RegisteredController

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};

use hapto_ci::Offer;
use hapto_learn::LastWrite;
use hapto_params::{AudioParams, Kind, Origin, ParamId, ParamSet};
use hapto_ump::{ChannelMessage, EventList};

use crate::Plugin;
use crate::controllers::{claims, listed_steps};

/// Every channel of a group.
const EVERY_CHANNEL: u16 = u16::MAX;

/// The ticks between two re-reads that moving tied controllers ask the host
/// for, so about six a second at the engine's 60 ticks a second.
pub(super) const RESCAN_TICKS: u64 = 10;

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
    /// The 32 bits of its last message, which the tick writes again after
    /// the preset that a Program Change before it asked for loads.
    last: LastWrite,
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
            last: LastWrite::default(),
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
/// audio thread moves them, and what the tick owes the host for them.
#[derive(Debug)]
pub(super) struct Tied {
    routes: Box<[Route]>,
    /// How many Program Changes the route has read. Only the audio thread
    /// reads and writes it.
    program_changes: AtomicU64,
    /// Set when a block moved a parameter, until the tick reads it.
    moved: AtomicBool,
    /// The main thread's count of ticks, from [`RESCAN_TICKS`] so that a
    /// first move is told at once, and the tick of the last re-read asked
    /// for.
    ticks: AtomicU64,
    told_at: AtomicU64,
    /// Whether a moved value waits for a re-read.
    owed: AtomicBool,
}

impl Default for Tied {
    fn default() -> Tied {
        Tied::with(Box::new([]))
    }
}

impl Tied {
    /// Returns a list of `routes` with nothing moved yet.
    fn with(routes: Box<[Route]>) -> Tied {
        Tied {
            routes,
            program_changes: AtomicU64::new(0),
            moved: AtomicBool::new(false),
            ticks: AtomicU64::new(RESCAN_TICKS),
            told_at: AtomicU64::new(0),
            owed: AtomicBool::new(false),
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

    /// Moves the parameter of each tied controller in `events`, in order, so
    /// a parameter that several messages reach ends at the last, and takes
    /// each such message out of `events`.
    ///
    /// Each message is kept for [`after_program`](Self::after_program), with
    /// how many Program Changes came before it. Thread: audio. It allocates
    /// nothing.
    pub(super) fn apply(&self, events: &mut EventList, params: &AudioParams) {
        if self.routes.is_empty() {
            return;
        }
        let mut program_changes = self.program_changes.load(Ordering::Relaxed);
        let mut moved = false;
        events.retain(|event| {
            let Some(voice) = event.channel_voice() else {
                return true;
            };
            match voice.message {
                ChannelMessage::ProgramChange { .. } => {
                    program_changes = program_changes.wrapping_add(1);
                    true
                }
                ChannelMessage::RegisteredController { bank, index, value } => {
                    let mut taken = false;
                    for route in &*self.routes {
                        if route.bank == bank
                            && route.index == index
                            && route.applies_on(voice.group, voice.channel)
                        {
                            route.last.keep(f64::from(value), program_changes, || {
                                moved |= params.sync_untold(route.id, route.value(value));
                            });
                            taken = true;
                        }
                    }
                    !taken
                }
                _ => true,
            }
        });
        self.program_changes
            .store(program_changes, Ordering::Relaxed);
        if moved {
            self.moved.store(true, Ordering::Release);
        }
    }

    /// Returns how many Program Changes the route has read, which is 0 for a
    /// plugin that ties no controller. Thread: audio.
    pub(super) fn program_changes(&self) -> u64 {
        self.program_changes.load(Ordering::Relaxed)
    }

    /// Forgets the last message of each controller whose parameter in `set`
    /// something else has written since, such as the user or the host's
    /// automation, so [`after_program`](Self::after_program) doesn't bring an
    /// older value back. Thread: main, just before the preset loads, because
    /// the load hides who wrote last.
    pub(super) fn forget_replaced(&self, set: &ParamSet) {
        for route in &*self.routes {
            let decl = set.decl(route.id);
            route.last.forget_if(|bits| {
                decl.edit_value(route.value(bits as u32)) != Some(set.value(route.id))
            });
        }
    }

    /// Writes again each tied parameter that a controller moved after the
    /// `program_change`th Program Change that the route read, once its preset
    /// has loaded, so the later message wins. With 0, for a Program Change
    /// that the route didn't read, it does nothing. A parameter that the
    /// host's automation has written since the load is left alone.
    ///
    /// Thread: main, at the tick that takes the Program Change's request,
    /// after the preset's sections have applied.
    pub(super) fn after_program(&self, params: &AudioParams, program_change: u64) {
        if program_change == 0 {
            return;
        }
        for route in &*self.routes {
            route.last.write_again(program_change, |bits| {
                if params.read(route.id).origin != Origin::Host
                    && params.sync_untold(route.id, route.value(bits as u32))
                {
                    self.moved.store(true, Ordering::Release);
                }
            });
        }
    }

    /// Returns whether the host should re-read every value at this tick for
    /// the parameters that tied controllers moved.
    ///
    /// It does at once for a first move, then at most every
    /// [`RESCAN_TICKS`] ticks while they move, and at the first tick after
    /// they stop. Thread: main, once a tick.
    pub(super) fn rescan_due(&self) -> bool {
        let tick = self.ticks.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        let moving = self.moved.swap(false, Ordering::AcqRel);
        if moving {
            self.owed.store(true, Ordering::Relaxed);
        }
        if !self.owed.load(Ordering::Relaxed) {
            return false;
        }
        let waited = tick.saturating_sub(self.told_at.load(Ordering::Relaxed));
        if moving && waited < RESCAN_TICKS {
            return false;
        }
        self.owed.store(false, Ordering::Relaxed);
        self.told_at.store(tick, Ordering::Relaxed);
        true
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
