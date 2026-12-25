//! What a block or another thread asks of the next tick: the tick that does
//! it ends the wait for it, and lets calls wait again after one gave up.

use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use ::vst3::Steinberg::Vst::IComponentTrait;
use ::vst3::Steinberg::kResultOk;

use super::super::request::Request;
use super::{Adder, Gain, Probe};
use crate::vst3::{BusEvent, TestHost};
use crate::{Parts, Plugin, PluginInfo, ProcessSetup};

thread_local! {
    static PANIC_IN_IDLE: Cell<bool> = const { Cell::new(false) };
}

/// A plugin that hears MIDI, and whose idle panics when a test asks for it.
struct Listening(Gain);

impl Plugin for Listening {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, _: Parts) -> Self {
        Listening(params)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.0.clone())
    }

    fn idle(&mut self) {
        assert!(!PANIC_IN_IDLE.get(), "an idle's bug");
    }
}

fn playing() -> TestHost<Listening> {
    let host = TestHost::<Listening>::new();
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    host
}

/// Plays a block with a Program Change.
fn change_program(host: &mut TestHost<Listening>) {
    let change = BusEvent::Controller {
        offset: 0,
        channel: 0,
        controller: 130,
        value: 2,
        value2: 0,
    };
    let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    host.process_events(&mut [&mut left[..], &mut right[..]], 4, &[change], &[])
        .expect("played");
}

/// Whether an offline render would wait for a tick now.
fn waits(host: &TestHost<Listening>) -> bool {
    let engine = host.component().engine().expect("initialized");
    engine.programs.requested.waits()
}

#[test]
fn a_tick_ends_the_wait_for_a_program_though_the_plugin_panics_in_it() {
    let mut host = playing();
    for panics in [false, true] {
        change_program(&mut host);
        assert!(waits(&host));
        PANIC_IN_IDLE.set(panics);
        host.tick();
        assert!(!waits(&host), "the tick's idle panicked: {panics}");
    }
    host.expect_faults(1);
}

#[test]
fn a_panic_in_the_tick_of_an_offline_block_stays_inside_the_block() {
    let mut host = playing();
    host.render_offline();
    PANIC_IN_IDLE.set(true);
    change_program(&mut host);
    assert!(!waits(&host));
    host.expect_faults(1);
}

#[test]
fn a_tick_ends_the_wait_for_an_activation_and_lets_calls_wait_again() {
    let host = TestHost::<Listening>::new();
    let component = host.interfaces().0.clone();
    thread::scope(|scope| {
        // SAFETY: `component` holds a reference, and the call passes no
        // pointer.
        let call = scope.spawn(|| unsafe { component.setActive(1) });
        assert_eq!(call.join().expect("returned"), kResultOk);
    });
    let engine = host.component().engine().expect("initialized");
    assert!(engine.awaits_activation(), "no tick came");
    assert!(engine.tickless.load(Ordering::Relaxed));
    host.tick();
    assert!(!engine.awaits_activation());
    assert!(!engine.tickless.load(Ordering::Relaxed));
}

/// Otherwise a render's first blocks would run ahead of the next activation.
#[test]
fn a_wait_that_a_tick_ended_lets_the_next_call_wait() {
    let host = TestHost::<Listening>::new();
    let engine = host.component().engine().expect("initialized");
    // As after a tick that did what was asked.
    engine.await_tick(&Request::new(), Duration::ZERO);
    assert!(!engine.tickless.load(Ordering::Relaxed));
}
