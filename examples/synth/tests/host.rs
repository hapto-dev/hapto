//! The synth through the VST3 exporter, as a host drives it: what sounded
//! when the host stopped processing is gone when it starts again.

#![cfg(feature = "vst3")]

use hapto_example_synth::Synth;
use hapto_host::vst3::{BusEvent, Refused, TestHost};

const FRAMES: usize = 256;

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
