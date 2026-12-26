//! The delay in a VST3 host: each note that Sync can be on, at the tempo that
//! the host sends, and how long its echoes ring.

#![cfg(feature = "vst3")]

use hapto_example_delay::Delay;
use hapto_host::Transport;
use hapto_host::vst3::{Refused, TestHost};
use hapto_params::host_id;

/// The length of a block, which is the whole of what a test hears.
const FRAMES: usize = 48_000;

/// Returns the frame of the first echo of an impulse at frame 0, with Sync at
/// its choice `sync`, in a host whose song plays at 240 beats per minute.
fn first_echo(sync: u32) -> Result<Option<usize>, Refused> {
    let mut host = TestHost::<Delay>::new();
    host.setup(48_000.0, FRAMES)?;
    host.activate()?;
    host.start()?;
    let mut transport = Transport::default();
    transport.tempo = Some(240.0);
    host.set_transport(transport);
    let id = host_id("sync");
    let sync = host.normalize(id, f64::from(sync));
    let (mut left, mut right) = (vec![0.0_f32; FRAMES], vec![0.0_f32; FRAMES]);
    left[0] = 1.0;
    host.process_in_place(&mut [&mut left, &mut right], FRAMES, &[(id, sync)])?;
    Ok((1..FRAMES).find(|&at| left[at] > 0.1))
}

#[test]
fn each_note_is_its_own_time_and_off_is_the_time_that_is_set() -> Result<(), Refused> {
    // Off, which is 350 ms, then 1/2, 1/4, 1/8 dotted, 1/8, 1/8 triplet and
    // 1/16. A beat is 12,000 frames.
    let expected = [16_800, 24_000, 12_000, 9_000, 6_000, 4_000, 3_000];
    for (sync, at) in (0..).zip(expected) {
        assert_eq!(first_echo(sync)?, Some(at), "choice {sync}");
    }
    Ok(())
}

#[test]
fn the_tail_lasts_until_the_echoes_fell_60_db() {
    let host = TestHost::<Delay>::new();
    let feedback = host_id("feedback");
    let tail = |percent: f64| {
        let value = host.normalize(feedback, percent);
        assert_eq!(host.set_normalized(feedback, value), Ok(()));
        host.tick();
        host.tail()
    };
    // Four seconds for the first echo alone, and at 10 % three more echoes.
    assert_eq!(tail(0.0), 192_000);
    assert_eq!(tail(10.0), 768_000);
}

#[test]
fn the_tail_is_as_long_in_seconds_at_another_sample_rate() -> Result<(), Refused> {
    let host = TestHost::<Delay>::new();
    host.setup(96_000.0, FRAMES)?;
    host.activate()?;
    let feedback = host_id("feedback");
    host.set_normalized(feedback, 0.0)?;
    host.tick();
    assert_eq!(host.tail(), 384_000);
    Ok(())
}

#[test]
fn an_echo_that_was_to_come_as_the_host_stopped_is_gone_when_it_starts_again() -> Result<(), Refused>
{
    let mut host = TestHost::<Delay>::new();
    host.setup(48_000.0, FRAMES)?;
    host.activate()?;
    host.start()?;
    let (mut left, mut right) = (vec![0.5_f32; 480], vec![0.5_f32; 480]);
    host.process_in_place(&mut [&mut left, &mut right], 480, &[])?;
    host.stop()?;
    host.start()?;
    let (mut left, mut right) = (vec![0.0_f32; FRAMES], vec![0.0_f32; FRAMES]);
    host.process_in_place(&mut [&mut left, &mut right], FRAMES, &[])?;
    assert!(left.iter().chain(&right).all(|sample| *sample == 0.0));
    Ok(())
}

#[test]
fn a_time_that_changed_while_the_host_was_stopped_is_there_at_once() -> Result<(), Refused> {
    let mut host = TestHost::<Delay>::new();
    host.setup(48_000.0, FRAMES)?;
    host.activate()?;
    host.start()?;
    let (sync, time) = (host_id("sync"), host_id("time"));
    let set = |host: &TestHost<Delay>, id, value| {
        assert_eq!(host.set_normalized(id, host.normalize(id, value)), Ok(()));
    };
    set(&host, sync, 0.0);
    set(&host, time, 1_000.0);
    let (mut left, mut right) = (vec![0.0_f32; 480], vec![0.0_f32; 480]);
    host.process_in_place(&mut [&mut left, &mut right], 480, &[])?;
    host.stop()?;
    set(&host, time, 20.0);
    host.start()?;
    let (mut left, mut right) = (vec![0.0_f32; FRAMES], vec![0.0_f32; FRAMES]);
    left[0] = 1.0;
    host.process_in_place(&mut [&mut left, &mut right], FRAMES, &[])?;
    assert_eq!((1..FRAMES).find(|&at| left[at] > 0.1), Some(960));
    Ok(())
}
