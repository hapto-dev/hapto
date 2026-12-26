//! The host's song, which the VST3 exporter reads from each block's process
//! context.

use ::vst3::Steinberg::Vst::IProcessContextRequirements_::Flags_ as Needs;
use ::vst3::Steinberg::Vst::ProcessContext_::StatesAndFlags_ as Says;
use ::vst3::Steinberg::Vst::{IProcessContextRequirementsTrait, ProcessContext};
use ::vst3::Steinberg::uint32;

use super::super::TestHost;
use crate::transport::tests::follower::{Follower, heard};
use crate::transport::tests::song;
use crate::{LoopPoints, TimeSignature, Transport};

/// A host that plays a [`Follower`] at 48 kHz in blocks of up to 64 frames.
fn following() -> TestHost<Follower> {
    let host = TestHost::<Follower>::new();
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    host
}

/// Plays one block of 16 frames, and returns the song that it had.
fn play(host: &mut TestHost<Follower>) -> Transport {
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let mut channels = [&mut left[..], &mut right[..]];
    assert_eq!(host.process_in_place(&mut channels, 16, &[]), Ok(()));
    let [heard] = heard()[..] else {
        panic!("one block");
    };
    heard
}

/// A context of a host that fills in every number, and says with `state`
/// which of them hold.
fn context(state: uint32) -> ProcessContext {
    // SAFETY: every field is a number or a struct of numbers.
    let mut context: ProcessContext = unsafe { std::mem::zeroed() };
    context.state = state;
    context.projectTimeSamples = 96_000;
    context.projectTimeMusic = 5.5;
    context.barPositionMusic = 3.0;
    context.cycleStartMusic = 0.0;
    context.cycleEndMusic = 12.0;
    context.tempo = 90.0;
    context.timeSigNumerator = 6;
    context.timeSigDenominator = 8;
    context
}

#[test]
fn a_host_that_passes_no_context_says_nothing_of_a_song() {
    assert_eq!(play(&mut following()), Transport::default());
}

#[test]
fn each_part_of_the_song_arrives_only_when_its_flag_says_that_it_holds() {
    let mut host = following();
    let mut read = |state: uint32| {
        host.set_context(context(state));
        play(&mut host)
    };
    // These have no flag for whether they hold.
    let stopped = Transport {
        playing: Some(false),
        recording: Some(false),
        looping: Some(false),
        position_samples: Some(96_000),
        ..Transport::default()
    };
    assert_eq!(read(0), stopped);
    let cases = [
        (
            Says::kPlaying,
            Transport {
                playing: Some(true),
                ..stopped
            },
        ),
        (
            Says::kRecording,
            Transport {
                recording: Some(true),
                ..stopped
            },
        ),
        (
            Says::kCycleActive,
            Transport {
                looping: Some(true),
                ..stopped
            },
        ),
        (
            Says::kTempoValid,
            Transport {
                tempo: Some(90.0),
                ..stopped
            },
        ),
        (
            Says::kTimeSigValid,
            Transport {
                time_signature: Some(TimeSignature {
                    numerator: 6,
                    denominator: 8,
                }),
                ..stopped
            },
        ),
        (
            Says::kProjectTimeMusicValid,
            Transport {
                position_beats: Some(5.5),
                ..stopped
            },
        ),
        (
            Says::kBarPositionValid,
            Transport {
                bar_start: Some(3.0),
                ..stopped
            },
        ),
        (
            Says::kCycleValid,
            Transport {
                loop_points: Some(LoopPoints {
                    start: 0.0,
                    end: 12.0,
                }),
                ..stopped
            },
        ),
        // The parts that the exporter leaves out.
        (Says::kSystemTimeValid, stopped),
        (Says::kContTimeValid, stopped),
        (Says::kSmpteValid, stopped),
        (Says::kClockValid, stopped),
        (Says::kChordValid, stopped),
    ];
    for (flag, expected) in cases {
        assert_eq!(read(flag as uint32), expected, "{flag:#x}");
    }
}

#[test]
fn a_context_s_numbers_that_no_song_has_are_as_if_the_host_did_not_say() {
    let mut host = following();
    let mut broken = context((Says::kTempoValid | Says::kTimeSigValid) as uint32);
    broken.tempo = 0.0;
    broken.timeSigNumerator = -4;
    // A count-in before the song's start.
    broken.projectTimeSamples = -96_000;
    host.set_context(broken);
    let read = play(&mut host);
    assert_eq!((read.tempo, read.time_signature), (None, None));
    assert_eq!(read.position_samples, Some(-96_000));
}

#[test]
fn a_block_longer_than_the_setup_said_moves_the_song_on_at_the_host_s_rate() {
    let mut host = TestHost::<Follower>::new();
    assert_eq!(host.setup(96_000.0, 64), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    host.set_transport(Transport {
        playing: Some(true),
        tempo: Some(90.0),
        position_beats: Some(1.0),
        ..Transport::default()
    });
    let (mut left, mut right) = ([0.0_f32; 96], [0.0_f32; 96]);
    let mut channels = [&mut left[..], &mut right[..]];
    assert_eq!(host.process_in_place(&mut channels, 96, &[]), Ok(()));
    // At 96 kHz and 90 beats per minute, 64 frames are a thousandth of a
    // beat.
    let beats: Vec<_> = heard().iter().map(|at| at.position_beats).collect();
    assert_eq!(beats, [Some(1.0), Some(1.001)]);
}

#[test]
fn the_test_host_s_song_arrives_as_it_was_set_and_stands_still() {
    let mut host = following();
    host.set_transport(song());
    assert_eq!([play(&mut host), play(&mut host)], [song(); 2]);
}

#[test]
fn the_plugin_asks_for_each_part_of_the_context_that_the_exporter_reads() {
    let host = following();
    // SAFETY: the component is alive.
    let needs = unsafe { host.component().getProcessContextRequirements() };
    let expected = [
        Needs::kNeedTransportState,
        Needs::kNeedTempo,
        Needs::kNeedTimeSignature,
        Needs::kNeedProjectTimeMusic,
        Needs::kNeedBarPositionMusic,
        Needs::kNeedCycleMusic,
    ];
    let expected = expected.iter().fold(0, |all, flag| all | *flag as uint32);
    assert_eq!(needs, expected);
}

#[test]
fn an_audio_side_has_its_host_s_song_until_it_sets_its_own() {
    let mut host = following();
    host.set_transport(song());
    let mut side = host.audio_side();
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let mut channels = [&mut left[..], &mut right[..]];
    assert_eq!(side.process_in_place(&mut channels, 16, &[]), Ok(()));
    let slower = Transport {
        tempo: Some(60.0),
        ..song()
    };
    side.set_transport(slower);
    assert_eq!(side.process_in_place(&mut channels, 16, &[]), Ok(()));
    assert_eq!(heard(), [song(), slower]);
}
