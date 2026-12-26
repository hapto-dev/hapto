//! The delay played with no host through `Play`, whose song its echoes follow.

use hapto_example_delay::Delay;
use hapto_host::Transport;
use hapto_host::play::Play;

/// Plays an impulse and then silence, and returns the frames that its echoes
/// are at.
fn echoes(play: &mut Play<Delay>, frames: usize) -> Vec<usize> {
    let mut impulse = vec![0.0_f32; frames];
    impulse[0] = 1.0;
    let sound = play.render_through(&[&impulse, &impulse]);
    let [left, right] = sound.channels() else {
        panic!("two channels");
    };
    assert_eq!(left, right);
    // The impulse itself is at frame 0. The first echo is at 0.3 and each
    // later one 0.4 times as loud, so this hears two.
    (1..frames).filter(|&at| left[at] > 0.05).collect()
}

/// A song that plays at `tempo` beats per minute.
fn song(tempo: f64) -> Transport {
    let mut transport = Transport::default();
    transport.playing = Some(true);
    transport.tempo = Some(tempo);
    transport
}

#[test]
fn the_echoes_are_a_note_apart_at_the_host_s_tempo_and_follow_it() {
    let mut play = Play::<Delay>::new(48_000.0);
    play.set_transport(song(120.0));
    // An eighth note and a half is 0.375 s.
    assert_eq!(echoes(&mut play, 48_000), [18_000, 36_000]);

    // Half the tempo, once the delay has moved there and the old echoes have
    // gone.
    play.set_transport(song(60.0));
    play.render(48_000 * 20);
    assert_eq!(echoes(&mut play, 96_000), [36_000, 72_000]);
}

#[test]
fn a_small_change_of_tempo_makes_no_click() {
    // How sharply the delayed sine bends at most, which a click multiplies.
    let bend = |sound: &[f32]| {
        sound
            .windows(3)
            .map(|at| (at[2] - 2.0 * at[1] + at[0]).abs())
            .fold(0.0, f32::max)
    };
    let sine: Vec<f32> = (0..96_000)
        .map(|frame| (frame as f32 * 1_000.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
        .collect();
    for tempo in [120.03, 121.0, 118.7] {
        let mut play = Play::<Delay>::new(48_000.0);
        play.set_transport(song(120.0));
        play.render_through(&[&sine, &sine]);
        let steady = play.render_through(&[&sine, &sine]);
        play.set_transport(song(tempo));
        let changed = play.render_through(&[&sine, &sine]);
        let (steady, changed) = (bend(&steady.channels()[0]), bend(&changed.channels()[0]));
        assert!(changed < steady * 1.5, "{tempo}: {steady} and {changed}");
    }
}

#[test]
fn each_side_has_its_own_echoes_as_loud_as_mix_and_feedback_say() {
    let mut play = Play::<Delay>::new(48_000.0);
    let params = play.app().params();
    for id in ["feedback", "mix"] {
        let id = params.id(id).expect("declared");
        let half = params.decl(id).kind.normalize(50.0);
        params.audio().host_write(id, half);
    }
    // An impulse at frame 0 on the left, and at frame 100 on the right.
    let (mut left, mut right) = (vec![0.0_f32; 48_000], vec![0.0_f32; 48_000]);
    left[0] = 1.0;
    right[100] = 1.0;
    let sound = play.render_through(&[&left, &right]);
    // The time is 350 ms, or 16,800 frames.
    for (channel, start) in sound.channels().iter().zip([0, 100]) {
        let heard: Vec<_> = (0..)
            .zip(channel.iter().copied())
            .filter(|(_, sample)| *sample != 0.0)
            .collect();
        let expected = [(start, 0.5), (start + 16_800, 0.5), (start + 33_600, 0.25)];
        assert_eq!(heard, expected);
    }
}

#[test]
fn without_a_tempo_the_echoes_are_as_far_apart_as_the_time_says() {
    let mut play = Play::<Delay>::new(48_000.0);
    // 350 ms, and no song.
    assert_eq!(echoes(&mut play, 48_000), [16_800, 33_600]);
}

#[test]
fn a_note_longer_than_the_line_is_shortened_to_it() {
    let mut play = Play::<Delay>::new(1_000.0);
    // An eighth note and a half would be 45 s.
    play.set_transport(song(1.0));
    assert_eq!(echoes(&mut play, 9_000), [4_000, 8_000]);
}
