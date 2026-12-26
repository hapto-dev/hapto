//! What the engine does with a host's song.

use super::{LoopPoints, TimeSignature, Transport};

#[cfg(any(feature = "vst3", feature = "standalone", hapto_au))]
pub(crate) mod follower;

/// A song in 4/4 at 120 beats per minute, half a beat before its third
/// bar.
pub(crate) fn song() -> Transport {
    Transport {
        playing: Some(true),
        recording: Some(false),
        looping: Some(true),
        tempo: Some(120.0),
        time_signature: Some(TimeSignature {
            numerator: 4,
            denominator: 4,
        }),
        position_beats: Some(7.5),
        position_samples: Some(180_000),
        bar_start: Some(4.0),
        loop_points: Some(LoopPoints {
            start: 0.0,
            end: 16.0,
        }),
    }
}

#[test]
fn a_value_that_no_processor_can_use_is_as_if_the_host_did_not_say() {
    assert_eq!(song().checked(), song());
    assert_eq!(Transport::default().checked(), Transport::default());
    for tempo in [0.0, -120.0, f64::NAN, f64::INFINITY] {
        let checked = Transport {
            tempo: Some(tempo),
            ..song()
        }
        .checked();
        assert_eq!(checked.tempo, None, "{tempo}");
    }
    for (numerator, denominator) in [(0, 4), (4, 0)] {
        let checked = Transport {
            time_signature: Some(TimeSignature {
                numerator,
                denominator,
            }),
            ..song()
        }
        .checked();
        assert_eq!(checked.time_signature, None, "{numerator}/{denominator}");
    }
    for beats in [f64::NAN, f64::NEG_INFINITY] {
        let checked = Transport {
            position_beats: Some(beats),
            bar_start: Some(beats),
            ..song()
        }
        .checked();
        assert_eq!((checked.position_beats, checked.bar_start), (None, None));
    }
    let loops = [
        (4.0, 4.0),
        (8.0, 4.0),
        (f64::NAN, 4.0),
        (0.0, f64::INFINITY),
    ];
    for (start, end) in loops {
        let checked = Transport {
            loop_points: Some(LoopPoints { start, end }),
            ..song()
        }
        .checked();
        assert_eq!(checked.loop_points, None, "{start} to {end}");
    }
    // The bar at a position never starts after it, but one of the two may be
    // rounded.
    for (start, expected) in [
        (11.5, None),
        (7.51, None),
        (7.500_1, Some(7.500_1)),
        (7.5, Some(7.5)),
    ] {
        let checked = Transport {
            bar_start: Some(start),
            ..song()
        }
        .checked();
        assert_eq!(checked.bar_start, expected, "{start}");
    }
    let no_position = Transport {
        position_beats: None,
        ..song()
    };
    assert_eq!(no_position.checked().bar_start, Some(4.0));
    // A count-in is before the song's start.
    let count_in = Transport {
        position_beats: Some(-2.0),
        position_samples: Some(-48_000),
        bar_start: Some(-4.0),
        ..song()
    };
    assert_eq!(count_in.checked(), count_in);
}

#[test]
fn the_song_goes_on_with_the_frames_and_into_its_next_bar() {
    // Half a second at 120 beats per minute is one beat.
    let later = song().after(24_000, 48_000.0);
    let expected = Transport {
        position_beats: Some(8.5),
        position_samples: Some(204_000),
        bar_start: Some(8.0),
        ..song()
    };
    assert_eq!(later, expected);
    assert_eq!(song().after(0, 48_000.0), song());

    // A bar of 6/8 is three beats, and two of them pass here.
    let six_eight = Transport {
        time_signature: Some(TimeSignature {
            numerator: 6,
            denominator: 8,
        }),
        position_beats: Some(3.0),
        bar_start: Some(3.0),
        ..song()
    };
    let later = six_eight.after(24_000 * 7, 48_000.0);
    assert_eq!(later.position_beats, Some(10.0));
    assert_eq!(later.bar_start, Some(9.0));
}

#[test]
fn a_stopped_song_stands_still_and_one_that_does_not_say_goes_on() {
    let stopped = Transport {
        playing: Some(false),
        ..song()
    };
    assert_eq!(stopped.after(24_000, 48_000.0), stopped);
    let unsaid = Transport {
        playing: None,
        ..song()
    };
    assert_eq!(
        unsaid.after(24_000, 48_000.0).position_beats,
        Some(8.5),
        "a host that sends a place alone"
    );
}

#[test]
fn a_place_that_cannot_be_worked_out_later_is_not_known_there() {
    let no_tempo = Transport {
        tempo: None,
        ..song()
    };
    let later = no_tempo.after(24_000, 48_000.0);
    assert_eq!((later.position_beats, later.bar_start), (None, None));
    assert_eq!(later.position_samples, Some(204_000));

    let no_signature = Transport {
        time_signature: None,
        ..song()
    };
    let later = no_signature.after(24_000, 48_000.0);
    assert_eq!((later.position_beats, later.bar_start), (Some(8.5), None));
}

#[test]
fn a_song_goes_from_its_loop_s_end_to_the_loop_s_start() {
    // From beat 7.5 to a loop's end at beat 8, whose start is at beat 2.
    let looping = Transport {
        loop_points: Some(LoopPoints {
            start: 2.0,
            end: 8.0,
        }),
        ..song()
    };
    let at = |transport: Transport, frames| {
        let later = transport.after(frames, 48_000.0);
        (
            later.position_beats,
            later.position_samples,
            later.bar_start,
        )
    };
    // A beat is 24,000 frames.
    assert_eq!(
        at(looping, 11_999),
        (Some(7.5 + 11_999.0 / 24_000.0), Some(191_999), Some(4.0)),
        "a frame before the end"
    );
    assert_eq!(at(looping, 12_000), (Some(2.0), Some(48_000), Some(0.0)));
    assert_eq!(at(looping, 24_000), (Some(2.5), Some(60_000), Some(0.0)));
    let twice = 12_000 + 24_000 * 6 * 2 + 6_000;
    assert_eq!(at(looping, twice), (Some(2.25), Some(54_000), Some(0.0)));

    for unsaid in [Some(false), None] {
        let off = Transport {
            looping: unsaid,
            ..looping
        };
        let on = (Some(8.5), Some(204_000), Some(8.0));
        assert_eq!(at(off, 24_000), on, "{unsaid:?}");
    }
    // Played from after the loop, a song goes straight on.
    let past = Transport {
        position_beats: Some(8.0),
        bar_start: Some(8.0),
        ..looping
    };
    assert_eq!(at(past, 24_000), (Some(9.0), Some(204_000), Some(8.0)));
}

#[test]
fn a_song_s_samples_follow_its_beats_around_a_loop_that_is_no_whole_frames() {
    // A beat is 26,181.8 frames, and the loop is one beat long.
    let looping = Transport {
        tempo: Some(110.0),
        position_beats: Some(0.0),
        position_samples: Some(0),
        bar_start: Some(0.0),
        loop_points: Some(LoopPoints {
            start: 0.0,
            end: 1.0,
        }),
        ..song()
    };
    for frames in (0..48_000 * 300).step_by(30_011) {
        let later = looping.after(frames, 48_000.0);
        let beats = later.position_beats.expect("a tempo and a place");
        let samples = later.position_samples.expect("a place in samples");
        let off = beats * 48_000.0 * 60.0 / 110.0 - samples as f64;
        assert!(
            off.abs() <= 0.51,
            "{frames}: {beats} beats, {samples} samples"
        );
    }
}

#[test]
fn a_place_on_a_bar_line_is_in_the_bar_that_starts_there() {
    for tempo in 40..=250_u32 {
        // Sixty-four bars of 4/4, and the frames of each that are whole.
        let start = Transport {
            tempo: Some(f64::from(tempo)),
            position_beats: Some(0.0),
            bar_start: Some(0.0),
            loop_points: None,
            ..song()
        };
        for bar in (1..64_u32).filter(|bar| (bar * 4 * 60 * 48_000).is_multiple_of(tempo)) {
            let frames = bar * 4 * 60 * 48_000 / tempo;
            let later = start.after(frames as usize, 48_000.0);
            let line = Some(f64::from(bar * 4));
            assert_eq!(
                (later.position_beats, later.bar_start),
                (line, line),
                "bar {bar} at {tempo}"
            );
        }
    }
}

#[test]
fn a_place_too_large_to_move_on_is_not_known_later() {
    let far = Transport {
        tempo: Some(f64::MAX),
        position_beats: Some(f64::MAX),
        bar_start: Some(f64::MIN),
        ..song()
    };
    let later = far.after(24_000, 48_000.0);
    assert_eq!((later.position_beats, later.bar_start), (None, None));
}
