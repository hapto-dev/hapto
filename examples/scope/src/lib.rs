//! The example scope, which plays its audio through unchanged and whose page
//! draws the last 8,192 samples that played.
//!
//! The samples are a live value of 32 KiB, which is more than the calls that
//! take a value by value compile for. So the plugin makes the value from a
//! static with `LiveValue::from_ref`, its processor changes it in place with
//! `LiveWriter::write_with`, and the plugin and the page's side read it where
//! it is kept with `LiveValue::with`. None of the value goes through a
//! thread's stack. CI builds and tests the scope on each system, so a large
//! value goes through the VST3 exporter and the C interface in Hapto's own
//! tests, and through the dev host by hand.

// The stack lints that a crate from `cargo hapto init` turns on, so CI's
// Clippy fails if the scope stops passing them. The limits are in the
// workspace's `clippy.toml`.
#![warn(clippy::large_stack_arrays, clippy::large_stack_frames)]

#[cfg(feature = "vst3")]
hapto_host::export_vst3!(Scope);
#[cfg(feature = "au")]
hapto_host::export_au!(Scope);

use std::iter::zip;

use hapto_host::layout::Stereo;
use hapto_host::{
    Block, Editor, EditorParts, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Size, Status,
    ValueFields, Values,
};
use hapto_params::{LiveValue, LiveWriter};
use serde::{Serialize, Serializer};

/// How many samples a [`Trace`] holds.
pub const LENGTH: usize = 8192;

/// How many samples of a [`Trace`] each point that the page gets stands for.
pub const STEP: usize = 16;

/// The last 8,192 samples that played, each the mean of the left and the
/// right channel, the oldest first, which the page gets as 512 points.
///
/// Each point is the sample furthest from 0 among the 16 that it stands for.
/// A sample that isn't finite is kept as 0, because JSON has no NaN or
/// infinity.
#[derive(Debug, Clone, Copy, PartialEq, ts_rs::TS)]
#[ts(as = "Vec<f32>")]
pub struct Trace {
    samples: [f32; LENGTH],
}

/// Silence, which the trace rests at.
///
/// It is a static and not a constant, so that `&SILENT` is the address of
/// one value in static memory. Clippy's stack lints count a constant of an
/// array as a local of each function that names it.
static SILENT: Trace = Trace {
    samples: [0.0; LENGTH],
};

impl Trace {
    /// The samples, the oldest first.
    pub fn samples(&self) -> &[f32; LENGTH] {
        &self.samples
    }

    /// Moves the trace on by a block, whose channels are `left` and `right`.
    /// A block longer than the trace leaves its last [`LENGTH`] frames.
    fn push(&mut self, left: &[f32], right: &[f32]) {
        let frames = left.len().min(right.len());
        let fresh = frames.min(LENGTH);
        self.samples.copy_within(fresh.., 0);
        let (_, newest) = self.samples.split_at_mut(LENGTH - fresh);
        let skipped = frames - fresh;
        let block = zip(left.iter().skip(skipped), right.iter().skip(skipped));
        for (sample, (left, right)) in zip(newest, block) {
            let mean = 0.5 * (left + right);
            *sample = if mean.is_finite() { mean } else { 0.0 };
        }
    }
}

impl Serialize for Trace {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let furthest = |samples: &[f32]| {
            let louder = |kept: f32, sample: f32| {
                if sample.abs() > kept.abs() {
                    sample
                } else {
                    kept
                }
            };
            samples.iter().copied().fold(0.0, louder)
        };
        serializer.collect_seq(self.samples.chunks(STEP).map(furthest))
    }
}

/// The plugin, on the main thread.
#[derive(Debug)]
pub struct Scope {
    values: ScopeValues,
}

/// The values that the page shows, each keyed by its field's name.
#[derive(Debug, ValueFields)]
struct ScopeValues {
    /// The last samples that played, which the page draws.
    trace: LiveValue<Trace>,
}

impl Scope {
    /// Calls `read` with the trace that the plugin's last tick took, where it
    /// is kept, and returns what `read` returns.
    pub fn with_trace<R>(&self, read: impl FnOnce(&Trace) -> R) -> R {
        self.values.trace.with(read)
    }
}

impl Plugin for Scope {
    const INFO: PluginInfo = hapto_host::manifest_info! {
        midi_input: false,
        midi_output: false,
    };

    const VALUES: Values = Values::fields::<ScopeValues>();

    type Params = ();

    type Processor = ScopeProcessor;

    fn new((): (), parts: Parts) -> Self {
        // The trace is copied from static memory to the heap, and never
        // built on the stack.
        let trace = LiveValue::from_ref(&SILENT, parts.set());
        Scope {
            values: ScopeValues { trace },
        }
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> ScopeProcessor {
        ScopeProcessor {
            trace: self.values.trace.writer(),
        }
    }

    /// The page, which draws the trace as a line. Its source is `page/`, a
    /// Vite and React app, and `build.rs` embeds it.
    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        hapto_webview::page!(parts)
            .with_size(Size {
                width: 560,
                height: 260,
            })
            .values(&self.values)
            .into_editor()
    }
}

/// The audio thread's half, which leaves the audio as it is and writes the
/// trace in place once a block.
#[derive(Debug)]
pub struct ScopeProcessor {
    trace: LiveWriter<Trace>,
}

impl Processor for ScopeProcessor {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let [left, right] = block.audio.channels();
        self.trace.write_with(|trace| trace.push(left, right));
        Status::Continue
    }
}
