//! The host's song, as VST3's process context gives it.

use ::vst3::Steinberg::Vst::IProcessContextRequirements_::Flags_::{
    kNeedBarPositionMusic, kNeedCycleMusic, kNeedProjectTimeMusic, kNeedTempo, kNeedTimeSignature,
    kNeedTransportState,
};
use ::vst3::Steinberg::Vst::ProcessContext;
use ::vst3::Steinberg::Vst::ProcessContext_::StatesAndFlags_::{
    kBarPositionValid, kCycleActive, kCycleValid, kPlaying, kProjectTimeMusicValid, kRecording,
    kTempoValid, kTimeSigValid,
};
use ::vst3::Steinberg::uint32;

use crate::{LoopPoints, TimeSignature, Transport};

/// What the exporter reads of a process context, for a host that fills in
/// only what its plugins ask for.
pub(super) const REQUIREMENTS: uint32 = (kNeedTransportState
    | kNeedTempo
    | kNeedTimeSignature
    | kNeedProjectTimeMusic
    | kNeedBarPositionMusic
    | kNeedCycleMusic) as uint32;

/// Returns what `context` says of the host's song.
///
/// Whether it plays, records and loops and its place in samples have no flag
/// that says whether they are valid, so they are always there. The place in
/// samples isn't optional in the SDK either.
pub(super) fn read(context: &ProcessContext) -> Transport {
    let state = context.state;
    let valid = |flag| state & flag as uint32 != 0;
    let signature = || {
        Some(TimeSignature {
            numerator: u32::try_from(context.timeSigNumerator).ok()?,
            denominator: u32::try_from(context.timeSigDenominator).ok()?,
        })
    };
    Transport {
        playing: Some(valid(kPlaying)),
        recording: Some(valid(kRecording)),
        looping: Some(valid(kCycleActive)),
        tempo: valid(kTempoValid).then_some(context.tempo),
        time_signature: valid(kTimeSigValid).then(signature).flatten(),
        position_beats: valid(kProjectTimeMusicValid).then_some(context.projectTimeMusic),
        position_samples: Some(context.projectTimeSamples),
        bar_start: valid(kBarPositionValid).then_some(context.barPositionMusic),
        loop_points: valid(kCycleValid).then_some(LoopPoints {
            start: context.cycleStartMusic,
            end: context.cycleEndMusic,
        }),
    }
}

/// Returns the process context of a host whose song is as `transport` says,
/// for the test host.
#[cfg(any(test, feature = "test-host"))]
pub(in crate::vst3) fn write(transport: &Transport) -> ProcessContext {
    // SAFETY: every field is a number or a struct of numbers, for which zero
    // is a value.
    let mut context: ProcessContext = unsafe { std::mem::zeroed() };
    let mut set = |flag, is| {
        if is {
            context.state |= flag as uint32;
        }
    };
    set(kPlaying, transport.playing == Some(true));
    set(kRecording, transport.recording == Some(true));
    set(kCycleActive, transport.looping == Some(true));
    set(kTempoValid, transport.tempo.is_some());
    set(kTimeSigValid, transport.time_signature.is_some());
    set(kProjectTimeMusicValid, transport.position_beats.is_some());
    set(kBarPositionValid, transport.bar_start.is_some());
    set(kCycleValid, transport.loop_points.is_some());
    context.tempo = transport.tempo.unwrap_or_default();
    if let Some(signature) = transport.time_signature {
        context.timeSigNumerator = signature.numerator.try_into().unwrap_or(i32::MAX);
        context.timeSigDenominator = signature.denominator.try_into().unwrap_or(i32::MAX);
    }
    context.projectTimeMusic = transport.position_beats.unwrap_or_default();
    context.projectTimeSamples = transport.position_samples.unwrap_or_default();
    context.barPositionMusic = transport.bar_start.unwrap_or_default();
    if let Some(points) = transport.loop_points {
        context.cycleStartMusic = points.start;
        context.cycleEndMusic = points.end;
    }
    context
}
