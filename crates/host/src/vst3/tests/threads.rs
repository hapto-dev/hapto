//! A host that sets up and activates an instance on its audio thread, as
//! `MuseScore` Studio does: a tick activates it on the instance's own thread
//! while the call waits, so the first block plays. With no tick the call
//! returns and the next tick activates. The last call wins, from whichever
//! thread it came.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use ::vst3::ComPtr;
use ::vst3::Steinberg::Vst::{
    IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentTrait, ProcessModes_,
    ProcessSetup as VstSetup, SymbolicSampleSizes_,
};
use ::vst3::Steinberg::{int32, kResultOk};

use super::super::TestHost;
use super::{GAIN, Probe, ShapedProcessor, Table, probe};
use crate::layout::StereoOut;
use crate::{
    Block, Parts, Plugin, PluginInfo, Preset, PresetLibrary, PresetRef, Presets, ProcessSetup,
    Processor, Status,
};

/// The calls that a host makes, on any thread.
#[derive(Clone)]
struct Calls {
    component: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
}

impl Calls {
    fn of<P: Plugin>(host: &TestHost<P>) -> Self {
        let (component, processor, _) = host.interfaces();
        Calls {
            component: component.clone(),
            processor: processor.clone(),
        }
    }

    fn set_up(&self, sample_rate: f64) {
        let mut setup = VstSetup {
            processMode: ProcessModes_::kRealtime as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            maxSamplesPerBlock: 4,
            sampleRate: sample_rate,
        };
        // SAFETY: the component is alive while `processor` holds its
        // reference, and `setup` is valid for reading during the call.
        let answer = unsafe { self.processor.setupProcessing(&mut setup) };
        assert_eq!(answer, kResultOk);
    }

    fn activate(&self, active: bool) {
        // SAFETY: the component is alive while `component` holds its
        // reference, and the call passes no pointer.
        let answer = unsafe { self.component.setActive(active.into()) };
        assert_eq!(answer, kResultOk);
    }
}

/// Returns the sample rate of each activation so far, which the plugin counts
/// on the instance's own thread alone.
fn rates() -> Vec<f64> {
    probe(|state| state.setups.iter().map(|setup| setup.sample_rate).collect())
}

#[test]
fn a_host_that_activates_on_its_audio_thread_plays_from_the_first_block() {
    let host = TestHost::<Probe>::new();
    let calls = Calls::of(&host);
    let mut audio = host.audio_side();
    let output = thread::scope(|scope| {
        let engine = scope.spawn(|| {
            calls.set_up(96_000.0);
            calls.activate(true);
            let (input, mut left, mut right) = ([1.0_f32; 4], [0.0_f32; 4], [0.0_f32; 4]);
            let output = &mut [&mut left[..], &mut right[..]];
            audio
                .process(&[&input, &input], output, 4, &[(GAIN, 1.0)])
                .map(|()| left)
        });
        while !engine.is_finished() {
            thread::sleep(Duration::from_millis(1));
            host.tick();
        }
        engine.join().expect("returned").expect("played")
    });
    assert_eq!(rates(), [96_000.0], "on its own thread");
    assert_eq!(output, [25.0; 4], "the processor adds its gain");
}

/// Whether [`Slow`] has activated.
static ACTIVATED: AtomicBool = AtomicBool::new(false);

/// A plugin that takes longer to activate than a call waits for a tick.
struct Slow;

impl Plugin for Slow {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = ShapedProcessor;

    fn new(_: Table, _: Parts) -> Self {
        Slow
    }

    fn activate(&mut self, _: &ProcessSetup) -> ShapedProcessor {
        thread::sleep(Duration::from_millis(150));
        ACTIVATED.store(true, Ordering::Release);
        ShapedProcessor
    }
}

#[test]
fn a_call_waits_longer_for_an_activation_that_a_tick_has_begun() {
    let host = TestHost::<Slow>::new();
    let calls = Calls::of(&host);
    let activated = thread::scope(|scope| {
        let engine = scope.spawn(|| {
            calls.activate(true);
            ACTIVATED.load(Ordering::Acquire)
        });
        while !engine.is_finished() {
            thread::sleep(Duration::from_millis(5));
            host.tick();
        }
        engine.join().expect("returned")
    });
    assert!(activated, "before the call returned");
}

#[test]
fn an_activation_that_no_tick_meets_waits_once_and_comes_at_the_next_tick() {
    let host = TestHost::<Probe>::new();
    let calls = Calls::of(&host);
    let waited = thread::scope(|scope| {
        let engine = scope.spawn(|| {
            [(); 3].map(|()| {
                let start = Instant::now();
                calls.set_up(48_000.0);
                calls.activate(true);
                start.elapsed()
            })
        });
        engine.join().expect("returned")
    });
    assert!(rates().is_empty(), "none on the caller's thread");
    host.tick();
    assert_eq!(rates(), [48_000.0]);
    let [first, second, third] = waited;
    assert!(first >= Duration::from_millis(100), "{waited:?}");
    assert!(second + third < first, "{waited:?}");
}

/// `MuseScore` Studio plays an effect's channel without it while the effect
/// refuses its blocks, and in silence while it answers them with silence.
#[test]
fn a_block_is_refused_until_the_tick_that_activates() {
    let mut host = TestHost::<Probe>::new();
    let calls = Calls::of(&host);
    thread::scope(|scope| {
        scope.spawn(|| calls.activate(true));
    });
    let play = |host: &mut TestHost<Probe>| {
        let (input, mut left, mut right) = ([1.0_f32; 4], [0.0_f32; 4], [0.0_f32; 4]);
        host.process(&[&input, &input], &mut [&mut left, &mut right], 4, &[])
    };
    assert!(play(&mut host).is_err());
    host.tick();
    assert_eq!(play(&mut host), Ok(()));
}

/// A plugin with no audio input.
struct Instrument;

struct Tone;

impl Processor for Tone {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Continue
    }
}

impl Plugin for Instrument {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        layouts: &[],
        ..Probe::INFO
    };
    type Params = Table;
    type Processor = Tone;

    fn new(_: Table, _: Parts) -> Self {
        Instrument
    }

    fn activate(&mut self, _: &ProcessSetup) -> Tone {
        Tone
    }
}

/// `MuseScore` Studio keeps a refused block's notes for the next one.
#[test]
fn an_instrument_refuses_no_block_before_the_tick_that_activates() {
    let mut host = TestHost::<Instrument>::new();
    let calls = Calls::of(&host);
    thread::scope(|scope| {
        scope.spawn(|| calls.activate(true));
    });
    let engine = host.component().engine().expect("initialized");
    assert!(engine.awaits_activation());
    let (mut left, mut right) = ([1.0_f32; 4], [1.0_f32; 4]);
    let output = &mut [&mut left[..], &mut right[..]];
    assert_eq!(host.process(&[], output, 4, &[]), Ok(()));
    assert_eq!((left, right), ([0.0; 4], [0.0; 4]));
}

#[test]
fn a_restart_from_another_thread_builds_one_processor_for_the_new_setup() {
    let host = TestHost::<Probe>::new();
    host.setup(44_100.0, 4).expect("set up");
    host.activate().expect("active");
    let calls = Calls::of(&host);
    thread::scope(|scope| {
        scope.spawn(|| {
            calls.activate(false);
            calls.set_up(96_000.0);
            calls.activate(true);
        });
    });
    host.tick();
    host.tick();
    assert_eq!(rates(), [44_100.0, 96_000.0]);
    assert_eq!(probe(|state| state.deactivations), 1);
}

/// Deactivates and activates on another thread with no tick between, and
/// ticks.
fn restart<P: Plugin>(host: &TestHost<P>) {
    let calls = Calls::of(host);
    thread::scope(|scope| {
        scope.spawn(|| {
            calls.activate(false);
            calls.activate(true);
        });
    });
    host.tick();
}

fn play(host: &mut TestHost<Probe>) {
    let (input, mut left, mut right) = ([1.0_f32; 4], [0.0_f32; 4], [0.0_f32; 4]);
    let output = &mut [&mut left[..], &mut right[..]];
    host.process(&[&input, &input], output, 4, &[])
        .expect("played");
}

#[test]
fn a_restart_that_no_tick_comes_between_resets_the_processor_in_place() {
    let mut host = TestHost::<Probe>::new();
    host.setup(44_100.0, 4).expect("set up");
    host.activate().expect("active");
    restart(&host);
    assert_eq!(rates(), [44_100.0], "the same processor");
    play(&mut host);
    assert_eq!(probe(|state| state.resets), 1);
}

#[test]
fn a_restart_builds_a_processor_when_the_running_one_will_not_do() {
    let mut host = TestHost::<Probe>::new();
    host.setup(44_100.0, 4).expect("set up");
    restart(&host);
    assert_eq!(rates().len(), 1, "none ran");

    probe(|state| state.latency = 64);
    host.tick();
    restart(&host);
    assert_eq!(rates().len(), 2, "the plugin has another latency");

    probe(|state| state.panic_in_process = true);
    play(&mut host);
    probe(|state| state.panic_in_process = false);
    host.expect_faults(1);
    restart(&host);
    assert_eq!(rates().len(), 3, "it panicked");

    let session = host.save().expect("saved");
    host.load(&session).expect("loaded");
    host.tick();
    restart(&host);
    assert_eq!(rates().len(), 4, "a session came since it was built");
}

thread_local! {
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

/// A plugin that loads a preset once it has built its processor.
struct Loading(PresetLibrary);

impl Plugin for Loading {
    const INFO: PluginInfo = Probe::INFO;
    const PRESETS: Presets = Presets::new(&[Preset::new(
        "Init",
        r#"{"haptoStateVersion":1,"parameters":{"gain":0.0}}"#,
    )]);
    type Params = Table;
    type Processor = ShapedProcessor;

    fn new(_: Table, parts: Parts) -> Self {
        Loading(parts.presets().clone())
    }

    fn activate(&mut self, _: &ProcessSetup) -> ShapedProcessor {
        BUILDS.set(BUILDS.get() + 1);
        let init = PresetRef::Factory("Init".into());
        self.0.load(&init).expect("loaded");
        ShapedProcessor
    }
}

#[test]
fn a_restart_builds_a_processor_when_a_load_came_as_the_running_one_was_built() {
    let host = TestHost::<Loading>::new();
    host.setup(44_100.0, 4).expect("set up");
    host.activate().expect("active");
    restart(&host);
    assert_eq!(BUILDS.get(), 2);
}

#[test]
fn a_deactivation_on_the_instance_s_thread_drops_an_activation_that_waits() {
    let host = TestHost::<Probe>::new();
    let calls = Calls::of(&host);
    thread::scope(|scope| {
        scope.spawn(|| calls.activate(true));
    });
    host.deactivate().expect("inactive");
    host.tick();
    assert!(rates().is_empty());
}
