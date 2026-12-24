//! A plugin's presets: the factory presets that it declares in
//! [`Plugin::PRESETS`](crate::Plugin::PRESETS), the user's own in its data
//! folder, and the [`PresetLibrary`] that lists, loads and saves both for one
//! instance.
//!
//! A preset is a saved block, the JSON object that a host's save writes, and
//! it loads as a host's block does, through the plugin's migration. It keeps
//! the bypass, MIDI learn and the keys that the plugin names with
//! [`Presets::with_kept`], which the load takes from the instance's own
//! state.

mod check;
mod declared;
mod files;
mod library;
mod mark;

#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;
use std::io;

use hapto_ci::BankPc;
use hapto_midi::Program;
use serde::{Deserialize, Serialize};

use crate::{LoadError, SavedState};

pub use check::check_presets;
pub(crate) use declared::check_declared;
pub(crate) use library::Pending;
pub use library::PresetLibrary;
#[cfg(test)]
use library::named;
pub(crate) use mark::{Mark, Marks, SECTION};

/// One factory preset: a name and a saved block.
///
/// The block is the JSON object that a host's save writes, usually read from
/// a file in the plugin's `presets` folder with `include_str!`. A user's
/// preset saved through [`PresetLibrary::save`] is such a file, so an author
/// makes a factory preset by saving one and copying it into the crate.
///
/// # Examples
///
/// ```
/// use hapto_host::Preset;
/// use hapto_host::midi::Program;
///
/// const PAD: Preset = Preset::new(
///     "Warm pad",
///     r#"{"haptoStateVersion":1,"parameters":{"cutoff":800.0}}"#,
/// )
/// .with_category("Pad")
/// .with_author("Example")
/// .with_program(1, Program::number(5));
///
/// assert_eq!((PAD.name(), PAD.category()), ("Warm pad", Some("Pad")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    name: &'static str,
    block: &'static str,
    category: Option<&'static str>,
    author: Option<&'static str>,
    program: Option<MidiProgram>,
}

impl Preset {
    /// Returns the preset `name`, whose saved block is `block`.
    pub const fn new(name: &'static str, block: &'static str) -> Preset {
        Preset {
            name,
            block,
            category: None,
            author: None,
            program: None,
        }
    }

    /// Returns this preset in `category`, such as "Pad" or "Bass", which a
    /// browser groups presets by.
    #[must_use]
    pub const fn with_category(self, category: &'static str) -> Preset {
        Preset {
            category: Some(category),
            ..self
        }
    }

    /// Returns this preset made by `author`.
    #[must_use]
    pub const fn with_author(self, author: &'static str) -> Preset {
        Preset {
            author: Some(author),
            ..self
        }
    }

    /// Returns this preset with the MIDI program `program` in `bank`, which
    /// MIDI Program Change selects it by. Without it, a preset's program
    /// comes from its place in the list ([`Presets::program`]).
    ///
    /// # Panics
    ///
    /// When `bank` is past 16,383, the most that bank select's two 7-bit
    /// halves carry. In a `const`, at compile time.
    #[must_use]
    pub const fn with_program(self, bank: u16, program: Program) -> Preset {
        assert!(bank < 1 << 14, "a bank is 0 to 16383");
        Preset {
            program: Some(MidiProgram { bank, program }),
            ..self
        }
    }

    /// Returns its name.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Returns its saved block.
    pub const fn block(&self) -> &'static str {
        self.block
    }

    /// Returns its category, if it names one.
    pub const fn category(&self) -> Option<&'static str> {
        self.category
    }

    /// Returns its author, if it names one.
    pub const fn author(&self) -> Option<&'static str> {
        self.author
    }
}

/// A MIDI program that selects a factory preset: the bank that bank select
/// sets, its two 7-bit halves as one number, and the program that Program
/// Change sends.
///
/// It converts into MIDI-CI's [`BankPc`], which counts the program from 0 as
/// Program Change sends it, so
/// [`Programs::push`](hapto_ci::Programs::push) takes it as it is.
///
/// # Examples
///
/// ```
/// use hapto_host::ci::BankPc;
/// use hapto_host::midi::Program;
/// use hapto_host::{MidiProgram, Preset, Presets};
///
/// const PRESETS: Presets = Presets::new(&[Preset::new("Init", "{}"), Preset::new("Pad", "{}")]);
///
/// // By its place in the list: the second preset is program 2 of bank 0.
/// let pad = PRESETS.program(1).ok_or("listed")?;
/// assert_eq!(pad, MidiProgram { bank: 0, program: Program::number(2) });
/// assert_eq!(pad.bank_select(), (0, 0));
/// // Program 2 is 1 on the wire, which MIDI-CI's ProgramList lists.
/// assert_eq!(BankPc::from(pad).to_array(), [0, 0, 1]);
/// # Ok::<(), &str>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MidiProgram {
    /// The bank, 0 to 16,383: bank select's high half times 128, plus its
    /// low half.
    pub bank: u16,
    /// The program.
    pub program: Program,
}

impl MidiProgram {
    /// Returns the bank as bank select's high and low halves, each 0 to 127.
    pub const fn bank_select(self) -> (u8, u8) {
        ((self.bank >> 7) as u8 & 0x7F, self.bank as u8 & 0x7F)
    }
}

impl From<MidiProgram> for BankPc {
    /// Returns the bank and the program as MIDI-CI's `ProgramList` lists
    /// them, with the bank's 14 bits that
    /// [`bank_select`](MidiProgram::bank_select) sends.
    fn from(program: MidiProgram) -> BankPc {
        // Both fit once masked, so `new` always returns one.
        BankPc::new(program.bank & 0x3FFF, program.program.wire() & 0x7F).unwrap_or_default()
    }
}

/// The presets that a plugin declares in
/// [`Plugin::PRESETS`](crate::Plugin::PRESETS): its factory presets, the
/// state that a preset keeps, and whether MIDI Program Change loads one.
///
/// A plugin with presets has the user's own presets too, which its page saves
/// through [`PresetLibrary`]. [`Presets::NONE`], the default, is for a plugin
/// with no presets at all.
///
/// An exported plugin's presets are checked at compile time, as its
/// [`PluginInfo`](crate::PluginInfo) is: an empty name, two presets with one
/// name or one MIDI program, and Program Change turned on without MIDI
/// input fail the build. [`check_presets`] checks the same and more in the
/// plugin's tests.
///
/// # Examples
///
/// ```
/// use hapto_host::{Preset, Presets};
///
/// const PRESETS: Presets = Presets::new(&[
///     Preset::new("Init", r#"{"haptoStateVersion":1,"parameters":{}}"#),
///     Preset::new("Pluck", r#"{"haptoStateVersion":1,"parameters":{"decay":0.2}}"#),
/// ])
/// // The output level stays where the user set it.
/// .with_kept(&["output"])
/// .with_program_change();
///
/// assert_eq!(PRESETS.factory().len(), 2);
/// assert_eq!(PRESETS.index_of("Pluck"), Some(1));
/// assert!(PRESETS.has_program_change());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presets {
    factory: &'static [Preset],
    keeps: &'static [&'static str],
    program_change: bool,
    on: bool,
}

impl Presets {
    /// No presets: no factory presets, no user presets and no program list.
    pub const NONE: Presets = Presets {
        factory: &[],
        keeps: &[],
        program_change: false,
        on: false,
    };

    /// Returns presets whose factory presets are `factory`, in the order
    /// that a host's list and the page show them. With an empty list, the
    /// plugin has the user's own presets alone.
    pub const fn new(factory: &'static [Preset]) -> Presets {
        Presets {
            factory,
            keeps: &[],
            program_change: false,
            on: true,
        }
    }

    /// Returns these presets with `keys` kept as they are when a preset
    /// loads, besides the bypass and MIDI learn, which every preset keeps.
    ///
    /// Each key names a listed parameter, a parameter made at run time by its
    /// path, or a session section, such as a window's size or a tuning table
    /// that belongs to the user rather than to a sound. One key keeps each of
    /// the three that it names.
    #[must_use]
    pub const fn with_kept(self, keys: &'static [&'static str]) -> Presets {
        Presets {
            keeps: keys,
            ..self
        }
    }

    /// Returns these presets loaded by MIDI Program Change, each by its
    /// [`program`](Self::program), through the default
    /// [`Plugin::programs`](crate::Plugin::programs) and
    /// [`Plugin::select_program`](crate::Plugin::select_program), which a
    /// plugin with a MIDI-CI identity also serves as MIDI-CI's `ProgramList`.
    /// Without it, Program Change reaches only the processor, unless the
    /// plugin lists programs of its own. It needs MIDI input
    /// ([`PluginInfo::midi_input`](crate::PluginInfo::midi_input)). A VST3
    /// host routes Program Change through the program list too, which
    /// needs two or more presets, each at its program's place in bank 0;
    /// otherwise Program Change reaches a VST3 plugin on its event inputs
    /// alone.
    ///
    /// The preset loads at the next tick. If a learned controller, or a
    /// [registered controller](crate::RegisteredController) that the plugin
    /// ties to a parameter, follows the Program Change in the host's MIDI, its
    /// value stays when the preset loads. One that came before the Program
    /// Change gives way to the preset. If the user or the host has moved the
    /// parameter since the controller, the controller's value doesn't come
    /// back.
    #[must_use]
    pub const fn with_program_change(self) -> Presets {
        Presets {
            program_change: true,
            ..self
        }
    }

    /// Returns whether these are [`Presets::NONE`]: no factory presets and
    /// no user presets.
    pub const fn is_none(&self) -> bool {
        !self.on
    }

    /// Returns the factory presets.
    pub const fn factory(&self) -> &'static [Preset] {
        self.factory
    }

    /// Returns the keys that a preset keeps besides the bypass and MIDI
    /// learn.
    pub const fn keeps(&self) -> &'static [&'static str] {
        self.keeps
    }

    /// Returns whether MIDI Program Change loads a factory preset.
    pub const fn has_program_change(&self) -> bool {
        self.program_change
    }

    /// Returns the place of the factory preset named `name`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.factory.iter().position(|preset| preset.name == name)
    }

    /// Returns the MIDI program of the factory preset at `index`: the one
    /// that it sets with [`Preset::with_program`], or else program
    /// `index % 128` of bank `index / 128`.
    pub fn program(&self, index: usize) -> Option<MidiProgram> {
        let preset = self.factory.get(index)?;
        Some(preset.program.unwrap_or_else(|| {
            let bank = u16::try_from(index / 128).unwrap_or(u16::MAX) & 0x3FFF;
            let program = Program::from_wire(u8::try_from(index % 128).unwrap_or(0));
            MidiProgram { bank, program }
        }))
    }

    /// Returns the place of the first factory preset whose program is
    /// `program`, without allocating, as the audio thread looks one up.
    pub fn by_program(&self, program: MidiProgram) -> Option<usize> {
        (0..self.factory.len()).find(|&index| self.program(index) == Some(program))
    }
}

/// Loads the factory preset at `index` of `presets` into `saved`, as the
/// current preset, which the host's program list then shows. `None` when no
/// preset is at `index`.
///
/// Thread: any but audio.
pub(crate) fn load_factory(
    saved: &SavedState,
    presets: Presets,
    index: usize,
) -> Option<Result<(), LoadError>> {
    let preset = presets.factory().get(index)?;
    let mark = Mark {
        current: Some(PresetRef::Factory(preset.name().to_owned())),
        modified: false,
        program: u32::try_from(index).unwrap_or(u32::MAX),
        rest: saved.marks().get().rest,
    };
    Some(saved.load_preset(preset.block().as_bytes(), presets.keeps(), mark))
}

/// A preset as the user chooses it: a factory preset or one of the user's
/// own, by name.
///
/// # Examples
///
/// ```
/// use hapto_host::PresetRef;
///
/// let preset = PresetRef::User("My pad".into());
/// assert_eq!((preset.name(), preset.is_user()), ("My pad", true));
/// assert_eq!(serde_json::to_string(&preset)?, r#"{"user":"My pad"}"#);
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PresetRef {
    /// The factory preset of this name.
    Factory(String),
    /// The user's preset of this name.
    User(String),
}

impl PresetRef {
    /// Returns its name.
    pub fn name(&self) -> &str {
        match self {
            PresetRef::Factory(name) | PresetRef::User(name) => name,
        }
    }

    /// Returns whether it is one of the user's own.
    pub fn is_user(&self) -> bool {
        matches!(self, PresetRef::User(_))
    }
}

/// The preset that an instance loaded last, and whether its state changed
/// since.
///
/// # Examples
///
/// ```
/// use hapto_host::{CurrentPreset, PresetRef};
///
/// let current = CurrentPreset { preset: PresetRef::Factory("Pluck".into()), modified: true };
/// assert_eq!(current.to_string(), "Pluck (modified)");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentPreset {
    /// The preset.
    pub preset: PresetRef,
    /// Whether a parameter or a section that it doesn't keep changed since it
    /// loaded.
    pub modified: bool,
}

impl fmt::Display for CurrentPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.preset.name())?;
        if self.modified {
            f.write_str(" (modified)")?;
        }
        Ok(())
    }
}

/// Why a preset wasn't listed, loaded, saved, renamed or deleted, or why
/// [`check_presets`] refused a plugin's factory presets.
///
/// # Examples
///
/// ```
/// use hapto_host::PresetError;
///
/// let error = PresetError::BadName("a/b".into());
/// assert_eq!(error.to_string(), "\"a/b\" can't be a preset's name");
///
/// // The cause is the error's source, not part of its text.
/// let io = std::io::Error::other("the disk is full");
/// let error = PresetError::Io(io);
/// assert_eq!(error.to_string(), "the user's presets couldn't be read or written");
/// let source = std::error::Error::source(&error).map(ToString::to_string);
/// assert_eq!(source.as_deref(), Some("the disk is full"));
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum PresetError {
    /// The plugin declares no presets ([`Presets::NONE`]).
    NoPresets,
    /// No preset has the name.
    NotFound(PresetRef),
    /// The name can't be a file's name on every system, so no user preset
    /// takes it.
    BadName(String),
    /// A rename's new name is another preset's already.
    Taken(String),
    /// The user's data folder is unknown, because the variable that names it
    /// is unset, and no folder was set for the user's presets.
    NoFolder,
    /// The user's preset folder or file couldn't be read or written, for
    /// the reason that it holds, which is also its
    /// [`source`](Error::source).
    Io(io::Error),
    /// The preset's block didn't load, for the reason that it holds, which
    /// is also its [`source`](Error::source).
    Load {
        /// The preset.
        preset: PresetRef,
        /// Why.
        error: LoadError,
    },
    /// A factory preset has an empty name.
    EmptyName,
    /// Two factory presets share this name.
    RepeatedName(String),
    /// Two factory presets share a MIDI program.
    RepeatedProgram {
        /// The first.
        first: &'static str,
        /// The second, whose program the first has already.
        second: &'static str,
    },
    /// Program Change loads the presets, but the plugin takes no MIDI input.
    NoMidiInput,
    /// A factory preset's `parameters`, after the plugin's migration, hold a
    /// key that the plugin doesn't declare, which a load would keep and
    /// every later save would write back.
    UnknownKey {
        /// The preset.
        preset: &'static str,
        /// The key.
        key: String,
    },
    /// A factory preset's `pluginStateVersion` is newer than the plugin's
    /// [`SCHEMA_VERSION`](crate::Plugin::SCHEMA_VERSION), which every later
    /// save would write.
    NewerSchema {
        /// The preset.
        preset: &'static str,
        /// The version that it carries.
        version: u64,
    },
    /// A factory preset's section didn't apply: the apply of the participant
    /// registered under `key` failed or panicked.
    SectionRefused {
        /// The preset.
        preset: &'static str,
        /// The section's key.
        key: String,
    },
    /// A key that [`Presets::with_kept`] names, which no declared
    /// parameter, nothing that a new instance saves, and nothing in a
    /// factory preset has.
    UnknownKept(&'static str),
}

impl fmt::Display for PresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PresetError::NoPresets => f.write_str("the plugin has no presets"),
            PresetError::NotFound(preset) => write!(f, "no preset is named {:?}", preset.name()),
            PresetError::BadName(name) => write!(f, "{name:?} can't be a preset's name"),
            PresetError::Taken(name) => write!(f, "a preset is named {name:?} already"),
            PresetError::NoFolder => f.write_str("the folder of the user's presets is unknown"),
            PresetError::Io(_) => f.write_str("the user's presets couldn't be read or written"),
            PresetError::Load { preset, .. } => {
                write!(f, "the preset {:?} didn't load", preset.name())
            }
            PresetError::EmptyName => f.write_str("a factory preset has an empty name"),
            PresetError::RepeatedName(name) => {
                write!(f, "two factory presets are named {name:?}")
            }
            PresetError::RepeatedProgram { first, second } => write!(
                f,
                "the factory presets {first:?} and {second:?} have the same MIDI program"
            ),
            PresetError::NoMidiInput => {
                f.write_str("Program Change loads the presets, but the plugin takes no MIDI input")
            }
            PresetError::UnknownKey { preset, key } => write!(
                f,
                "the factory preset {preset:?} holds the parameter {key:?}, which the plugin \
                 doesn't declare"
            ),
            PresetError::NewerSchema { preset, version } => write!(
                f,
                "the factory preset {preset:?} is of the plugin's state version {version}, \
                 newer than the plugin's own"
            ),
            PresetError::SectionRefused { preset, key } => write!(
                f,
                "the section {key:?} of the factory preset {preset:?} didn't apply"
            ),
            PresetError::UnknownKept(key) => write!(
                f,
                "the kept key {key:?} names nothing that the plugin declares or saves"
            ),
        }
    }
}

impl Error for PresetError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            PresetError::Io(error) => Some(error),
            PresetError::Load { error, .. } => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for PresetError {
    fn from(error: io::Error) -> Self {
        PresetError::Io(error)
    }
}
