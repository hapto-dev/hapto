//! The example delay: an echo that keeps time with the host's song.
//!
//! It shows a processor that reads the host's tempo from its block's
//! [`Transport`]:
//!
//! - With Sync on a note, the echoes are that note apart at the host's tempo,
//!   and follow the tempo as it changes.
//! - A host may send no tempo, and the standalone app has none, so without one
//!   the echoes are as far apart as the time parameter says, as they are with
//!   Sync off.
//!
//! Its `cdylib` is a VST3 module through Hapto's exporter (the `vst3`
//! feature) and, on macOS, an Audio Unit (the `au` feature), both on by
//! default.

#[cfg(feature = "vst3")]
hapto_host::export_vst3!(Delay);
#[cfg(feature = "au")]
hapto_host::export_au!(Delay);

use hapto_host::layout::Stereo;
use hapto_host::{
    Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Smoother, Status, Tail, Transport,
};
use hapto_params::{Choice, Choices, Float, Params};

/// The longest that the echoes can be apart, in seconds: a half note at 30
/// beats per minute. A longer one is shortened to this.
const LONGEST: f32 = 4.0;
/// How long the delay takes to follow a new time, in seconds. The echoes
/// change pitch meanwhile, as a tape's do, in place of clicking.
const GLIDE: f32 = 0.1;

/// What note the echoes are apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choices)]
pub enum Note {
    /// None, so the time parameter says how far apart they are.
    #[choice("Off")]
    Off,
    /// A half note.
    #[choice("1/2")]
    Half,
    /// A quarter note.
    #[choice("1/4")]
    Quarter,
    /// An eighth note and a half.
    #[choice("1/8 dotted")]
    DottedEighth,
    /// An eighth note.
    #[choice("1/8")]
    Eighth,
    /// A third of a quarter note.
    #[choice("1/8 triplet")]
    TripletEighth,
    /// A sixteenth note.
    #[choice("1/16")]
    Sixteenth,
}

impl Note {
    /// Returns the note's length in beats, which are quarter notes, or `None`
    /// for [`Off`](Self::Off).
    fn beats(self) -> Option<f64> {
        match self {
            Note::Off => None,
            Note::Half => Some(2.0),
            Note::Quarter => Some(1.0),
            Note::DottedEighth => Some(0.75),
            Note::Eighth => Some(0.5),
            Note::TripletEighth => Some(1.0 / 3.0),
            Note::Sixteenth => Some(0.25),
        }
    }
}

/// The parameters, in the order that hosts list them.
#[derive(Debug, Clone, Params)]
pub struct DelayParams {
    /// The note that the echoes are apart.
    #[param("sync", "Sync", Note::DottedEighth)]
    sync: Choice<Note>,
    /// How far apart the echoes are without a note or without a tempo.
    #[param("time", "Time", 1.0..=2_000.0, 350.0, skew_centre = 300.0, unit = "ms")]
    time: Float,
    /// How loud each echo is beside the one before it.
    #[param("feedback", "Feedback", 0.0..=90.0, 40.0, unit = "%")]
    feedback: Float,
    /// How much of the output is echoes.
    #[param("mix", "Mix", 0.0..=100.0, 30.0, unit = "%")]
    mix: Float,
}

impl DelayParams {
    /// Returns how far apart the echoes are, in seconds, in the host's song at
    /// `transport`.
    fn seconds(&self, transport: &Transport) -> f32 {
        let seconds = match (self.sync.get().beats(), transport.tempo) {
            (Some(beats), Some(tempo)) => (beats * 60.0 / tempo) as f32,
            // Sync is off, or the host sends no tempo.
            _ => self.time.get() / 1_000.0,
        };
        seconds.min(LONGEST)
    }
}

/// The plugin, on the main thread.
#[derive(Debug)]
pub struct Delay {
    params: DelayParams,
    sample_rate: f64,
}

impl Plugin for Delay {
    const INFO: PluginInfo = hapto_host::manifest_info! {
        midi_input: false,
        midi_output: false,
    };

    type Params = DelayParams;

    type Processor = DelayProcessor;

    fn new(params: DelayParams, _parts: Parts) -> Self {
        Delay {
            params,
            sample_rate: 48_000.0,
        }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> DelayProcessor {
        self.sample_rate = setup.sample_rate;
        DelayProcessor::new(self.params.clone(), setup.sample_rate)
    }

    /// Returns how long the echoes take to fall 60 dB when they are as far
    /// apart as they can be. The tempo is known on the audio thread alone, and
    /// a tail that is too long cuts off no echo.
    fn tail(&self) -> Tail {
        let feedback = f64::from(self.params.feedback.get()) / 100.0;
        // The first echo is at full level, and each later one is `feedback`
        // as loud. A feedback of 0 leaves the first alone.
        let echoes = 1.0 + 0.001_f64.ln() / feedback.ln();
        Tail::Frames((echoes * f64::from(LONGEST) * self.sample_rate) as u32)
    }
}

/// The audio-thread half, which keeps what it played and plays it again.
#[derive(Debug)]
pub struct DelayProcessor {
    params: DelayParams,
    sample_rate: f32,
    /// What the delay plays again, each frame at its place in a circle.
    line: Vec<[f32; 2]>,
    /// The place of the next frame in `line`.
    next: usize,
    /// How far apart the echoes are, in frames.
    delay: Smoother,
    feedback: Smoother,
    mix: Smoother,
}

impl DelayProcessor {
    fn new(params: DelayParams, sample_rate: f64) -> Self {
        // One frame more than the longest delay, which a read between two
        // frames needs.
        let frames = (f64::from(LONGEST) * sample_rate).ceil() as usize + 2;
        DelayProcessor {
            params,
            sample_rate: sample_rate as f32,
            line: vec![[0.0; 2]; frames],
            next: 0,
            delay: Smoother::linear(GLIDE, sample_rate),
            feedback: Smoother::linear(0.02, sample_rate),
            mix: Smoother::linear(0.02, sample_rate),
        }
    }

    /// Returns the frame that played `delay` frames ago, at least 1, read
    /// between two frames when `delay` isn't whole.
    fn echo(&self, delay: f32) -> [f32; 2] {
        let whole = delay as usize;
        let part = delay - whole as f32;
        let frames = self.line.len();
        let newer = self.line[(self.next + frames - whole) % frames];
        let older = self.line[(self.next + frames - whole - 1) % frames];
        std::array::from_fn(|side| newer[side] + (older[side] - newer[side]) * part)
    }
}

impl Processor for DelayProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        // Read in each block, because a song's tempo can change.
        let seconds = self.params.seconds(&block.transport);
        self.delay.set((seconds * self.sample_rate).max(1.0));
        self.feedback.set(self.params.feedback.get() / 100.0);
        self.mix.set(self.params.mix.get() / 100.0);
        for [left, right] in block.audio.frames_mut() {
            let delay = self.delay.step();
            let echo = self.echo(delay);
            let (feedback, mix) = (self.feedback.step(), self.mix.step());
            self.line[self.next] = [*left + echo[0] * feedback, *right + echo[1] * feedback];
            self.next = (self.next + 1) % self.line.len();
            *left += (echo[0] - *left) * mix;
            *right += (echo[1] - *right) * mix;
        }
        Status::Continue
    }

    fn reset(&mut self) {
        self.line.fill([0.0; 2]);
        // The tempo comes with the next block, and a new smoother jumps to the
        // first value that it's given.
        self.delay = Smoother::linear(GLIDE, f64::from(self.sample_rate));
        self.feedback.snap(self.params.feedback.get() / 100.0);
        self.mix.snap(self.params.mix.get() / 100.0);
    }
}
