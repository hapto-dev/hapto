//! The engine's part of the plugin's presets and programs: a factory preset
//! that a host's program list loads, and a program that MIDI Program Change
//! asks for on the audio thread, which the next tick selects.

#[cfg(feature = "vst3")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};

use hapto_ci::BankPc;
use hapto_learn::LearnAudio;
use hapto_midi::{Message, Midi};
use hapto_ump::{ChannelMessage, Origin};

use super::{Engine, HostLink, Main};
use crate::Plugin;
use crate::presets::{PresetError, PresetRef, load_factory};

/// No program asked for.
const NONE: u64 = u64::MAX;

/// The bits of a request that hold its bank and its program.
const PROGRAM_BITS: u32 = 21;

/// The engine's state of the plugin's programs.
#[derive(Debug)]
pub(super) struct Programs {
    /// The bank and the program that MIDI Program Change asked for last, as
    /// `bank << 7 | program` in the low [`PROGRAM_BITS`], until the next tick
    /// selects it. Above them is [`Selected::learned_after`]. The audio
    /// thread writes it, and nothing waits.
    requested: AtomicU64,
    /// [`Selected::tied_after`] of that request. A block writes it before the
    /// request.
    tied_after: AtomicU64,
    /// The bank that each group's channel selected last, at `group * 16 +
    /// channel`, which a Program Change that names no bank stays in. Only
    /// the audio thread reads and writes it.
    banks: [AtomicU16; 256],
    /// Set when a VST3 host loads the state, until it next sets the
    /// program: that program is taken as the host's own stored value sent
    /// back, and loads nothing.
    #[cfg(feature = "vst3")]
    adopt: AtomicBool,
    /// How many presets loaded as the host chose them, through its program
    /// list, Audio Units' present preset or MIDI Program Change.
    host_loads: AtomicU64,
}

impl Default for Programs {
    fn default() -> Self {
        Programs {
            requested: AtomicU64::new(NONE),
            tied_after: AtomicU64::new(0),
            banks: std::array::from_fn(|_| AtomicU16::new(0)),
            #[cfg(feature = "vst3")]
            adopt: AtomicBool::new(false),
            host_loads: AtomicU64::new(0),
        }
    }
}

/// What the program that MIDI Program Change asked for did at a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Selected {
    /// Whether a factory preset loaded.
    pub(super) loaded: bool,
    /// Which of the Program Changes that the route of tied controllers read
    /// asked for it, counted from 1
    /// ([`Tied::program_changes`](super::tied::Tied::program_changes)). It's
    /// 0 when the plugin ties none or sent the Program Change to itself,
    /// which the route doesn't read.
    pub(super) tied_after: u64,
    /// The same for the Program Changes that learn read
    /// ([`LearnAudio::program_changes`]), and 0 when learn is off.
    pub(super) learned_after: u64,
}

/// What a host's choice of a program did.
#[cfg(feature = "vst3")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// The preset loaded.
    Loaded,
    /// Nothing loaded: the choice was the host's stored value sent back
    /// after a load of the state, or the factory preset in effect.
    Kept,
    /// No factory preset is at that place, or the one there doesn't load.
    Refused,
}

impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Returns the place of the factory preset in effect: the current
    /// preset, modified or not, when it is a factory preset, found by its
    /// name. `None` while none is. Any thread but audio.
    #[cfg(feature = "vst3")]
    fn program_in_effect(&self) -> Option<u32> {
        let place = self.saved.marks().current_factory(&P::PRESETS)?;
        u32::try_from(place).ok()
    }

    /// Returns the place that the host's program list shows: that of the
    /// factory preset in effect, or while none is, of the factory preset
    /// loaded last, as the saved block recorded it. Any thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn program(&self) -> u32 {
        self.program_in_effect()
            .unwrap_or_else(|| self.saved.marks().get().program)
    }

    /// Takes the next program that the host sets as its stored value sent
    /// back, which loads nothing, as a host's load of the state asks. Any
    /// thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn adopt_program(&self) {
        self.programs.adopt.store(true, Ordering::Release);
    }

    /// Loads the factory preset at `index`, as a host's choice in its
    /// program list, unless the choice is the first since the host loaded
    /// the state, or the factory preset in effect. While none is in effect,
    /// any choice loads. A preset that doesn't load writes its reason once,
    /// as a refused load of the host's does. Any thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn select_program(&self, index: u32) -> Chosen {
        let Some(place) = usize::try_from(index)
            .ok()
            .filter(|&place| place < P::PRESETS.factory().len())
        else {
            return Chosen::Refused;
        };
        if self.programs.adopt.swap(false, Ordering::AcqRel)
            || self.program_in_effect() == Some(index)
        {
            return Chosen::Kept;
        }
        if self.load_factory(place) {
            Chosen::Loaded
        } else {
            Chosen::Refused
        }
    }

    /// Returns the instance's current preset, modified or not. Any thread
    /// but audio.
    #[cfg(hapto_au)]
    pub(crate) fn current_preset(&self) -> Option<PresetRef> {
        self.saved.marks().get().current
    }

    /// Returns how many times the instance has named a preset: at a load
    /// from any source, a save of the user's preset, and a rename of the
    /// current one. Any thread but audio.
    #[cfg(hapto_au)]
    pub(crate) fn preset_names(&self) -> u64 {
        self.saved.marks().named()
    }

    /// Loads the factory preset at `index` that the host chose, and writes
    /// the reason once when it doesn't load. Returns whether it loaded. On
    /// the main thread, the plugin's library loads it, which first captures
    /// what changed since the last tick. Any thread but audio.
    pub(crate) fn load_factory(&self, index: usize) -> bool {
        let loaded = match self.main.lend() {
            Ok(main) => match &main.on_thread {
                Some(on_thread) => on_thread.driver.presets().load_at(index),
                None => load_factory(&self.saved, P::PRESETS, index),
            },
            Err(_) => load_factory(&self.saved, P::PRESETS, index),
        };
        match loaded {
            Some(Ok(())) => {
                self.programs.host_loads.fetch_add(1, Ordering::AcqRel);
                true
            }
            Some(Err(error)) => {
                let name = P::PRESETS.factory()[index].name();
                let error = PresetError::Load {
                    preset: PresetRef::Factory(name.to_owned()),
                    error,
                };
                self.faults.report_refused_preset(
                    || format!("{} (instance {})", P::INFO.name, self.number),
                    &error,
                );
                false
            }
            None => false,
        }
    }

    /// Asks the next tick to select the program of each Program Change in
    /// `midi`, the last one winning. A message that names a bank selects it
    /// for its group and channel, and one that names none stays in the bank
    /// selected there last, or bank 0. `learn` is learn's audio side, which
    /// has read the block. Thread: audio. It allocates nothing.
    pub(super) fn request_programs(&self, midi: Midi<'_>, learn: Option<&LearnAudio>) {
        let mut last = None;
        for message in midi.messages() {
            let Message::Program {
                group,
                channel,
                program,
                bank,
            } = message
            else {
                continue;
            };
            let Some(selected) = self
                .programs
                .banks
                .get(group.index() * 16 + channel.index())
            else {
                continue;
            };
            let bank = match bank {
                Some(bank) => {
                    selected.store(bank, Ordering::Relaxed);
                    bank
                }
                None => selected.load(Ordering::Relaxed),
            };
            last = Some(u64::from(bank & 0x3FFF) << 7 | u64::from(program.wire() & 0x7F));
        }
        let Some(requested) = last else {
            return;
        };
        let changes = midi.packets().filter(|packet| {
            let message = packet.channel_voice().map(|voice| voice.message);
            matches!(message, Some(ChannelMessage::ProgramChange { .. }))
        });
        let from_plugin = changes
            .last()
            .is_none_or(|packet| packet.origin == Origin::Plugin);
        let (tied_after, learned_after) = if from_plugin {
            (0, 0)
        } else {
            let learned_after = learn.map_or(0, LearnAudio::program_changes);
            (self.tied.program_changes(), learned_after)
        };
        self.programs
            .tied_after
            .store(tied_after, Ordering::Relaxed);
        self.programs
            .requested
            .store(learned_after << PROGRAM_BITS | requested, Ordering::Release);
    }

    /// Selects the program that MIDI Program Change asked for, if any: it
    /// reads the plugin's programs, calls its `select_program` with the
    /// place of the first one of that bank and program, and loads the
    /// factory preset that it returns, if any. A panic in the plugin's code
    /// is a fault, and selects nothing. Thread: main, inside the plugin's
    /// borrow.
    ///
    /// Just before the load, which hides who wrote each parameter last, the
    /// controllers whose parameters something else has written since are
    /// forgotten, so [`write_again`](Self::write_again) leaves those alone.
    ///
    /// Returns `None` when no Program Change asked for a program since the
    /// last call.
    pub(super) fn select_requested(&self, main: &Main<P, H>, plugin: &mut P) -> Option<Selected> {
        let requested = self.programs.requested.swap(NONE, Ordering::Acquire);
        if requested == NONE {
            return None;
        }
        // A block may have asked again since the swap, and then this is the
        // newer request's, whose preset loads at the next tick.
        let tied_after = self.programs.tied_after.load(Ordering::Relaxed);
        // Both fit once masked, so `new` always returns one.
        let bank_pc = BankPc::new((requested >> 7 & 0x3FFF) as u16, (requested & 0x7F) as u8)?;
        let factory = self.saved.marks().current_factory(&P::PRESETS);
        let mut load = None;
        let _panicked = self.faults.caught(|| {
            let mut listed = hapto_ci::Programs::new();
            plugin.programs(&mut listed, factory);
            if let Some(place) = listed.place_of(bank_pc) {
                load = plugin.select_program(place);
            }
        });
        Some(Selected {
            loaded: load.is_some_and(|index| {
                self.tied.forget_replaced(&self.set);
                if let Some(on_thread) = &main.on_thread {
                    on_thread.driver.learn_before();
                }
                self.load_factory(index)
            }),
            tied_after,
            learned_after: requested >> PROGRAM_BITS,
        })
    }

    /// Writes again what a tied or a learned controller wrote after the
    /// Program Change that `selected` a preset, so the later message wins.
    /// Thread: main.
    ///
    /// The caller has applied the preset's sections, and has run none of the
    /// plugin's code since, because a command or a closure that writes the
    /// same parameter in this tick is newer than the controller. It passes
    /// the request that this tick took, because a block may have played
    /// another Program Change since.
    pub(super) fn write_again(&self, main: &Main<P, H>, selected: Option<Selected>) {
        let Some(selected) = selected.filter(|selected| selected.loaded) else {
            return;
        };
        self.tied.after_program(&self.host, selected.tied_after);
        // After the tied controllers', as learn's comes in a block.
        if let Some(on_thread) = &main.on_thread {
            on_thread.driver.learn_after(selected.learned_after);
        }
    }

    /// Returns whether the instance named a preset since the last call, so
    /// the host reads the parameters and the program again, and whether
    /// one of those wasn't the host's own choice, so the host is told that
    /// its project changed. Thread: main.
    pub(super) fn take_preset_named(&self, main: &Main<P, H>) -> (bool, bool) {
        let named = self.saved.marks().named();
        let by_host = self.programs.host_loads.load(Ordering::Acquire);
        let named_since = named.wrapping_sub(main.preset_names.replace(named));
        let by_host_since = by_host.wrapping_sub(main.host_loads.replace(by_host));
        (named_since > 0, named_since > by_host_since)
    }
}
