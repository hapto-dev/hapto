//! The host's song, which the component asks the host's callbacks for in each
//! render.

use std::ffi::c_void;

use objc2_audio_toolbox::HostCallbackInfo;

use super::{OK, TestHost};
use crate::transport::tests::follower::{Follower, heard};
use crate::transport::tests::song;
use crate::{LoopPoints, TimeSignature, Transport};

/// A host that has fed and initialized a [`Follower`].
fn following() -> TestHost<Follower> {
    let unit = TestHost::<Follower>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    unit
}

/// Renders 16 frames, and returns the song that the block had.
fn render(unit: &TestHost<Follower>) -> Transport {
    assert!(unit.render(16, 2).is_ok());
    let [heard] = heard()[..] else {
        panic!("one block");
    };
    heard
}

/// Callbacks that a host has set none of.
const NONE: HostCallbackInfo = HostCallbackInfo {
    hostUserData: std::ptr::null_mut(),
    beatAndTempoProc: None,
    musicalTimeLocationProc: None,
    transportStateProc: None,
    transportStateProc2: None,
};

/// The status of a callback that has no answer.
const REFUSED: i32 = -1;

unsafe extern "C-unwind" fn beat_and_tempo(_: *mut c_void, beat: *mut f64, tempo: *mut f64) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe {
        beat.write(5.5);
        tempo.write(90.0);
    }
    OK
}

/// As [`beat_and_tempo`], from a host that has no answer though it writes one.
unsafe extern "C-unwind" fn beat_and_tempo_refused(
    data: *mut c_void,
    beat: *mut f64,
    tempo: *mut f64,
) -> i32 {
    // SAFETY: this function's contract, which is the same.
    unsafe { beat_and_tempo(data, beat, tempo) };
    REFUSED
}

/// Answers that the song has a tempo, and leaves its place unwritten.
unsafe extern "C-unwind" fn tempo_alone(_: *mut c_void, _: *mut f64, tempo: *mut f64) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe { tempo.write(90.0) };
    OK
}

/// Answers where the song is, and leaves its tempo unwritten.
unsafe extern "C-unwind" fn beat_alone(_: *mut c_void, beat: *mut f64, _: *mut f64) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe { beat.write(5.5) };
    OK
}

unsafe extern "C-unwind" fn musical_time(
    _: *mut c_void,
    to_next_beat: *mut u32,
    numerator: *mut f32,
    denominator: *mut u32,
    bar_start: *mut f64,
) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe {
        to_next_beat.write(100);
        // A float that a host worked out, a little off a whole number.
        numerator.write(5.999_9);
        denominator.write(8);
        bar_start.write(3.0);
    }
    OK
}

/// Answers with the time signature, and leaves the bar's start unwritten.
unsafe extern "C-unwind" fn signature_alone(
    _: *mut c_void,
    _: *mut u32,
    numerator: *mut f32,
    denominator: *mut u32,
    _: *mut f64,
) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe {
        numerator.write(6.0);
        denominator.write(8);
    }
    OK
}

unsafe extern "C-unwind" fn musical_time_refused(
    _: *mut c_void,
    _: *mut u32,
    _: *mut f32,
    _: *mut u32,
    _: *mut f64,
) -> i32 {
    REFUSED
}

/// The older callback for the transport, whose song is stopped, and which
/// doesn't say whether the host records.
unsafe extern "C-unwind" fn stopped(
    _: *mut c_void,
    playing: *mut u8,
    changed: *mut u8,
    sample: *mut f64,
    looping: *mut u8,
    start: *mut f64,
    end: *mut f64,
) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe {
        playing.write(0);
        changed.write(0);
        // A place in a host whose song plays at another rate than the plugin.
        sample.write(95_999.6);
        looping.write(0);
        start.write(0.0);
        end.write(12.0);
    }
    OK
}

/// The older callback, which answers only that the song plays, as any byte but
/// 0 says.
unsafe extern "C-unwind" fn plays_alone(
    _: *mut c_void,
    playing: *mut u8,
    _: *mut u8,
    _: *mut f64,
    _: *mut u8,
    _: *mut f64,
    _: *mut f64,
) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe { playing.write(255) };
    OK
}

/// The newer callback for the transport, whose song records and loops.
unsafe extern "C-unwind" fn records(
    _: *mut c_void,
    playing: *mut u8,
    recording: *mut u8,
    changed: *mut u8,
    sample: *mut f64,
    looping: *mut u8,
    start: *mut f64,
    end: *mut f64,
) -> i32 {
    // SAFETY: the component passes a place for each value.
    unsafe {
        playing.write(1);
        recording.write(1);
        changed.write(1);
        // A count-in before the song's start.
        sample.write(-480.0);
        looping.write(1);
        start.write(4.0);
        end.write(8.0);
    }
    OK
}

/// As [`records`], from a host that has no answer though it writes one.
unsafe extern "C-unwind" fn records_refused(
    data: *mut c_void,
    playing: *mut u8,
    recording: *mut u8,
    changed: *mut u8,
    sample: *mut f64,
    looping: *mut u8,
    start: *mut f64,
    end: *mut f64,
) -> i32 {
    // SAFETY: this function's contract, which is the same.
    unsafe {
        records(
            data, playing, recording, changed, sample, looping, start, end,
        )
    };
    REFUSED
}

/// What [`stopped`] says.
fn older() -> Transport {
    Transport {
        playing: Some(false),
        looping: Some(false),
        position_samples: Some(96_000),
        loop_points: Some(LoopPoints {
            start: 0.0,
            end: 12.0,
        }),
        ..Transport::default()
    }
}

/// What [`records`] says.
fn newer() -> Transport {
    Transport {
        playing: Some(true),
        recording: Some(true),
        looping: Some(true),
        position_samples: Some(-480),
        loop_points: Some(LoopPoints {
            start: 4.0,
            end: 8.0,
        }),
        ..Transport::default()
    }
}

#[test]
fn each_callback_gives_its_part_of_the_song_and_a_missing_or_refusing_one_none() {
    let unit = following();
    assert_eq!(render(&unit), Transport::default(), "no callbacks were set");
    let song = Transport {
        tempo: Some(90.0),
        position_beats: Some(5.5),
        ..Transport::default()
    };
    let bar = Transport {
        time_signature: Some(TimeSignature {
            numerator: 6,
            denominator: 8,
        }),
        bar_start: Some(3.0),
        ..Transport::default()
    };
    let cases = [
        ("none of them", NONE, Transport::default()),
        (
            "the beat and the tempo",
            HostCallbackInfo {
                beatAndTempoProc: Some(beat_and_tempo),
                ..NONE
            },
            song,
        ),
        (
            "an answer with a refusal",
            HostCallbackInfo {
                beatAndTempoProc: Some(beat_and_tempo_refused),
                musicalTimeLocationProc: Some(musical_time_refused),
                transportStateProc2: Some(records_refused),
                ..NONE
            },
            Transport::default(),
        ),
        (
            "the bar",
            HostCallbackInfo {
                musicalTimeLocationProc: Some(musical_time),
                ..NONE
            },
            bar,
        ),
        (
            "the older transport",
            HostCallbackInfo {
                transportStateProc: Some(stopped),
                ..NONE
            },
            older(),
        ),
        (
            "the newer transport before the older",
            HostCallbackInfo {
                transportStateProc: Some(stopped),
                transportStateProc2: Some(records),
                ..NONE
            },
            newer(),
        ),
        (
            "the older transport when the newer refuses",
            HostCallbackInfo {
                transportStateProc: Some(stopped),
                transportStateProc2: Some(records_refused),
                ..NONE
            },
            older(),
        ),
    ];
    check(&unit, &cases);
}

/// Checks that a song arrives from each of `cases`' callbacks as it says.
fn check(unit: &TestHost<Follower>, cases: &[(&str, HostCallbackInfo, Transport)]) {
    for (which, callbacks, expected) in cases {
        assert_eq!(unit.set_host_callbacks(callbacks), Ok(()), "{which}");
        assert_eq!(render(unit), *expected, "{which}");
    }
}

#[test]
fn what_a_callback_leaves_unwritten_is_as_if_the_host_did_not_say() {
    let nothing = Transport::default();
    let signature = TimeSignature {
        numerator: 6,
        denominator: 8,
    };
    let cases = [
        (
            "a tempo alone",
            HostCallbackInfo {
                beatAndTempoProc: Some(tempo_alone),
                ..NONE
            },
            Transport {
                tempo: Some(90.0),
                ..nothing
            },
        ),
        (
            "a place alone",
            HostCallbackInfo {
                beatAndTempoProc: Some(beat_alone),
                ..NONE
            },
            Transport {
                position_beats: Some(5.5),
                ..nothing
            },
        ),
        (
            "the time signature alone",
            HostCallbackInfo {
                musicalTimeLocationProc: Some(signature_alone),
                ..NONE
            },
            Transport {
                time_signature: Some(signature),
                ..nothing
            },
        ),
        (
            "nothing of what the newer wrote before it refused",
            HostCallbackInfo {
                transportStateProc: Some(plays_alone),
                transportStateProc2: Some(records_refused),
                ..NONE
            },
            Transport {
                playing: Some(true),
                looping: Some(false),
                ..nothing
            },
        ),
    ];
    check(&following(), &cases);
}

#[test]
fn the_test_host_s_song_arrives_as_it_was_set_and_stands_still() {
    let unit = following();
    assert_eq!(unit.set_transport(song()), Ok(()));
    assert_eq!([render(&unit), render(&unit)], [song(); 2]);

    // A host with only the older callback.
    let song = Transport {
        recording: None,
        ..song()
    };
    assert_eq!(unit.set_transport(song), Ok(()));
    assert_eq!(render(&unit), song);
}

#[test]
fn a_song_that_the_host_set_before_the_component_starts_is_read_once_it_renders() {
    let unit = TestHost::<Follower>::new();
    assert_eq!(unit.set_transport(song()), Ok(()));
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(render(&unit), song());
}
