//! The engine's part of the plugin's presets: a factory preset that a host's
//! program list loads, and one that MIDI Program Change asks for on the
//! audio thread, which the next tick loads.

use std::sync::atomic::{AtomicU32, Ordering};

use hapto_midi::{Message, Midi};

use super::{Engine, HostLink, Main};
use crate::Plugin;
use crate::presets::{MidiProgram, PresetError, PresetRef, load_factory};

/// No factory preset asked for.
const NONE: u32 = u32::MAX;

/// The factory preset that MIDI Program Change asked for last, until the
/// next tick loads it. The audio thread writes it, and nothing waits.
#[derive(Debug)]
pub(super) struct Requested(AtomicU32);

impl Default for Requested {
    fn default() -> Self {
        Requested(AtomicU32::new(NONE))
    }
}

impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Returns the place of the factory preset that the host's program list
    /// shows. Any thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn program(&self) -> u32 {
        self.saved.marks().get().program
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

    /// Loads the factory preset at `index` when it isn't the one that the
    /// host's program list shows, as a host's choice in the list does, and
    /// returns whether `index` is a factory preset's place. A preset that
    /// doesn't load writes its reason once, as a refused load of the host's
    /// does. Any thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn select_program(&self, index: u32) -> bool {
        let Ok(place) = usize::try_from(index) else {
            return false;
        };
        if place >= P::PRESETS.factory().len() {
            return false;
        }
        if index != self.program() {
            self.load_factory(place);
        }
        true
    }

    /// Loads the factory preset at `index`, and writes the reason once when
    /// it doesn't load. Returns whether it loaded. On the main thread, the
    /// plugin's library loads it, which first captures what changed since
    /// the last tick. Any thread but audio.
    pub(crate) fn load_factory(&self, index: usize) -> bool {
        let loaded = match self.main.lend() {
            Ok(main) => match &main.on_thread {
                Some(on_thread) => on_thread.driver.presets().load_at(index),
                None => load_factory(&self.saved, P::PRESETS, index),
            },
            Err(_) => load_factory(&self.saved, P::PRESETS, index),
        };
        match loaded {
            Some(Ok(())) => true,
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
    /// Change on. A message names the bank that the host selected before it,
    /// or bank 0. Thread: audio. It allocates nothing.
    pub(super) fn request_programs(&self, midi: Midi<'_>) {
        if !P::PRESETS.has_program_change() {
            return;
        }
        for message in midi.messages() {
            if let Message::Program { program, bank, .. } = message {
                let wanted = MidiProgram {
                    bank: bank.unwrap_or(0),
                    program,
                };
                if let Some(index) = P::PRESETS.by_program(wanted) {
                    let index = u32::try_from(index).unwrap_or(NONE);
                    self.requested.0.store(index, Ordering::Release);
                }
            }
        }
    }

    /// Loads the factory preset that MIDI Program Change asked for, if any.
    /// Thread: main.
    pub(super) fn load_requested(&self) {
        let requested = self.requested.0.swap(NONE, Ordering::Acquire);
        if requested != NONE
            && let Ok(index) = usize::try_from(requested)
        {
            self.load_factory(index);
        }
    }

    /// Returns whether the instance named a preset since the last call, so
    /// the host reads the parameters and the program again. Thread: main.
    pub(super) fn take_preset_named(&self, main: &Main<P, H>) -> bool {
        let named = self.saved.marks().named();
        main.preset_names.replace(named) != named
    }
}
