//! The example gain: a gain in dB, a bypass, a mode with three names, a label
//! that is saved and undoable, a level meter, and a gain that a MIDI
//! controller can be learned to.
//!
//! It shows a plugin that uses the parts Hapto builds for it: parameters,
//! saved state, undo, the session, learn and the VST3 and Audio Units
//! exports. The guide `docs/first-plugin.md` walks through it.
//!
//! The plugin turns learn on, and the page does the rest. Its Learn button
//! and Learn in the gain slider's menu arm learn on the gain, and from then
//! on the next controller that a host or the app's MIDI inputs send drives
//! it.

#[cfg(feature = "vst3")]
hapto_host::export_vst3!(Gain);
#[cfg(feature = "au")]
hapto_host::export_au!(Gain);

use hapto_host::layout::Stereo;
use hapto_host::{
    Audio, Block, Commands, Editor, EditorParts, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Size, Smoother, Status, ValueFields, Values, db_to_gain,
};
use hapto_learn::Config;
use hapto_params::{Bool, Changes, Choice, Choices, Float, LiveValue, LiveWriter, Params, Value};
use hapto_undo::{Bound, History};

const LABEL_KEY: &str = "label";
const DEFAULT_LABEL: &str = "Untitled";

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
    /// The output's peak level, left and right, where 1 is full scale.
    level: LiveValue<[f32; 2]>,
}

/// The commands that the page calls, which run at the plugin's next tick,
/// before its idle.
#[hapto_host::commands]
impl Gain {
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

    /// The output's peak level, left and right, as the page's meter shows
    /// it.
    pub fn level(&self) -> [f32; 2] {
        self.values.level.get()
    }

    /// The undo history of the parameters and the label.
    pub fn history(&self) -> &History {
        &self.history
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
        let level = LiveValue::new([0.0, 0.0], parts.set());

        // Hapto keeps the parts for the instance's life, so the gain keeps
        // only the handles that it reads.
        Gain {
            params,
            history,
            values: GainValues { label, level },
        }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> GainProcessor {
        GainProcessor::new(
            self.params.clone(),
            self.values.level.writer(),
            setup.sample_rate,
        )
    }

    /// The page: a slider on the gain, whose menu has Learn and Forget, a
    /// meter of the output's level, a field for the label, a button that arms
    /// MIDI learn on the gain, and the plugin's version, through the plugin's
    /// command. Its source is `page/`, a Vite and React app, and `build.rs`
    /// embeds it.
    ///
    /// The page binds the plugin's values, so it shows the label a load or an
    /// undo brings, and a rename from the page is the user's write, which undo
    /// records and the plugin saves.
    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        hapto_webview::page!(parts)
            .with_size(Size {
                width: 420,
                height: 300,
            })
            .values(&self.values)
            .into_editor()
    }
}

/// How long the gain takes to follow its parameter, in seconds.
const RAMP: f32 = 0.02;

/// The audio-thread half: a gain and a mode over the first two channels.
#[derive(Debug)]
pub struct GainProcessor {
    params: GainParams,
    /// What the fields below were last read from.
    changes: Changes,
    /// The gain's factor, which takes [`RAMP`] to follow the parameter, so
    /// that a change does not click.
    gain: Smoother,
    mode: Mode,
    bypassed: bool,
    /// Shows the output's level on the page's meter.
    level: LiveWriter<[f32; 2]>,
}

impl GainProcessor {
    fn new(params: GainParams, level: LiveWriter<[f32; 2]>, sample_rate: f64) -> Self {
        let mut processor = GainProcessor {
            params,
            changes: Changes::new(),
            gain: Smoother::exponential(RAMP, sample_rate),
            mode: Mode::Clean,
            bypassed: false,
            level,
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
        self.gain.set(db_to_gain(gain.get()));
        self.mode = mode.get();
        self.bypassed = bypass.get();
    }

    /// Plays the gain and the mode. The gain takes one step each frame.
    fn apply(&mut self, audio: &mut Audio<'_, Stereo>) {
        let mode = self.mode;
        for frame in audio.frames_mut() {
            let gain = self.gain.step();
            for sample in frame {
                *sample = match mode {
                    Mode::Clean => *sample * gain,
                    Mode::Warm => (*sample * gain).tanh(),
                    Mode::Hot => (*sample * gain * 3.0).tanh(),
                };
            }
        }
    }
}

impl Processor for GainProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        self.retune();
        if !self.bypassed {
            self.apply(&mut block.audio);
        }
        self.level.write_max(block.audio.peaks());
        Status::Continue
    }

    fn reset(&mut self) {
        self.gain.snap(db_to_gain(self.params.gain.get()));
    }
}
