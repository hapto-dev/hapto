//! The engine's part of the plugin's presets and programs: a factory preset
//! that a host's program list loads, and a program that MIDI Program Change
//! asks for on the audio thread, which the next tick selects.

#[cfg(feature = "vst3")]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
#[cfg(hapto_native_format)]
use std::time::Duration;

use hapto_ci::BankPc;
use hapto_midi::{Message, Midi};

use super::request::Request;
use super::{Engine, HostLink, Main};
use crate::Plugin;
use crate::presets::{PresetError, PresetRef, load_factory};

/// How long an offline render waits for a tick to select its program: far
/// longer than ticks are apart, for a host whose main thread is busy.
#[cfg(hapto_native_format)]
const PROGRAM_WAIT: Duration = Duration::from_secs(1);

/// How many ticks with blocks playing a VST3 host has, after it loads the
/// state, to send back the program that it stored: about a second's, enough
/// for a host that sends it as it opens the project.
#[cfg(feature = "vst3")]
const ADOPT_TICKS: u32 = 60;

/// The engine's state of the plugin's programs.
#[derive(Debug)]
pub(super) struct Programs {
    /// The bank and the program that MIDI Program Change asked for last, as
    /// `bank << 7 | program`. The audio thread asks, and only an offline
    /// render waits.
    pub(super) requested: Request,
    /// The bank that each group's channel selected last, at `group * 16 +
    /// channel`, which a Program Change that names no bank stays in. Only
    /// the audio thread reads and writes it.
    banks: [AtomicU16; 256],
    /// How many of [`ADOPT_TICKS`] are left since a VST3 host loaded the
    /// state, or 0 once it has set the program. While any are, the program
    /// that it sets is taken as its own stored value sent back, and loads
    /// nothing.
    #[cfg(feature = "vst3")]
    adopt: AtomicU32,
    /// How many presets loaded as the host chose them, through its program
    /// list, Audio Units' present preset or MIDI Program Change.
    host_loads: AtomicU64,
}

impl Default for Programs {
    fn default() -> Self {
        Programs {
            requested: Request::new(),
            banks: std::array::from_fn(|_| AtomicU16::new(0)),
            #[cfg(feature = "vst3")]
            adopt: AtomicU32::new(0),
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
    /// back, which loads nothing, as a host's load of the state asks, until
    /// [`ADOPT_TICKS`] with blocks playing have passed. Any thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn adopt_program(&self) {
        self.programs.adopt.store(ADOPT_TICKS, Ordering::Release);
    }

    /// Counts a tick with blocks playing toward [`ADOPT_TICKS`]. Thread:
    /// main.
    #[cfg(feature = "vst3")]
    pub(super) fn count_adopt_tick(&self) {
        self.programs
            .adopt
            .update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.saturating_sub(1)
            });
    }

    /// Loads the factory preset at `index`, as a host's choice in its
    /// program list, unless the choice is taken as the host's stored value
    /// sent back, or is the factory preset in effect. While none is in
    /// effect, any other choice loads.
    ///
    /// - A choice taken as sent back that isn't the program shown asks the
    ///   host to read the values again.
    /// - Any other choice is newer than a Program Change that waits for the
    ///   tick, which is forgotten unless the choice is refused.
    /// - A preset that doesn't load writes its reason once, as a refused load
    ///   of the host's does.
    ///
    /// Any thread but audio.
    #[cfg(feature = "vst3")]
    pub(crate) fn select_program(&self, index: u32) -> Chosen {
        let Some(place) = usize::try_from(index)
            .ok()
            .filter(|&place| place < P::PRESETS.factory().len())
        else {
            return Chosen::Refused;
        };
        if self.programs.adopt.swap(0, Ordering::AcqRel) > 0 {
            if self.program() != index {
                // The host's list now shows a program that the plugin didn't
                // load.
                self.set.request_rescan();
            }
            return Chosen::Kept;
        }
        if self.program_in_effect() == Some(index) {
            self.forget_requested();
            return Chosen::Kept;
        }
        if self.choose_factory(place) {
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

    /// Loads the factory preset at `index` that the host chose, which is
    /// newer than a Program Change that waits for the tick, so that one is
    /// forgotten. Returns whether it loaded. Any thread but audio.
    #[cfg(hapto_native_format)]
    pub(crate) fn choose_factory(&self, index: usize) -> bool {
        let loaded = self.load_factory(index);
        if loaded {
            self.forget_requested();
        }
        loaded
    }

    /// Loads the factory preset at `index` for the host, and writes the
    /// reason once when it doesn't load. Returns whether it loaded. On
    /// the main thread, the plugin's library loads it, which first captures
    /// what changed since the last tick. Any thread but audio.
    fn load_factory(&self, index: usize) -> bool {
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
    /// selected there last, or bank 0. Thread: audio. It allocates nothing.
    pub(super) fn request_programs(&self, midi: Midi<'_>) {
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
            let requested = u32::from(bank & 0x3FFF) << 7 | u32::from(program.wire() & 0x7F);
            self.programs.requested.ask(requested);
        }
    }

    /// Forgets the program that MIDI Program Change asked for, if the next
    /// tick hasn't selected it yet. Thread: any but audio.
    pub(super) fn forget_requested(&self) {
        self.programs.requested.forget();
    }

    /// Selects the program that MIDI Program Change asked for, if any: it
    /// reads the plugin's programs, calls its `select_program` with the
    /// place of the first one of that bank and program, and loads the
    /// factory preset that it returns, if any, unless the program is already
    /// current and that preset in effect. A panic in the plugin's code is a
    /// fault, and selects nothing. Thread: main, inside the plugin's borrow.
    ///
    /// Returns `None` when no Program Change asked for a program since the
    /// last call, and otherwise whether a preset loaded.
    pub(super) fn select_requested(&self, plugin: &mut P) -> Option<bool> {
        let requested = self.programs.requested.take()?;
        let bank = u16::try_from(requested >> 7).unwrap_or(u16::MAX);
        let program = u8::try_from(requested & 0x7F).unwrap_or(0);
        let bank_pc = BankPc::new(bank, program)?;
        let factory = self.saved.marks().current_factory(&P::PRESETS);
        let mut load = None;
        let _panicked = self.faults.caught(|| {
            let mut listed = hapto_ci::Programs::new();
            plugin.programs(&mut listed, factory);
            if let Some(place) = listed.place_of(bank_pc) {
                // The current program keeps what the player changed in its
                // preset, because a DAW sends a track's Program Change again
                // at each start of playback.
                let current = listed.current() == Some(place);
                load = plugin
                    .select_program(place)
                    .filter(|&index| !current || factory != Some(index));
            }
        });
        let loaded = load.is_some_and(|index| self.load_factory(index));
        if loaded {
            // After the load, which drops the mark.
            self.set.mark_midi_change();
        }
        Some(loaded)
    }

    /// Has the program that an offline render's block asked for selected
    /// before the next block, which would play the old preset otherwise,
    /// because such a render runs ahead of the ticks.
    ///
    /// On the main thread no tick can come until the block returns, so the
    /// plugin's part of one runs here. It calls no host, which may hold a lock
    /// around the block. On any other thread the call
    /// [waits](Self::await_tick) for a tick. Thread: the render's, after its
    /// block.
    #[cfg(hapto_native_format)]
    pub(crate) fn await_program(&self) {
        let requested = &self.programs.requested;
        if !requested.waits() {
            return;
        }
        match self.main.owned() {
            Some(main) => self.guard((), || drop(self.tick_plugin(main))),
            None => self.await_tick(requested, PROGRAM_WAIT),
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
