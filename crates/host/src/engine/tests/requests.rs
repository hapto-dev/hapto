//! What a block or another thread asks of the next tick: the tick that does
//! it ends the wait for it, and lets calls wait again after one gave up.

use std::sync::atomic::Ordering;
use std::thread;

use ::vst3::Steinberg::Vst::IComponentTrait;
use ::vst3::Steinberg::kResultOk;

use super::{Adder, Gain, Probe};
use crate::vst3::{BusEvent, TestHost};
use crate::{Parts, Plugin, PluginInfo, ProcessSetup};

/// A plugin that hears MIDI.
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
}

#[test]
fn a_tick_ends_the_wait_for_a_program() {
    let mut host = TestHost::<Listening>::new();
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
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
    let engine = host.component().engine().expect("initialized");
    assert!(engine.programs.requested.waits());
    host.tick();
    assert!(!engine.programs.requested.waits());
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
