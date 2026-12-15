//! The example synth: sine voices that a MIDI keyboard plays.
//!
//! It shows an instrument that plays MIDI through [`Poly`]:
//!
//! - `play` cuts the block at each message, which is in one form whatever
//!   the host sent, and gives each note one of the synth's voices.
//! - `Poly` calls a voice when its note starts and when nothing holds it
//!   any more.
//! - A voice reads the note's pitch and pressure from its [`Expression`]. A
//!   bend, a note's own pitch, MPE and a VST3 host's tuning expression all
//!   arrive in the pitch.
//! - A voice renders mono into its [`VoiceAudio`], which places it by the
//!   note's pan.
//! - Three factory presets, files in its `presets` folder, set its level,
//!   release and octave. A host lists them as its presets, and MIDI Program
//!   Change chooses one.
//!
//! Its `cdylib` is a VST3 module through Hapto's exporter (the `vst3`
//! feature) and, on macOS, an Audio Unit (the `au` feature), both on by
//! default. The `standalone` feature makes it an app of its own, which plays
//! the computer's MIDI inputs.

#[cfg(feature = "vst3")]
hapto_host::export_vst3!(Synth);
#[cfg(feature = "au")]
hapto_host::export_au!(Synth);

use std::f32::consts::TAU;

use hapto_host::layout::StereoOut;
use hapto_host::midi::{Expression, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
use hapto_host::{
    Block, Parts, Plugin, PluginInfo, Preset, Presets, ProcessSetup, Processor, Status,
};
use hapto_params::{Declarer, Float, FloatDecl, Params};

/// How many notes sound at once.
const VOICES: usize = 16;
/// The level at which a released note stops, 60 dB down.
const SILENT: f32 = 1e-3;
/// The level of a note at velocity 1, until a preset sets another.
const LEVEL: f32 = 0.25;
/// How long a released note takes to fall 60 dB, in seconds, until a preset
/// sets another.
const RELEASE: f32 = 0.2;
/// How much of the octave above full key pressure adds, until a preset sets
/// another.
const OCTAVE: f32 = 0.5;

/// The synth's parameters, which its presets set.
#[derive(Debug, Clone)]
pub struct SynthParams {
    /// The level of a note at velocity 1.
    pub level: Float,
    /// How long a released note takes to fall 60 dB, in seconds.
    pub release: Float,
    /// How much of the octave above that full key pressure adds.
    pub octave: Float,
}

impl Params for SynthParams {
    fn declare(p: &mut Declarer) -> Self {
        SynthParams {
            level: p.add(FloatDecl::new("level", "Level", 0.0..=1.0, LEVEL)),
            release: p
                .add(FloatDecl::new("release", "Release", 0.01..=5.0, RELEASE).with_unit("s")),
            octave: p.add(FloatDecl::new("octave", "Octave", 0.0..=1.0, OCTAVE)),
        }
    }
}

/// The main-thread half of the plugin, which hands its parameters to each
/// processor.
#[derive(Debug)]
pub struct Synth {
    params: SynthParams,
}

impl Synth {
    /// Returns its parameters, for a test.
    pub fn params(&self) -> &SynthParams {
        &self.params
    }
}

impl Plugin for Synth {
    const INFO: PluginInfo = hapto_host::manifest_info! {
        midi_input: true,
        midi_output: false,
    };

    /// Each a file in the form that a save of the user's preset writes, so
    /// an author who saves a sound and copies the file into `presets` makes
    /// one. The synth has no page, so these were written by hand, and a test
    /// checks that a save of each writes the same file.
    const PRESETS: Presets = Presets::new(&[
        Preset::new("Init", include_str!("../presets/init.json")),
        Preset::new("Warm pad", include_str!("../presets/warm-pad.json")).with_category("Pad"),
        Preset::new("Pluck", include_str!("../presets/pluck.json")).with_category("Pluck"),
    ])
    .with_program_change();

    type Params = SynthParams;

    type Processor = SynthProcessor;

    fn new(params: SynthParams, _parts: Parts) -> Self {
        Synth { params }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> SynthProcessor {
        let sample_rate = setup.sample_rate as f32;
        SynthProcessor {
            params: self.params.clone(),
            voices: Poly::new(VOICES, || Sine::new(sample_rate)),
        }
    }
}

/// The audio-thread half, which plays the voices from the block's MIDI.
#[derive(Debug)]
pub struct SynthProcessor {
    params: SynthParams,
    voices: Poly<Sine>,
}

impl Processor for SynthProcessor {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        let level = self.params.level.get();
        let release = self.params.release.get();
        let octave = self.params.octave.get();
        for voice in self.voices.voices_mut() {
            voice.set(level, release, octave);
        }
        // Sleeps once every voice is silent.
        self.voices.play(block.audio, block.midi)
    }

    fn reset(&mut self) {
        // A note or pedal held when the host stopped processing doesn't
        // sound on when it starts again.
        self.voices.reset();
    }
}

/// One voice, a sine that fades out once nothing holds its note, with the
/// octave above added by key pressure.
#[derive(Debug)]
pub struct Sine {
    sample_rate: f32,
    /// The level of a note at velocity 1.
    peak: f32,
    /// What the level is multiplied by each frame after the release.
    fade: f32,
    /// How much of the octave above full pressure adds.
    octave: f32,
    phase: f32,
    level: f32,
    released: bool,
}

impl Sine {
    fn new(sample_rate: f32) -> Self {
        let mut sine = Sine {
            sample_rate,
            peak: 0.0,
            fade: 0.0,
            octave: 0.0,
            phase: 0.0,
            level: 0.0,
            released: true,
        };
        sine.set(LEVEL, RELEASE, OCTAVE);
        sine
    }

    /// Sets the parameters' values: the level at velocity 1, the release in
    /// seconds and the octave's share.
    fn set(&mut self, peak: f32, release: f32, octave: f32) {
        self.peak = peak;
        self.fade = (SILENT.ln() / (release * self.sample_rate)).exp();
        self.octave = octave;
    }
}

impl Voice for Sine {
    fn start(&mut self, note: &NoteOn) {
        self.phase = 0.0;
        self.level = self.peak * note.velocity;
        self.released = false;
    }

    fn release(&mut self, _note: &NoteOff) {
        self.released = true;
    }

    fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_>) {
        let step = expression.pitch.hz() / self.sample_rate;
        let octave = self.octave * expression.pressure;
        for frame in out.frames_mut() {
            let angle = self.phase * TAU;
            // Into both channels, at the note's pan.
            frame.add((angle.sin() + octave * (2.0 * angle).sin()) * self.level);
            self.phase = (self.phase + step).fract();
            if self.released {
                self.level *= self.fade;
                // Silent from the frame where it fades out, so the sound
                // doesn't depend on the block size.
                if self.level < SILENT * self.peak {
                    self.level = 0.0;
                }
            }
        }
    }

    fn is_done(&self) -> bool {
        self.released && self.level == 0.0
    }
}

#[cfg(test)]
mod tests {
    use hapto_host::AudioBuf;
    use hapto_host::layout::StereoOut;
    use hapto_host::midi::{Centred, Expression, Key, NoteOn, Voice, VoiceAudio};

    use super::Sine;

    #[test]
    fn a_released_sine_fades_until_it_is_done() {
        let mut sine = Sine::new(48_000.0);
        let note = NoteOn::new(Key::A4, 1.0);
        let at_rest = Expression::at(Key::A4);
        let mut buffer = AudioBuf::<StereoOut>::new(4_800);
        let mut render = |sine: &mut Sine| {
            sine.render(
                &at_rest,
                &mut VoiceAudio::new(buffer.audio(), Centred::CENTRE),
            );
        };

        sine.start(&note);
        render(&mut sine);
        assert!(!sine.is_done());

        sine.release(&note.off(0.5));
        render(&mut sine);
        assert!(!sine.is_done(), "0.1 s after the release");
        render(&mut sine);
        render(&mut sine);
        assert!(sine.is_done(), "0.3 s after the release");
    }
}
