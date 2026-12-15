//! The engine's part of the plugin's presets: a factory preset that a host's
//! program list loads, and one that MIDI Program Change asks for on the
//! audio thread, which the next tick loads.

#[cfg(feature = "vst3")]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering};

use hapto_midi::{Message, Midi};

use super::{Engine, HostLink, Main};
use crate::Plugin;
use crate::presets::{MidiProgram, PresetError, PresetRef, load_factory};

/// No factory preset asked for.
const NONE: u32 = u32::MAX;

/// The engine's state of the plugin's programs.
#[derive(Debug)]
pub(super) struct Programs {
    /// The factory preset that MIDI Program Change asked for last, until the
    /// next tick loads it. The audio thread writes it, and nothing waits.
    requested: AtomicU32,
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
            requested: AtomicU32::new(NONE),
            banks: std::array::from_fn(|_| AtomicU16::new(0)),
            #[cfg(feature = "vst3")]
            adopt: AtomicBool::new(false),
            host_loads: AtomicU64::new(0),
        }
    }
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
        match self.saved.marks().get().current {
            Some(PresetRef::Factory(name)) => P::PRESETS
                .index_of(&name)
                .and_then(|place| u32::try_from(place).ok()),
            _ => None,
        }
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

    /// Asks the next tick to load the factory preset of each Program Change
    /// in `midi`, the last one winning, for a plugin that turned Program
    /// Change on. A message that names a bank selects it for its group and
    /// channel, and one that names none stays in the bank selected there
    /// last, or bank 0. Thread: audio. It allocates nothing.
    pub(super) fn request_programs(&self, midi: Midi<'_>) {
        if !P::PRESETS.has_program_change() {
            return;
        }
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
            if let Some(index) = P::PRESETS.by_program(MidiProgram { bank, program }) {
                let index = u32::try_from(index).unwrap_or(NONE);
                self.programs.requested.store(index, Ordering::Release);
            }
        }
    }

    /// Loads the factory preset that MIDI Program Change asked for, if any.
    /// Thread: main.
    pub(super) fn load_requested(&self) {
        let requested = self.programs.requested.swap(NONE, Ordering::Acquire);
        if requested != NONE
            && let Ok(index) = usize::try_from(requested)
        {
            self.load_factory(index);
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
