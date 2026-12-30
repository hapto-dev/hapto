//! The synth through the VST3 exporter, as a host drives it: what sounded
//! when the host stopped processing is gone when it starts again, and a
//! phrase of notes that the host names sounds as it does through `Play`.

#![cfg(feature = "vst3")]

use hapto_example_synth::Synth;
use hapto_host::midi::Key;
use hapto_host::play::Play;
use hapto_host::vst3::{BusEvent, Refused, TestHost};

const FRAMES: usize = 256;

/// An event at its frame of a phrase, made with its offset in its block.
type Timed = (usize, fn(i32) -> BusEvent<'static>);

/// A4 at full velocity, as a host's note-on.
const A4_ON: BusEvent<'static> = BusEvent::NoteOn {
    offset: 0,
    channel: 0,
    pitch: 69,
    velocity: 1.0,
    tuning: 0.0,
    id: 1,
};

const A4_OFF: BusEvent<'static> = BusEvent::NoteOff {
    offset: 0,
    channel: 0,
    pitch: 69,
    velocity: 0.5,
    id: 1,
};

fn started() -> Result<TestHost<Synth>, Refused> {
    let host = TestHost::<Synth>::new();
    host.setup(48_000.0, FRAMES)?;
    host.activate()?;
    host.start()?;
    Ok(host)
}

/// Plays a block of `events` and `queues` and returns its peak.
fn block(
    host: &mut TestHost<Synth>,
    events: &[BusEvent<'_>],
    queues: &[(u32, &[(i32, f64)])],
) -> Result<f32, Refused> {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    host.process_events(&mut [&mut left[..], &mut right[..]], FRAMES, events, queues)?;
    let peak = left
        .iter()
        .chain(&right)
        .fold(0.0, |peak, sample| sample.abs().max(peak));
    Ok(peak)
}

/// Stops processing and starts again, as a host does when its transport
/// stops.
fn stop_and_start(host: &TestHost<Synth>) -> Result<(), Refused> {
    host.stop()?;
    host.start()
}

#[test]
fn a_note_held_as_the_host_stops_is_silent_when_it_starts_again() -> Result<(), Refused> {
    let mut host = started()?;
    assert!(block(&mut host, &[A4_ON], &[])? > 0.1, "the note sounds");
    stop_and_start(&host)?;
    assert_eq!(block(&mut host, &[], &[])?, 0.0);
    Ok(())
}

#[test]
fn a_pedal_down_as_the_host_stops_is_up_when_it_starts_again() -> Result<(), Refused> {
    let mut host = started()?;
    let sustain = host.midi_mapping(0, 64).expect("the sustain pedal's proxy");
    let down: [(u32, &[(i32, f64)]); 1] = [(sustain, &[(0, 1.0)])];
    block(&mut host, &[A4_ON], &down)?;
    assert!(
        block(&mut host, &[A4_OFF], &[])? > 0.1,
        "the pedal holds it"
    );
    stop_and_start(&host)?;
    assert_eq!(block(&mut host, &[], &[])?, 0.0);
    // A note let go after the start fades, since no pedal holds it: its
    // release falls 60 dB in 0.2 s, under 40 blocks.
    block(&mut host, &[A4_ON], &[])?;
    block(&mut host, &[A4_OFF], &[])?;
    for _ in 0..40 {
        block(&mut host, &[], &[])?;
    }
    assert!(block(&mut host, &[], &[])? < 1e-3, "faded");
    Ok(())
}

#[test]
fn a_note_that_ends_as_the_pedal_goes_down_fades() -> Result<(), Refused> {
    let mut host = started()?;
    let sustain = host.midi_mapping(0, 64).expect("the sustain pedal's proxy");
    let down: [(u32, &[(i32, f64)]); 1] = [(sustain, &[(0, 1.0)])];
    assert!(block(&mut host, &[A4_ON], &[])? > 0.1, "the note sounds");
    // The pedal goes down for the next chord at the frame where A4 ends.
    block(&mut host, &[A4_OFF], &down)?;
    // Its release falls 60 dB in 0.2 s, under 40 blocks.
    for _ in 0..40 {
        block(&mut host, &[], &[])?;
    }
    assert!(block(&mut host, &[], &[])? < 1e-3, "faded");
    Ok(())
}

/// The synth's named phrase, as a VST3 host sends it and as `Play` sends it,
/// so `Play`'s notes, which it builds by hand, can't drift from the
/// exporter's: A4 at full velocity, tuned a whole step up at 50 ms, pressed
/// fully at 60 ms and released at 100 ms.
#[test]
fn a_named_phrase_sounds_the_same_through_vst3_and_through_play() -> Result<(), Refused> {
    const LENGTH: usize = 19_200;
    let phrase: [Timed; 4] = [
        (0, |offset| BusEvent::NoteOn {
            offset,
            channel: 0,
            pitch: 69,
            velocity: 1.0,
            tuning: 0.0,
            id: 0,
        }),
        // VST3's tuning expression, from 120 semitones down at 0 to 120 up
        // at 1.
        (2_400, |offset| BusEvent::Expression {
            offset,
            id: 0,
            kind: 2,
            value: (2.0 / 120.0 + 1.0) / 2.0,
        }),
        (2_880, |offset| BusEvent::Pressure {
            offset,
            channel: 0,
            pitch: 69,
            pressure: 1.0,
            id: 0,
        }),
        (4_800, |offset| BusEvent::NoteOff {
            offset,
            channel: 0,
            pitch: 69,
            velocity: 0.0,
            id: 0,
        }),
    ];
    let mut host = started()?;
    let mut vst3 = [Vec::new(), Vec::new()];
    for start in (0..LENGTH).step_by(FRAMES) {
        let events: Vec<BusEvent<'_>> = phrase
            .iter()
            .filter(|(frame, _)| (start..start + FRAMES).contains(frame))
            .map(|&(frame, event)| event(i32::try_from(frame - start).expect("in the block")))
            .collect();
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        host.process_events(&mut [&mut left[..], &mut right[..]], FRAMES, &events, &[])?;
        vst3[0].extend(left);
        vst3[1].extend(right);
    }

    let mut play = Play::<Synth>::new(48_000.0).with_blocks(&[FRAMES]);
    let note = play.note_on(0, Key::A4, 1.0);
    play.tuning(2_400, note, 2.0);
    play.pressure(2_880, note, 1.0);
    play.note_off(4_800, note);
    let sound = play.render(LENGTH);

    assert!(sound.peak(0..4_800) > 0.1, "the phrase sounds");
    let parts = |frame: &usize| {
        let mut channels = sound.channels().iter().zip(&vst3);
        channels.any(|(play, vst3)| play[*frame] != vst3[*frame])
    };
    assert_eq!(
        (0..LENGTH).find(parts),
        None,
        "the first frame where they part"
    );
    Ok(())
}
