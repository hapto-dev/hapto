//! A Program Change in an offline render, which runs ahead of the tick that
//! loads the preset: the block returns once the preset has loaded, on a thread
//! of the render's own or on the main thread, and a render whose host runs no
//! tick waits for one Program Change alone. A real-time block never waits.

use std::thread;
use std::time::{Duration, Instant};

use super::super::{BusEvent, TestHost};
use super::presets::{Changed, gain};

/// Program 3, 2 on the wire, which is the preset at -12 dB.
const QUIET: BusEvent<'_> = BusEvent::Controller {
    offset: 0,
    channel: 0,
    controller: 130,
    value: 2,
    value2: 0,
};

fn playing() -> TestHost<Changed> {
    let host = TestHost::<Changed>::new();
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    host
}

/// Sends the Program Change in a block that `send` plays.
fn change<E: std::fmt::Debug>(
    send: impl FnOnce(&mut [&mut [f32]], &[BusEvent<'_>]) -> Result<(), E>,
) {
    let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    send(&mut [&mut left[..], &mut right[..]], &[QUIET]).expect("played");
}

#[test]
fn an_offline_block_returns_once_a_tick_has_loaded_its_program() {
    let host = playing();
    let mut audio = host.audio_side();
    audio.render_offline();
    thread::scope(|scope| {
        let render = scope.spawn(|| {
            change(|block, events| audio.process_events(block, 4, events, &[]));
        });
        // The first tick comes long after the block.
        loop {
            thread::sleep(Duration::from_millis(50));
            if render.is_finished() {
                break;
            }
            host.tick();
        }
    });
    assert_eq!(gain(&host), -12.0);
}

#[test]
fn an_offline_block_on_the_main_thread_loads_its_program_and_calls_no_host() {
    let mut host = playing();
    host.render_offline();
    let _ = host.calls();
    change(|block, events| host.process_events(block, 4, events, &[]));
    assert_eq!(gain(&host), -12.0, "with no tick of the host's");
    assert_eq!(host.calls(), [], "a host may hold a lock around the block");
    host.tick();
    assert!(!host.calls().is_empty(), "told at the next tick");
}

#[test]
fn an_offline_render_with_no_tick_waits_once() {
    let host = playing();
    let mut audio = host.audio_side();
    audio.render_offline();
    let waited = thread::scope(|scope| {
        let render = scope.spawn(|| {
            [(); 3].map(|()| {
                let start = Instant::now();
                change(|block, events| audio.process_events(block, 4, events, &[]));
                start.elapsed()
            })
        });
        render.join().expect("returned")
    });
    let [first, second, third] = waited;
    assert!(first >= Duration::from_secs(1), "{first:?}");
    assert!(second + third < Duration::from_millis(500), "{waited:?}");
}

#[test]
fn a_real_time_block_leaves_its_program_to_the_tick() {
    let mut host = playing();
    change(|block, events| host.process_events(block, 4, events, &[]));
    assert_eq!(gain(&host), 0.0);
    host.tick();
    assert_eq!(gain(&host), -12.0);
}
