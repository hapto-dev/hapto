//! The pool: hidden proxies for the host's MIDI 2.0 assignable controllers,
//! each carrying one controller on one channel, which `IMidiMapping2` lists.
//!
//! The grid carries every MIDI 1.0 controller, but MIDI 2.0 has 16,384
//! assignable controllers on each channel, so the pool carries only the ones
//! that learn listens to. A slot carries a controller in three cases:
//!
//! - A mapping listens to the controller on one channel, so a load binds what
//!   it restored.
//! - The host reported the controller through `IMidiLearn2` while a target
//!   that takes controllers was armed. The slot keeps it until learn captures
//!   it or is disarmed.
//! - A mapping listens to the controller on any channel, and the host reported
//!   it on this channel.
//!
//! Each tick brings the pool in line with learn, so a slot that none of these
//! keeps is let go, and the host reads the list again whenever a slot
//! changed. A slot let go isn't bound again until the host has read the list,
//! because until then the host may still send its old controller there. When
//! no slot is free, a reported controller takes one that no mapping keeps,
//! and with none it isn't bound, which counts as one fault until the pool has
//! room again.
//!
//! Learn binds no registered controller, so the pool takes none. Learn binds
//! MIDI 1.0's NRPNs as assignable controllers, so a mapping of one takes a
//! slot too.
//!
//! Only the main thread changes the slots. The audio thread reads a slot's
//! controller when its proxy's change arrives, so each slot is one atomic
//! word.
//!
//! Open: a plugin that reads assignable controllers itself, rather than
//! through learn, receives only the ones in the pool.

// The audio thread reads the pool, so these lints reject indexing, unwrap,
// expect, panic and unchecked arithmetic. A provably safe site gives its
// reason in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use ::vst3::Steinberg::Vst::{Midi2Controller, ParamID};
use hapto_learn::{Control, Learn, Source};
use hapto_params::RESERVED_HOST_IDS;
use hapto_ump::ChannelMessage;

use super::midi::{CHANNELS, FIRST_PROXY, GRID};

#[cfg(test)]
mod tests;

/// How many proxies the pool has.
pub(super) const POOL: u32 = 128;
/// How many proxies the component lists after the plugin's own parameters:
/// the grid's, then the pool's.
pub(super) const PROXIES: u32 = GRID + POOL;
/// The first pool proxy's id, right after the grid's.
const FIRST: u32 = FIRST_PROXY + GRID;
const _: () = assert!(FIRST + (POOL - 1) <= *RESERVED_HOST_IDS.end());

/// The largest assignable controller, bank 127 and index 127.
const MOST_NUMBER: u16 = 0x3FFF;

/// A MIDI 2.0 assignable controller on one channel of the event bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Assignable {
    /// The channel, 0 to 15.
    pub(super) channel: u8,
    /// The controller, numbered bank × 128 + index, 0 to 16383, as learn
    /// numbers it.
    pub(super) number: u16,
}

impl Assignable {
    /// Returns the assignable controller that the host names with
    /// `controller` on `channel`, or `None` for a registered one or a
    /// channel past the event bus's 16.
    pub(super) fn of(channel: u8, controller: Midi2Controller) -> Option<Assignable> {
        let registered = controller.byte1 & 0x80 != 0;
        (!registered && u32::from(channel) < CHANNELS).then(|| Assignable {
            channel,
            number: (u16::from(controller.byte1 & 0x7F) << 7) | u16::from(controller.byte2 & 0x7F),
        })
    }

    /// Returns its message at `value`.
    pub(super) fn message(self, value: u32) -> ChannelMessage {
        let [bank, index] = self.bank_and_index();
        ChannelMessage::AssignableController { bank, index, value }
    }

    fn bank_and_index(self) -> [u8; 2] {
        // Each is masked to 7 bits.
        [
            ((self.number >> 7) & 0x7F) as u8,
            (self.number & 0x7F) as u8,
        ]
    }
}

/// VST3's name for an assignable controller, with bit 7 of the first byte
/// clear.
impl From<Assignable> for Midi2Controller {
    fn from(controller: Assignable) -> Self {
        let [bank, index] = controller.bank_and_index();
        Midi2Controller {
            byte1: bank,
            byte2: index,
        }
    }
}

/// What a slot holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// Nothing, and the host has read the list since the slot last held a
    /// controller.
    Free,
    /// Nothing, but the host may send the controller that the slot held
    /// until it reads the list again.
    Released,
    /// A controller that a mapping listens to.
    Mapped(Assignable),
    /// A controller that the host reported while learn was armed, kept until
    /// learn captures it or is disarmed.
    Pending(Assignable),
}

impl Slot {
    /// A word's bit for a slot that a mapping keeps.
    const MAPPED: u32 = 1 << 31;
    /// A word's bit for a slot kept for armed learn.
    const PENDING: u32 = 1 << 30;
    /// A word's bit for a slot let go that the host may still send to.
    const RELEASED: u32 = 1 << 29;
    /// Where a word's channel starts. The controller's number takes the 14
    /// bits below.
    const CHANNEL_SHIFT: u32 = 14;

    fn word(self) -> u32 {
        let carried = |controller: Assignable| {
            (u32::from(controller.channel & 0x0F) << Slot::CHANNEL_SHIFT)
                | u32::from(controller.number & MOST_NUMBER)
        };
        match self {
            Slot::Free => 0,
            Slot::Released => Slot::RELEASED,
            Slot::Mapped(controller) => Slot::MAPPED | carried(controller),
            Slot::Pending(controller) => Slot::PENDING | carried(controller),
        }
    }

    fn from_word(word: u32) -> Slot {
        let controller = Assignable {
            // Each is masked to its width.
            channel: ((word >> Slot::CHANNEL_SHIFT) & 0x0F) as u8,
            number: (word & u32::from(MOST_NUMBER)) as u16,
        };
        if word & Slot::MAPPED != 0 {
            Slot::Mapped(controller)
        } else if word & Slot::PENDING != 0 {
            Slot::Pending(controller)
        } else if word & Slot::RELEASED != 0 {
            Slot::Released
        } else {
            Slot::Free
        }
    }

    /// Returns the controller it carries, if it carries one.
    fn controller(self) -> Option<Assignable> {
        match self {
            Slot::Mapped(controller) | Slot::Pending(controller) => Some(controller),
            Slot::Free | Slot::Released => None,
        }
    }
}

/// A proxy of the pool, by its slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PoolProxy(u8);

impl PoolProxy {
    /// Returns the pool proxy `id`, if it is one.
    pub(super) fn named(id: ParamID) -> Option<PoolProxy> {
        PoolProxy::at(id.checked_sub(FIRST)?)
    }

    /// Returns the proxy of the `index`th slot.
    pub(super) fn at(index: u32) -> Option<PoolProxy> {
        u8::try_from(index)
            .ok()
            .filter(|index| u32::from(*index) < POOL)
            .map(PoolProxy)
    }

    /// Returns its parameter id.
    pub(super) fn id(self) -> ParamID {
        FIRST.saturating_add(u32::from(self.0))
    }

    /// Returns its title, which names its slot, because the controller it
    /// carries changes.
    pub(super) fn title(self) -> String {
        format!(
            "MIDI 2.0 controller slot {}",
            u32::from(self.0).saturating_add(1)
        )
    }
}

/// The controllers that learn's mappings listen to, and whether a target
/// that takes controllers is armed, read on the main thread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Sources {
    /// The controllers of the mappings on one channel, sorted, each once.
    exact: Vec<Assignable>,
    /// The numbers of the controllers of the mappings on any channel,
    /// sorted, each once.
    any: Vec<u16>,
    /// Whether a target that takes controllers is armed.
    armed: bool,
}

impl Sources {
    /// Returns the sources of `learn`'s mappings of assignable controllers on
    /// the event bus's group, which is the first or any, and whether its
    /// armed target takes controllers.
    pub(super) fn of(learn: &Learn) -> Sources {
        let mut sources = Sources {
            armed: armed_for_controllers(learn),
            ..Sources::default()
        };
        for (_, mapping) in learn.mappings() {
            let Source {
                control: Control::Nrpn(number),
                group,
                channel,
            } = mapping.source
            else {
                continue;
            };
            if group.is_some_and(|group| group != 0) {
                continue;
            }
            match channel {
                Some(channel) => sources.exact.push(Assignable { channel, number }),
                None => sources.any.push(number),
            }
        }
        sources.exact.sort_unstable();
        sources.exact.dedup();
        sources.any.sort_unstable();
        sources.any.dedup();
        sources
    }

    /// Returns whether a mapping listens to `controller`.
    fn maps(&self, controller: Assignable) -> bool {
        self.exact.binary_search(&controller).is_ok()
            || self.any.binary_search(&controller.number).is_ok()
    }

    /// Returns whether a slot that holds `slot` stays as it is.
    fn keeps(&self, slot: Slot) -> bool {
        match slot {
            Slot::Mapped(controller) => self.maps(controller),
            Slot::Pending(controller) => self.maps(controller) || self.armed,
            Slot::Free | Slot::Released => true,
        }
    }
}

#[cfg(test)]
impl Sources {
    /// Returns sources with these mappings, for a test.
    pub(super) fn with(exact: &[Assignable], any: &[u16], armed: bool) -> Sources {
        let mut sources = Sources {
            exact: exact.to_vec(),
            any: any.to_vec(),
            armed,
        };
        sources.exact.sort_unstable();
        sources.exact.dedup();
        sources.any.sort_unstable();
        sources.any.dedup();
        sources
    }
}

/// Returns whether `learn`'s armed target takes controllers. `Takes` accepts
/// by kind, so one assignable controller stands for every one.
fn armed_for_controllers(learn: &Learn) -> bool {
    learn
        .armed()
        .is_some_and(|(_, takes)| takes.accepts(Control::Nrpn(0)))
}

/// What a pass over the pool changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Changed {
    /// A slot was bound or let go, so the host must read the list again.
    pub(super) slots: bool,
    /// A controller found no slot for the first time since the pool last
    /// had room, which counts as a fault.
    pub(super) newly_full: bool,
}

/// What the pool did with a controller that the host reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reported {
    /// A slot was bound to it, so the next tick tells the host.
    Bound,
    /// A slot already carries it.
    Carried,
    /// No mapping listens to it and no target that takes controllers is
    /// armed.
    Ignored,
    /// Every slot carries a controller that a mapping listens to.
    Full {
        /// Whether this is the first time since the pool last had room,
        /// which counts as a fault.
        newly: bool,
    },
}

/// The pool's slots.
pub(super) struct Pool {
    /// Each slot's word, as [`Slot::word`] packs it.
    slots: [AtomicU32; POOL as usize],
    /// Learn's revision at the last sync, `u64::MAX` before the first.
    synced: AtomicU64,
    /// Whether a target that takes controllers was armed at the last sync.
    synced_armed: AtomicBool,
    /// Whether a report bound a slot since the last sync.
    reported: AtomicBool,
    /// Whether the last pass left a controller without a slot.
    full: AtomicBool,
}

impl Pool {
    /// Returns a pool with every slot free.
    pub(super) fn new() -> Pool {
        Pool {
            slots: [const { AtomicU32::new(0) }; POOL as usize],
            synced: AtomicU64::new(u64::MAX),
            synced_armed: AtomicBool::new(false),
            reported: AtomicBool::new(false),
            full: AtomicBool::new(false),
        }
    }

    /// Returns the controller that `proxy` carries, or `None` while its slot
    /// carries none.
    ///
    /// Thread: any. The audio thread reads it as the proxy's change arrives.
    pub(super) fn controller(&self, proxy: PoolProxy) -> Option<Assignable> {
        self.slots
            .get(usize::from(proxy.0))
            .and_then(|slot| self.slot(slot).controller())
    }

    /// Returns each proxy that carries a controller, and its controller, in
    /// slot order.
    ///
    /// Thread: main.
    pub(super) fn bound(&self) -> impl Iterator<Item = (PoolProxy, Assignable)> + '_ {
        (0..POOL).filter_map(|index| {
            let proxy = PoolProxy::at(index)?;
            Some((proxy, self.controller(proxy)?))
        })
    }

    /// Brings the pool in line with `learn` at a tick, and returns what
    /// changed since the last sync, a report's binding included. A tick that
    /// finds learn's mappings and its arm as they were, and no report since,
    /// does nothing.
    ///
    /// Thread: main.
    pub(super) fn sync(&self, learn: &Learn) -> Changed {
        let reported = self.reported.swap(false, Ordering::Relaxed);
        let revision = learn.revision();
        let armed = armed_for_controllers(learn);
        let same_revision = self.synced.swap(revision, Ordering::Relaxed) == revision;
        let same_arm = self.synced_armed.swap(armed, Ordering::Relaxed) == armed;
        if same_revision && same_arm && !reported {
            return Changed::default();
        }
        let mut changed = self.reconcile(&Sources::of(learn));
        changed.slots |= reported;
        changed
    }

    /// Lets go of each slot that `sources` no longer keeps, makes a pending
    /// slot that a mapping listens to a mapped one, and then binds each
    /// mapping's controller that no slot carries.
    ///
    /// Thread: main.
    pub(super) fn reconcile(&self, sources: &Sources) -> Changed {
        let mut slots = false;
        for slot in &self.slots {
            let next = match self.slot(slot) {
                held if !sources.keeps(held) => {
                    slots = true;
                    Slot::Released
                }
                Slot::Pending(controller) if sources.maps(controller) => Slot::Mapped(controller),
                held => held,
            };
            self.set(slot, next);
        }
        let mut unbound = false;
        for &controller in &sources.exact {
            if self.carries(controller) {
                continue;
            }
            match self.free() {
                Some(slot) => {
                    self.set(slot, Slot::Mapped(controller));
                    slots = true;
                }
                None => unbound = true,
            }
        }
        Changed {
            slots,
            newly_full: self.note_full(unbound),
        }
    }

    /// Binds `controller`, which the host reported, when a mapping listens
    /// to it or a target that takes controllers is armed. With no slot free,
    /// it takes one that `sources` no longer keeps, and then one held for
    /// armed learn.
    ///
    /// Thread: main.
    pub(super) fn report(&self, controller: Assignable, sources: &Sources) -> Reported {
        if self.carries(controller) {
            return Reported::Carried;
        }
        let next = if sources.maps(controller) {
            Slot::Mapped(controller)
        } else if sources.armed {
            Slot::Pending(controller)
        } else {
            return Reported::Ignored;
        };
        let taken = self
            .free()
            .or_else(|| self.find(|held| !sources.keeps(held)))
            .or_else(|| self.find(|held| matches!(held, Slot::Pending(_))));
        match taken {
            Some(slot) => {
                self.set(slot, next);
                self.reported.store(true, Ordering::Relaxed);
                Reported::Bound
            }
            None => Reported::Full {
                newly: self.note_full(true),
            },
        }
    }

    /// Frees each slot let go, once the host has read the list.
    ///
    /// Thread: main.
    pub(super) fn read(&self) {
        for slot in &self.slots {
            if self.slot(slot) == Slot::Released {
                self.set(slot, Slot::Free);
            }
        }
    }

    fn slot(&self, slot: &AtomicU32) -> Slot {
        // Relaxed is enough, because each slot is one word and nothing else
        // is published with it.
        Slot::from_word(slot.load(Ordering::Relaxed))
    }

    fn set(&self, slot: &AtomicU32, value: Slot) {
        slot.store(value.word(), Ordering::Relaxed);
    }

    fn carries(&self, controller: Assignable) -> bool {
        self.slots
            .iter()
            .any(|slot| self.slot(slot).controller() == Some(controller))
    }

    /// Returns a free slot, or one let go when none is free.
    fn free(&self) -> Option<&AtomicU32> {
        self.find(|held| held == Slot::Free)
            .or_else(|| self.find(|held| held == Slot::Released))
    }

    fn find(&self, matches: impl Fn(Slot) -> bool) -> Option<&AtomicU32> {
        self.slots.iter().find(|slot| matches(self.slot(slot)))
    }

    /// Records whether a pass left a controller without a slot, and returns
    /// whether that is new since the pool last had room.
    fn note_full(&self, full: bool) -> bool {
        let was = self.full.swap(full, Ordering::Relaxed);
        full && !was
    }
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("bound", &self.bound().count())
            .finish_non_exhaustive()
    }
}
