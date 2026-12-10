//! The example gain: a gain in dB, a bypass, a mode with three names, a label
//! that is saved and undoable, and a gain that a MIDI controller can be
//! learned to.
//!
//! It shows a plugin that uses the parts Hapto builds for it: parameters,
//! saved state, undo, the session, learn and the VST3 and Audio Units
//! exports. The guide `docs/first-plugin.md` walks through it.
//!
//! The page's Learn button calls the plugin's `learn_gain` command, which
//! arms learn on the gain, and from then on the next controller that a host
//! or the app's MIDI inputs send drives it.

#[cfg(feature = "vst3")]
hapto_host::export_vst3!(Gain);
#[cfg(feature = "au")]
hapto_host::export_au!(Gain);

use hapto_host::layout::Stereo;
use hapto_host::{
    Block, Commands, Editor, EditorParts, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Size,
    Status, ValueFields, Values,
};
use hapto_learn::{Config, LearnError, Takes};
use hapto_params::{Bool, Changes, Choice, Choices, Float, Params, Value};
use hapto_undo::{Bound, History};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const LABEL_KEY: &str = "label";
const DEFAULT_LABEL: &str = "Untitled";

/// The gain's MIDI learn state, as the page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum LearnState {
    /// No controller drives the gain.
    Off,
    /// Learn waits for the next controller.
    Armed,
    /// A controller drives the gain.
    Learned,
}

/// What each mode does to the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choices)]
enum Mode {
    /// Gain only.
    Clean,
    /// Gain, then a soft clip.
    Warm,
    /// Gain with three times the drive, then a soft clip.
    Hot,
}

/// The parameters, in the order hosts list them, each declared where it is
/// held.
#[derive(Debug, Clone, Params)]
pub struct GainParams {
    #[param(
        "gain", "Gain", -60.0..=12.0, 0.0,
        step = 0.1, unit = "dB",
    )]
    gain: Float,
    #[param("mode", "Mode", Mode::Clean)]
    mode: Choice<Mode>,
    #[param("bypass", "Bypass", false, bypass)]
    bypass: Bool,
}

/// The plugin, on the main thread.
#[derive(Debug)]
pub struct Gain {
    parts: Parts,
    params: GainParams,
    history: History,
    values: GainValues,
}

/// The values that the page shows, each keyed by its field's name.
#[derive(Debug, ValueFields)]
struct GainValues {
    /// The instance's name, which the page renames. It is saved, and a rename
    /// is one undo step.
    label: Value<String>,
    /// The gain's MIDI learn state.
    learn: Value<LearnState>,
}

/// The commands that the page calls, which run at the plugin's next tick,
/// before its idle.
#[hapto_host::commands]
impl Gain {
    /// Arms the gain for MIDI learn, so the next controller that a block
    /// brings drives it once the next tick commits it.
    ///
    /// # Errors
    ///
    /// As [`Learn::arm`](hapto_learn::Learn::arm).
    pub fn learn_gain(&mut self) -> Result<(), LearnError> {
        let gain = self.params.gain.id();
        self.parts.learn().arm(gain, Takes::CONTROLLER)
    }

    /// The plugin's version, which the page shows in its header.
    pub fn version(&self) -> &'static str {
        Self::INFO.version
    }
}

impl Gain {
    /// The label now.
    pub fn label(&self) -> String {
        self.values.label.get()
    }

    /// Renames the instance: one undo step, saved with the plugin from the
    /// next tick.
    pub fn set_label(&self, label: &str) {
        self.values.label.set(label.to_owned());
    }

    /// The undo history of the parameters and the label.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Whether a controller is learned to the gain.
    pub fn gain_is_learned(&self) -> bool {
        self.parts.learn().mapping(self.params.gain.id()).is_some()
    }

    /// Returns the gain's MIDI learn state, as the page shows it.
    pub fn learn_state(&self) -> LearnState {
        self.values.learn.get()
    }
}

impl Plugin for Gain {
    const INFO: PluginInfo = hapto_host::manifest_info! {
        midi_input: true,
        midi_output: false,
    };

    const COMMANDS: Commands<Self> = Commands::methods();

    const VALUES: Values = Values::fields::<GainValues>();

    type Params = GainParams;

    type Processor = GainProcessor;

    fn new(params: GainParams, mut parts: Parts) -> Self {
        let history = parts.undo(Bound::default());
        parts.midi_learn(Config::default());

        let label = parts
            .saved_value(LABEL_KEY, DEFAULT_LABEL.to_owned())
            .expect("a free key");
        history.enroll(&label, "Rename").expect("a new value");

        let learn = Value::new(LearnState::Off, parts.set());
        Gain {
            parts,
            params,
            history,
            values: GainValues { label, learn },
        }
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> GainProcessor {
        GainProcessor::new(self.params.clone())
    }

    /// The page: a slider on the gain, a field for the label, a button that
    /// arms MIDI learn on the gain, and the plugin's version, the last two
    /// through the plugin's commands. Its source is `page/`, a Vite and React
    /// app, and `build.rs` embeds it.
    ///
    /// The page binds the plugin's values, so it shows the label a load or an
    /// undo brings, and a rename from the page is the user's write, which undo
    /// records and the plugin saves.
    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        hapto_webview::page!(parts)
            .with_size(Size {
                width: 420,
                height: 260,
            })
            .values(&self.values)
            .into_editor()
    }

    /// Writes learn's state for the page, after the tick's commands, so a
    /// Learn the page asked for shows as armed at once.
    fn idle(&mut self) {
        let state = if self.parts.learn().armed().is_some() {
            LearnState::Armed
        } else if self.gain_is_learned() {
            LearnState::Learned
        } else {
            LearnState::Off
        };
        if self.values.learn.get() != state {
            self.values.learn.set(state);
        }
    }
}

/// The audio-thread half: a gain and a mode over the first two channels.
#[derive(Debug)]
pub struct GainProcessor {
    params: GainParams,
    /// What the fields below were last read from.
    changes: Changes,
    gain: f32,
    mode: Mode,
    bypassed: bool,
}

impl GainProcessor {
    fn new(params: GainParams) -> Self {
        let mut processor = GainProcessor {
            params,
            changes: Changes::new(),
            gain: 1.0,
            mode: Mode::Clean,
            bypassed: false,
        };
        processor.retune();
        processor
    }

    /// Reads the parameters again when one moved. Atomics only.
    fn retune(&mut self) {
        let GainParams { gain, mode, bypass } = &self.params;
        if !self.changes.moved([gain, mode, bypass]) {
            return;
        }
        self.gain = 10.0_f32.powf(gain.get() / 20.0);
        self.mode = mode.get();
        self.bypassed = bypass.get();
    }
}

impl Processor for GainProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        self.retune();
        if self.bypassed {
            return Status::Continue;
        }
        let (gain, mode) = (self.gain, self.mode);
        for channel in block.audio.channels_mut() {
            for sample in channel {
                *sample = match mode {
                    Mode::Clean => *sample * gain,
                    Mode::Warm => (*sample * gain).tanh(),
                    Mode::Hot => (*sample * gain * 3.0).tanh(),
                };
            }
        }
        Status::Continue
    }
}
