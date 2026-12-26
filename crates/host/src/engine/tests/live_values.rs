//! What a tick takes of the values that a processor writes for the page: the
//! newest while the host runs blocks, and the resting value once it
//! deactivates the plugin or stops its blocks. Each rule runs through every
//! shell, and those about the tick itself run on an engine with no shell.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hapto_params::{HostEvent, LiveValue, LiveWriter, ParamSet};

use super::{Gain, Probe, Shell};
use crate::engine::{Engine, HostBlock, HostLink, Release, Restart, Setup};
use crate::layout::{Stereo, Width};
use crate::{Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status, Transport};
#[cfg(hapto_editor)]
use crate::{Editor, EditorParts};

/// More ticks than a host runs in half a second.
const HALF_A_SECOND: usize = 40;

thread_local! {
    /// The plugin's values, which the test reads as its page would.
    static VALUES: RefCell<Option<Values>> = const { RefCell::new(None) };
    /// What the plugin runs, once, the next time that it is borrowed: in its
    /// idle, or as it makes its editor.
    static INSIDE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// Runs what [`INSIDE`] holds, if anything.
fn run_inside() {
    if let Some(inside) = INSIDE.take() {
        inside();
    }
}

#[derive(Clone)]
struct Values {
    /// The last blocks' peak.
    level: LiveValue<f32>,
    /// The last block's first sample, which is written only as it changes.
    input: LiveValue<f32>,
}

/// What the page would show: the level, and the input.
fn shown() -> (f32, f32) {
    VALUES.with_borrow(|values| {
        let values = values.as_ref().expect("a plugin was made");
        (values.level.get(), values.input.get())
    })
}

/// A plugin that shows its processor's level and input. It drops its parts,
/// because a tick takes its values without them, and keeps each processor
/// that a deactivation hands back, whose writers are then never dropped.
struct Metered {
    values: Values,
    kept: Vec<Meter>,
}

struct Meter {
    level: LiveWriter<f32>,
    input: LiveWriter<f32>,
    last: f32,
}

impl Processor for Meter {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        self.level.write_max(block.audio.peak());
        let [left, _] = block.audio.channels();
        let input = left[0];
        assert!(input >= 0.0, "a processor's bug");
        if input != self.last {
            self.last = input;
            self.input.write(input);
        }
        Status::Continue
    }
}

impl Plugin for Metered {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    type Processor = Meter;

    fn new(_: Gain, parts: Parts) -> Self {
        let values = Values {
            level: LiveValue::new(0.0, parts.set()),
            input: LiveValue::new(0.0, parts.set()),
        };
        VALUES.set(Some(values.clone()));
        Metered {
            values,
            kept: Vec::new(),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Meter {
        Meter {
            level: self.values.level.writer(),
            input: self.values.input.writer(),
            last: 0.0,
        }
    }

    fn deactivate(&mut self, processor: Meter) {
        self.kept.push(processor);
    }

    fn idle(&mut self) {
        run_inside();
    }

    #[cfg(hapto_editor)]
    fn editor(&mut self, _: &EditorParts) -> Option<Box<dyn Editor>> {
        run_inside();
        None
    }
}

/// An active instance that has played a block of 0.5.
fn playing<S: Shell>() -> S {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    host.play(0.5);
    host.tick();
    assert_eq!(shown(), (0.5, 0.5));
    host
}

through_every_shell!(
    Metered:
    a_tick_takes_the_peak_of_the_blocks_since_the_one_before,
    a_tick_after_a_deactivation_finds_each_value_at_rest,
    an_activation_while_active_shows_what_its_processor_writes,
    the_values_rest_once_the_host_runs_no_block_for_half_a_second,
    the_values_rest_once_the_processor_has_panicked,
);

fn a_tick_takes_the_peak_of_the_blocks_since_the_one_before<S: Shell>() {
    let mut host = playing::<S>();
    host.play(0.75);
    host.play(0.25);
    host.tick();
    assert_eq!(shown(), (0.75, 0.25));
    host.play(0.25);
    host.tick();
    assert_eq!(shown(), (0.25, 0.25));
}

fn a_tick_after_a_deactivation_finds_each_value_at_rest<S: Shell>() {
    let mut host = playing::<S>();
    host.deactivate();
    host.tick();
    assert_eq!(shown(), (0.0, 0.0));
    // The next activation's processor has writers of its own.
    assert_eq!(host.activate(), Ok(()));
    host.start();
    host.tick();
    assert_eq!(shown(), (0.0, 0.0));
    host.play(0.25);
    host.tick();
    assert_eq!(shown(), (0.25, 0.25));
}

fn an_activation_while_active_shows_what_its_processor_writes<S: Shell>() {
    let mut host = playing::<S>();
    assert_eq!(host.activate(), Ok(()));
    host.tick();
    assert_eq!(shown(), (0.0, 0.0));
    host.play(0.25);
    host.tick();
    assert_eq!(shown(), (0.25, 0.25));
}

fn the_values_rest_once_the_host_runs_no_block_for_half_a_second<S: Shell>() {
    let mut host = playing::<S>();
    for _ in 0..HALF_A_SECOND / 2 {
        host.tick();
        assert_eq!(shown(), (0.5, 0.5), "a long block is no stop");
    }
    for _ in 0..HALF_A_SECOND / 2 {
        host.tick();
    }
    assert_eq!(shown(), (0.0, 0.0));
    // The input hasn't changed, so the processor doesn't write it again.
    host.play(0.5);
    host.tick();
    assert_eq!(shown(), (0.5, 0.5));
}

fn the_values_rest_once_the_processor_has_panicked<S: Shell>() {
    let mut host = playing::<S>();
    host.expect_faults(1);
    host.play(-1.0);
    // The host goes on running blocks, which are silent.
    for _ in 0..HALF_A_SECOND {
        host.play(0.5);
        host.tick();
    }
    assert_eq!(shown(), (0.0, 0.0));
}

/// A host that takes no notice of the plugin.
#[derive(Clone)]
struct Deaf;

impl HostLink for Deaf {
    const ACTIVATION_TELLS_LATENCY: bool = true;
    const QUEUES: bool = false;
    const READS_ARTICULATIONS: bool = false;
    const READS_PROFILES: bool = false;
    const ANSWERS_MIDI_CI: bool = false;

    fn tell(&self, _: &ParamSet, _: HostEvent) {}
    fn restart(&self, _: Restart) {}
    fn state_changed(&self) {}
}

/// An engine with no shell, which a test drives as a shell does.
type Bare = Engine<Metered, Deaf>;

/// Runs a block of `frames` frames of `level` through `engine`.
fn block(engine: &Bare, frames: usize, level: f32) {
    let (mut left, mut right) = ([level; 8], [level; 8]);
    let channels = [left.as_mut_ptr(), right.as_mut_ptr()];
    assert!(frames <= left.len());
    let block = HostBlock {
        frames,
        inputs: &channels,
        outputs: &channels,
        transport: Transport::default(),
    };
    // SAFETY: each channel points to an array of 8 floats, which is at least
    // `frames`, and nothing else reaches either array until the call returns.
    unsafe { engine.process(block, |_| {}, |_| {}, |_| {}) };
}

/// Activates `engine`, plays a block of 0.5 and ticks it.
fn started(engine: Box<Bare>) -> Rc<Bare> {
    let main = engine.main().expect("this thread's");
    assert!(engine.activate(&main, Setup::FALLBACK, Width::STEREO));
    drop(main);
    block(&engine, 8, 0.5);
    engine.idle();
    assert_eq!(shown(), (0.5, 0.5));
    Rc::from(engine)
}

/// Ends `engine`, which had no fault and which no other handle reaches.
fn release(engine: Rc<Bare>) {
    assert_eq!(engine.faults(), 0);
    assert_eq!(Rc::strong_count(&engine), 1);
    assert_eq!(engine.release(), Release::Free);
}

/// What a test sees from inside a call of the plugin's: the level before and
/// after a block of 0.75 and a tick that come there.
fn watch_a_tick_inside(engine: &Rc<Bare>) -> Rc<Cell<Option<(f32, f32)>>> {
    let seen = Rc::new(Cell::new(None));
    let (sees, engine) = (Rc::clone(&seen), Rc::clone(engine));
    INSIDE.set(Some(Box::new(move || {
        let (before, _) = shown();
        block(&engine, 8, 0.75);
        engine.idle();
        sees.set(Some((before, shown().0)));
    })));
    seen
}

#[test]
fn a_tick_inside_another_leaves_a_peak_for_the_next() {
    let engine = started(Engine::new(Some(Deaf)));
    block(&engine, 8, 0.25);
    let seen = watch_a_tick_inside(&engine);
    engine.idle();
    // The plugin's idle reads what its own tick took.
    assert_eq!(seen.get(), Some((0.25, 0.25)));
    assert_eq!(shown().0, 0.25);
    engine.idle();
    assert_eq!(shown().0, 0.75);
    release(engine);
}

#[cfg(hapto_editor)]
#[test]
fn a_tick_that_finds_the_plugin_busy_leaves_a_peak_for_the_next() {
    let engine = started(Engine::new(Some(Deaf)));
    let seen = watch_a_tick_inside(&engine);
    let main = engine.main().expect("this thread's");
    assert!(engine.editor(&main).is_none());
    drop(main);
    assert_eq!(seen.get(), Some((0.5, 0.5)));
    engine.idle();
    assert_eq!(shown().0, 0.75);
    release(engine);
}

#[test]
fn blocks_of_no_frames_count_as_none() {
    let engine = started(Engine::new(Some(Deaf)));
    for _ in 0..HALF_A_SECOND {
        block(&engine, 0, 0.5);
        engine.idle();
    }
    assert_eq!(shown(), (0.0, 0.0));
    release(engine);
}

/// A plugin that is `Send` runs on no thread of its own through the C
/// interface, so its engine holds no link to its parts.
#[cfg(feature = "cabi")]
#[test]
fn an_engine_bound_to_no_thread_takes_the_values_too() {
    let engine = started(Engine::new_unbound(Some(Deaf), &crate::engine::LOAN_WAIT));
    let main = engine.main().expect("lent here");
    assert!(!main.holds_on_thread());
    drop(main);
    block(&engine, 8, 0.75);
    block(&engine, 8, 0.25);
    engine.idle();
    assert_eq!(shown(), (0.75, 0.25));
    release(engine);
}
