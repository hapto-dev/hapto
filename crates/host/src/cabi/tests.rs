//! The C interface through its table, as the JUCE adapter drives it.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock};

use hapto_params::{
    AudioParams, Declarer, Gesture, Kind, ParamDecl, ParamId, ParamSet, Params, ProgramParams,
    host_id,
};
use serde_json::{Map, Value as Json};

use super::instance::{Callbacks, Instance};
use super::{
    ABI_VERSION, HOST_WAITS_FOR_MAIN, HaptoHost, HaptoInstance, HaptoLayout, HaptoParamInfo,
    HaptoPlugin, HaptoProcess, HaptoStr, HostCall, KIND_BOOL, KIND_CHOICE, KIND_CONTINUOUS,
    PARAM_BYPASS, RESTART_LATENCY, RESTART_VALUES, Refused, STATUS_CONTINUE,
    STATUS_CONTINUE_IF_NOT_QUIET, STATUS_SLEEP, STATUS_TAIL, TAIL_INFINITE, TAIL_NONE, TestHost,
    header, juce_settings, plugin,
};
use crate::boundary::tests::Watched;
use crate::faults::{thread_faults, written};
use crate::layout::{AnyLayout, MonoToStereo, Width};
use crate::{
    AuCodes, Block, Category, Feature, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    Tail,
};
use hapto_testkit::sync::{Latch, PATIENCE, wait_until};

mod shown;
mod told;

const PARAMS: &[ParamDecl] = &[
    ParamDecl::new(
        "gain",
        "Gain",
        Kind::continuous(-24.0, 24.0, 0.1, None),
        0.0,
    )
    .with_unit("dB"),
    ParamDecl::new("mode", "Mode", Kind::Choice(&["A", "B", "C"]), 1.0),
    // In a group, which hosts list after the top level.
    ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0)
        .with_group("Out")
        .as_bypass(),
];

const GAIN: u32 = 0;
const MODE: u32 = 1;
const BYPASS: u32 = 2;

/// The test plugins' parameters, declared from [`PARAMS`].
struct Table;

impl Params for Table {
    fn declare(p: &mut Declarer) -> Self {
        p.extend(PARAMS.iter().copied());
        Table
    }
}

/// What the probe was asked to do and what it saw, shared by the plugin and
/// its processor, which a test host runs on the test's own thread.
#[derive(Default)]
struct ProbeState {
    idles: u32,
    deactivations: u32,
    drops: u32,
    resets: u32,
    panic_in_process: bool,
    panic_in_activate: bool,
    /// The instance that the next activation has its host destroy.
    destroy_in_activate: Option<*mut HaptoInstance>,
    panic_in_idle: bool,
    edit: Option<(&'static str, f32)>,
    sync: Option<(&'static str, f32)>,
    hold: bool,
    latency: u32,
    tail: Option<Tail>,
    status: Option<Status>,
    flushed: Option<bool>,
    blocks: Vec<usize>,
    setups: Vec<ProcessSetup>,
    /// Processors dropped, wherever they drop.
    processor_drops: Arc<AtomicU32>,
    panic_in_processor_drop: bool,
}

thread_local! {
    static PROBE: RefCell<ProbeState> = RefCell::default();
}

fn probe<R>(f: impl FnOnce(&mut ProbeState) -> R) -> R {
    PROBE.with(|state| f(&mut state.borrow_mut()))
}

/// Keeps its parts, which it reads.
struct Probe {
    parts: Parts,
    program: ProgramParams,
    held: Option<Gesture>,
}

impl Probe {
    fn id(&self, key: &str) -> ParamId {
        self.parts.set().id(key).expect("declared")
    }
}

struct ProbeProcessor {
    params: AudioParams,
    gain: ParamId,
    drops: Arc<AtomicU32>,
    panic_on_drop: bool,
}

impl Drop for ProbeProcessor {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::Relaxed);
        assert!(!self.panic_on_drop, "a processor's drop's bug");
    }
}

impl Processor for ProbeProcessor {
    type Layout = AnyLayout;

    fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
        assert!(!probe(|state| state.panic_in_process), "a processor's bug");
        let tiny = std::hint::black_box(f32::MIN_POSITIVE);
        let product = std::hint::black_box(tiny * std::hint::black_box(0.5));
        probe(|state| {
            state.flushed = Some(product == 0.0);
            state.blocks.push(block.audio.frames());
        });
        let add = self.params.value(self.gain);
        for channel in block.audio.channels_mut() {
            for sample in channel {
                *sample += add;
            }
        }
        probe(|state| state.status).unwrap_or(Status::Continue)
    }

    fn reset(&mut self) {
        probe(|state| state.resets += 1);
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        probe(|state| state.drops += 1);
    }
}

impl Plugin for Probe {
    const INFO: PluginInfo = PluginInfo {
        name: "Probe",
        vendor: "Hapto",
        url: "https://hapto.example",
        email: "probe@hapto.example",
        description: "A \"probe\"",
        version: "1.2.3",
        id: "dev.hapto.probe",
        vst3_class_id: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
        au_codes: AuCodes {
            subtype: *b"prob",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[Feature::Equalizer, Feature::PitchShift],
        layouts: &[Width::STEREO, Width::MONO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = Table;
    type Processor = ProbeProcessor;

    fn new(_: Table, parts: Parts) -> Self {
        // Each test's probe starts afresh, even on a thread another used.
        probe(|state| *state = ProbeState::default());
        Probe {
            program: parts.set().program(),
            parts,
            held: None,
        }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> ProbeProcessor {
        assert!(
            !probe(|state| state.panic_in_activate),
            "an activation's bug"
        );
        probe(|state| state.setups.push(*setup));
        if let Some(instance) = probe(|state| state.destroy_in_activate.take()) {
            // SAFETY: the live instance that the test made, destroyed on its
            // main thread, inside a call into it as a message loop that the
            // plugin runs there would deliver it.
            unsafe { (plugin::<Probe>().destroy)(instance) };
        }
        ProbeProcessor {
            params: self.parts.set().audio(),
            gain: self.id("gain"),
            drops: probe(|state| Arc::clone(&state.processor_drops)),
            panic_on_drop: probe(|state| state.panic_in_processor_drop),
        }
    }

    fn deactivate(&mut self, processor: ProbeProcessor) {
        probe(|state| state.deactivations += 1);
        drop(processor);
    }

    fn latency(&self) -> u32 {
        probe(|state| state.latency)
    }

    fn tail(&self) -> Tail {
        probe(|state| state.tail).unwrap_or(Tail::Frames(100))
    }

    fn idle(&mut self) {
        probe(|state| state.idles += 1);
        assert!(!probe(|state| state.panic_in_idle), "an idle call's bug");
        if let Some((key, value)) = probe(|state| state.edit.take()) {
            assert!(self.parts.ui().write(self.id(key), value));
        }
        if let Some((key, value)) = probe(|state| state.sync.take()) {
            self.program.sync(self.id(key), value);
        }
        if probe(|state| state.hold) && self.held.is_none() {
            let gesture = self.parts.ui().begin(self.id("gain"));
            gesture.write(3.0);
            self.held = Some(gesture);
        }
    }
}

/// A host with the probe active at 48 kHz in stereo, `max_frames` per
/// block.
fn running(max_frames: usize) -> TestHost<Probe> {
    let host = TestHost::<Probe>::new();
    assert_eq!(host.activate(48_000.0, max_frames, Width::STEREO), Ok(()));
    host
}

/// An instance pointer that a test hands to another thread.
#[derive(Clone, Copy)]
struct Shared(*mut HaptoInstance);

// SAFETY: the tests below hand it to one other thread at a time, to make
// calls the table allows from any thread or must refuse there.
unsafe impl Send for Shared {}

#[test]
fn the_table_lists_its_layouts_and_every_parameter() {
    let host = TestHost::<Probe>::new();
    assert_eq!(host.table().abi_version, ABI_VERSION);
    assert_eq!(host.layouts(), [Width::STEREO, Width::MONO]);
    let mut layout = HaptoLayout {
        inputs: 7,
        outputs: 7,
    };
    // SAFETY: `layout` is valid for writing one `HaptoLayout` during the call.
    let third = unsafe { (host.table().layout)(2, &mut layout) };
    assert!(!third, "no third");
    assert_eq!(host.parameter_count(), 3);
    let gain = host.parameter(GAIN).expect("listed");
    assert_eq!(
        (gain.key.as_str(), gain.name.as_str(), gain.unit.as_str()),
        ("gain", "Gain", "dB")
    );
    assert_eq!(gain.group, "");
    assert_eq!(gain.host_id, host_id("gain"));
    assert_eq!((gain.kind, gain.steps, gain.flags), (KIND_CONTINUOUS, 0, 0));
    assert_eq!(gain.default_normalized, 0.5);
    let mode = host.parameter(MODE).expect("listed");
    assert_eq!((mode.kind, mode.steps), (KIND_CHOICE, 3));
    assert_eq!(mode.default_normalized, 0.5);
    let bypass = host.parameter(BYPASS).expect("listed");
    assert_eq!(
        (bypass.kind, bypass.steps, bypass.flags),
        (KIND_BOOL, 2, PARAM_BYPASS)
    );
    assert_eq!(bypass.group, "Out");
    assert_eq!(host.parameter(3), None);
}

#[test]
fn values_and_their_text_go_through_the_declarations() {
    let host = TestHost::<Probe>::new();
    let decl = &PARAMS[0];
    assert_eq!(host.get(GAIN), 0.5);
    host.set(GAIN, 0.75);
    assert_eq!(host.get(GAIN), 0.75);
    host.set(GAIN, 0.501);
    assert_eq!(host.get(GAIN), 0.5, "snapped to the step");
    assert_eq!(host.get(9), 0.0, "an unknown index");
    host.set(9, 1.0);

    let full = decl.format_real(12.0);
    assert_eq!(host.text(GAIN, 0.75, 64), (full.clone(), full.len()));
    assert_eq!(host.text(MODE, 1.0, 64), ("C".to_owned(), 1));
    assert_eq!(
        host.text(9, 0.5, 64),
        (String::new(), 0),
        "an unknown index"
    );
    assert_eq!(
        host.text(GAIN, 0.75, 0),
        (String::new(), full.len()),
        "no room: the length alone"
    );
    // SAFETY: a call on the live instance with a null buffer, which it must
    // not write.
    let length =
        unsafe { (host.table().text)(host.instance(), GAIN, 0.75, std::ptr::null_mut(), 64) };
    assert_eq!(length, full.len(), "a size query");
    assert_eq!(
        host.text(GAIN, 0.75, 3),
        (full[..2].to_owned(), full.len()),
        "cut to fit, answering the whole length"
    );
    assert_eq!(host.parse(GAIN, "6"), Some(decl.kind.normalize(6.0)));
    assert_eq!(host.parse(GAIN, "loud"), None);
    assert_eq!(host.parse(MODE, "B"), Some(0.5));
    assert_eq!(host.parse(9, "6"), None, "an unknown index");
}

#[test]
fn text_is_cut_at_a_character() {
    const UNIT: &[ParamDecl] =
        &[ParamDecl::new("level", "Level", Kind::Choice(&["éé", "b"]), 0.0).with_unit("µ")];
    struct Unit;
    impl Params for Unit {
        fn declare(p: &mut Declarer) -> Self {
            p.extend(UNIT.iter().copied());
            Unit
        }
    }
    struct Accents;
    impl Plugin for Accents {
        const INFO: PluginInfo = Probe::INFO;
        type Params = Unit;
        type Processor = ProbeProcessor;
        fn new(_: Unit, _: Parts) -> Self {
            Accents
        }
        fn activate(&mut self, _: &ProcessSetup) -> ProbeProcessor {
            unreachable!("never activated")
        }
    }
    let host = TestHost::<Accents>::new();
    assert_eq!(host.text(0, 0.0, 16), ("éé".to_owned(), 4));
    // "éé" is four bytes: room for three leaves one whole character.
    assert_eq!(host.text(0, 0.0, 4), ("é".to_owned(), 4));
    assert_eq!(host.parameter(0).expect("listed").unit, "µ");
}

#[test]
fn a_host_write_lands_from_any_thread() {
    let host = TestHost::<Probe>::new();
    let (table, shared) = (host.table(), Shared(host.instance()));
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let faults = thread_faults();
                let instance = shared;
                // SAFETY: calls the header allows on any thread.
                unsafe {
                    (table.set)(instance.0, GAIN, 0.25);
                    assert_eq!((table.get)(instance.0, GAIN), 0.25);
                    assert_eq!((table.param_count)(instance.0), 3);
                    assert_eq!((table.latency)(instance.0), 0);
                }
                assert_eq!(thread_faults(), faults, "none refused");
            })
            .join()
            .expect("the writer");
    });
    assert_eq!(host.get(GAIN), 0.25);
}

#[test]
fn activation_builds_a_processor_for_the_setup_and_layout() {
    let host = TestHost::<Probe>::new();
    assert_eq!(host.tail(), 100, "answered from creation");
    assert_eq!(
        host.activate(48_000.0, 256, Width::new(1, 2)),
        Err(Refused),
        "not a listed layout"
    );
    assert_eq!(
        host.activate(f64::NAN, 256, Width::STEREO),
        Err(Refused),
        "no rate"
    );
    assert_eq!(
        host.activate(-1.0, 256, Width::STEREO),
        Err(Refused),
        "a negative rate"
    );
    assert!(probe(|state| state.setups.is_empty()));
    probe(|state| state.latency = 32);
    assert_eq!(host.activate(44_100.0, 256, Width::MONO), Ok(()));
    assert_eq!(host.latency(), 32, "read at activation");
    assert_eq!(
        probe(|state| state.setups.clone()),
        [ProcessSetup {
            sample_rate: 44_100.0,
            max_frames: 256,
            layout: Width::MONO,
            max_events: 0,
            max_out_events: 0,
        }]
    );
    // A second activation replaces the processor, as JUCE calls
    // `prepareToPlay` again on a new rate.
    assert_eq!(host.activate(96_000.0, 128, Width::STEREO), Ok(()));
    assert_eq!(probe(|state| state.deactivations), 1, "the first went back");
    host.idle();
    assert_eq!(host.calls(), [], "the latency was read with the activation");
    host.deactivate();
    host.deactivate();
    assert_eq!(probe(|state| state.deactivations), 2, "once");
}

#[test]
fn audio_is_processed_separately_in_place_and_in_pieces() {
    let host = running(16);
    host.set(GAIN, 0.75);
    let (left, right) = ([1.0f32; 40], [2.0f32; 40]);
    let (mut out_left, mut out_right, mut extra) = ([0.0f32; 40], [0.0f32; 40], [9.0f32; 40]);
    let status = host.process(
        &[&left, &right],
        &mut [&mut out_left, &mut out_right, &mut extra],
        40,
    );
    assert_eq!(status, STATUS_CONTINUE);
    assert_eq!((out_left, out_right), ([13.0; 40], [14.0; 40]));
    assert_eq!(extra, [0.0; 40], "a channel past the outputs is cleared");
    assert_eq!(
        probe(|state| state.blocks.clone()),
        [16, 16, 8],
        "longer than the activation"
    );
    let (mut left, mut right) = ([1.0f32; 4], [2.0f32; 4]);
    probe(|state| state.status = Some(Status::Sleep));
    let status = host.process_in_place(&mut [&mut left, &mut right], 4);
    assert_eq!(status, STATUS_SLEEP, "the processor's answer");
    assert_eq!((left, right), ([13.0; 4], [14.0; 4]));
    assert_eq!(
        probe(|state| state.flushed),
        Some(cfg!(all(
            not(miri),
            any(
                target_arch = "x86_64",
                target_arch = "aarch64",
                target_arch = "arm64ec"
            )
        ))),
        "denormals flush inside"
    );
    let blocks = probe(|state| state.blocks.len());
    assert_eq!(host.process_in_place(&mut [&mut left, &mut right], 0), 0);
    assert_eq!(probe(|state| state.blocks.len()), blocks, "nothing to do");
}

#[test]
fn an_inactive_or_panicking_processor_plays_silence() {
    let host = TestHost::<Probe>::new();
    let mut left = [5.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(left, [0.0; 8], "silent before any activation");

    assert_eq!(host.activate(48_000.0, 8, Width::MONO), Ok(()));
    probe(|state| state.panic_in_process = true);
    host.expect_faults(1);
    let mut left = [5.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(left, [0.0; 8], "a panicking block is silenced");
    probe(|state| state.panic_in_process = false);
    let mut left = [5.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(left, [0.0; 8], "and so is every block after it");

    assert_eq!(
        host.activate(48_000.0, 8, Width::MONO),
        Ok(()),
        "a fresh processor"
    );
    let mut left = [5.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(left, [5.0; 8], "plays again");

    host.deactivate();
    let mut left = [5.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(left, [0.0; 8], "silent once deactivated");
}

#[test]
fn a_block_is_read_once_so_writing_its_count_changes_nothing_read() {
    // This caller breaks the header's rule on purpose. Its count points at
    // its own block's `frames`, so the count rewrites the frames that the
    // call then silences. The plugin's side stays sound all the same.
    let host = TestHost::<Probe>::new();
    let mut left = [5.0f32; 8];
    let outputs = [left.as_mut_ptr()];
    let mut block = HaptoProcess {
        outputs: outputs.as_ptr(),
        output_count: 1,
        frames: 8,
        ..HaptoProcess::NONE
    };
    block.midi_out_count = &raw mut block.frames;
    // SAFETY: the host's live instance, and a block whose one channel holds
    // its 8 frames and whose count is writable, all until the call returns.
    unsafe { (host.table().process)(host.instance(), &raw const block) };
    assert_eq!(block.frames, 0, "the count was written");
    assert_eq!(left, [0.0; 8], "every frame the call was given is silenced");
}

#[test]
fn null_midi_lists_with_counts_above_0_are_read_and_written_as_empty() {
    let host = running(8);
    let mut left = [0.0f32; 8];
    let outputs = [left.as_mut_ptr()];
    // Not 0, so a count left unwritten shows.
    let mut sent = u32::MAX;
    let block = HaptoProcess {
        outputs: outputs.as_ptr(),
        output_count: 1,
        frames: 8,
        midi_in_count: 4,
        midi_out_count: &raw mut sent,
        midi_out_capacity: 4,
        ..HaptoProcess::NONE
    };
    // SAFETY: the host's live instance, and a block whose one channel holds
    // its 8 frames and whose count is writable, until the call returns.
    let status = unsafe { (host.table().process)(host.instance(), &raw const block) };
    assert_eq!((status, sent), (STATUS_CONTINUE, 0));
}

#[test]
fn a_reset_reaches_the_processor_before_the_next_block() {
    let host = running(8);
    let mut left = [0.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(probe(|state| state.resets), 0);
    host.reset();
    assert_eq!(probe(|state| state.resets), 0, "not until a block");
    host.process_in_place(&mut [&mut left], 8);
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(probe(|state| state.resets), 1, "once");
}

#[test]
fn edits_syncs_and_latency_reach_the_host_inside_idle() {
    let host = TestHost::<Probe>::new();
    host.idle();
    assert_eq!(host.calls(), []);
    probe(|state| state.edit = Some(("gain", 6.0)));
    host.idle();
    assert_eq!(
        host.calls(),
        [
            HostCall::Begin(GAIN),
            HostCall::Perform(GAIN, PARAMS[0].kind.normalize(6.0)),
            HostCall::End(GAIN),
        ]
    );
    probe(|state| state.sync = Some(("mode", 0.0)));
    host.idle();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_VALUES)]);
    probe(|state| state.latency = 64);
    assert_eq!(host.latency(), 0, "what the main thread last read");
    host.idle();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_LATENCY)]);
    assert_eq!(host.latency(), 64);
    host.idle();
    assert_eq!(host.calls(), [], "told once");
    assert_eq!(probe(|state| state.idles), 5);

    // A gesture still open when the instance goes is ended for the host.
    probe(|state| state.hold = true);
    host.idle();
    assert_eq!(
        host.calls(),
        [
            HostCall::Begin(GAIN),
            HostCall::Perform(GAIN, PARAMS[0].kind.normalize(3.0))
        ]
    );
    assert_eq!(host.destroy(), [HostCall::End(GAIN)]);
}

#[test]
fn a_panic_in_activate_or_idle_is_answered() {
    let host = TestHost::<Probe>::new();
    probe(|state| state.panic_in_activate = true);
    host.expect_faults(1);
    assert_eq!(host.activate(48_000.0, 64, Width::STEREO), Err(Refused));
    probe(|state| state.panic_in_activate = false);
    assert_eq!(
        host.activate(48_000.0, 64, Width::STEREO),
        Ok(()),
        "the next one works"
    );
    probe(|state| state.panic_in_idle = true);
    host.expect_faults(1);
    host.idle();
    probe(|state| state.panic_in_idle = false);
    probe(|state| state.edit = Some(("gain", 6.0)));
    host.idle();
    assert_eq!(host.calls().len(), 3, "the tick runs again");
}

#[test]
fn a_main_thread_call_from_another_thread_is_refused() {
    refuses_main_thread_calls_from_another_thread(0);
}

/// The test's thread isn't the process's main thread, which alone runs a call
/// that another thread hands it.
#[test]
fn a_call_that_would_wait_for_a_main_thread_that_is_not_the_process_s_is_refused() {
    refuses_main_thread_calls_from_another_thread(HOST_WAITS_FOR_MAIN);
}

/// Checks that an instance created on this thread, with `flags` in its
/// `HaptoHost`, refuses the main-thread calls that another thread makes.
fn refuses_main_thread_calls_from_another_thread(flags: u32) {
    let host = TestHost::<Probe>::with_host_flags(flags);
    // On the other thread; the host's check sees every thread's.
    host.expect_faults(3);
    let (table, shared) = (host.table(), Shared(host.instance()));
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let instance = shared;
                let faults = thread_faults();
                // SAFETY: calls the instance must refuse on this thread
                // without touching its main-thread state.
                unsafe {
                    let stereo = HaptoLayout {
                        inputs: 2,
                        outputs: 2,
                    };
                    assert!(!(table.activate)(instance.0, 48_000.0, 64, stereo));
                    (table.idle)(instance.0);
                    (table.deactivate)(instance.0);
                }
                assert_eq!(thread_faults(), faults + 3);
            })
            .join()
            .expect("the caller");
    });
    assert!(probe(|state| state.setups.is_empty()));
    assert_eq!(probe(|state| state.idles), 0);
}

/// Creates and activates an instance, destroys it on another thread, and
/// answers the faults counted there, the lines written there and the
/// instance, which leaks.
fn destroy_elsewhere(panic_in_processor_drop: bool) -> (u64, Vec<String>, Shared) {
    let table = plugin::<Probe>();
    let stereo = HaptoLayout {
        inputs: 2,
        outputs: 2,
    };
    // SAFETY: `create` takes a null host as one with no callbacks, and the
    // activation is a call on the live instance it answered, on its main
    // thread.
    let instance = Shared(unsafe {
        let instance = (table.create)(std::ptr::null());
        probe(|state| state.panic_in_processor_drop = panic_in_processor_drop);
        assert!((table.activate)(instance, 48_000.0, 64, stereo));
        instance
    });
    let faults = std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let instance = instance;
                let faults = thread_faults();
                written();
                // SAFETY: a destroy on the wrong thread, which leaks, with
                // no other call into the instance in flight.
                unsafe { (table.destroy)(instance.0) };
                (thread_faults() - faults, written())
            })
            .join()
            .expect("the releaser, the host not aborted")
    });
    let (faults, lines) = faults;
    (faults, lines, instance)
}

#[test]
fn a_destroy_on_another_thread_leaks_the_plugin_drops_the_processor_and_counts() {
    let (faults, lines, instance) = destroy_elsewhere(false);
    assert_eq!(faults, 1);
    assert!(
        lines.len() == 1 && lines[0].contains("released there and leaked"),
        "reported where it was destroyed: {lines:?}"
    );
    assert_eq!(
        probe(|state| (state.deactivations, state.drops)),
        (0, 0),
        "the plugin was never called or dropped off its thread"
    );
    assert_eq!(
        probe(|state| state.processor_drops.load(Ordering::Relaxed)),
        1,
        "the processor dropped there"
    );
    // SAFETY: the leaked instance is still whole, on its main thread; a
    // call after `destroy` is the host's mistake, which this survives.
    unsafe { (plugin::<Probe>().idle)(instance.0) };
    assert_eq!(probe(|state| state.idles), 0, "it ticks no more");
}

#[test]
fn a_processor_that_panics_as_it_drops_on_another_thread_is_caught_there() {
    let (faults, _, _) = destroy_elsewhere(true);
    assert_eq!(faults, 2, "the destroy, and the panic it caught");
    assert_eq!(
        probe(|state| state.processor_drops.load(Ordering::Relaxed)),
        1
    );
}

/// A host whose first callback destroys the instance from inside a tick.
struct Releaser {
    instance: Cell<*mut HaptoInstance>,
}

unsafe extern "C" fn destroy_from_callback(context: *mut c_void, _index: u32) {
    // SAFETY: the context is the test's releaser.
    let releaser = unsafe { &*context.cast::<Releaser>() };
    let instance = releaser.instance.replace(std::ptr::null_mut());
    if !instance.is_null() {
        // SAFETY: the instance this test made, destroyed on its main thread
        // inside its own tick.
        unsafe { (plugin::<Probe>().destroy)(instance) };
    }
}

#[test]
fn a_destroy_inside_a_tick_leaks_it_deactivated() {
    let faults = thread_faults();
    let table = plugin::<Probe>();
    let releaser = Box::new(Releaser {
        instance: Cell::new(std::ptr::null_mut()),
    });
    let host = HaptoHost {
        context: std::ptr::from_ref::<Releaser>(&releaser)
            .cast_mut()
            .cast::<c_void>(),
        begin_edit: Some(destroy_from_callback),
        ..HaptoHost::NONE
    };
    // SAFETY: `host` is readable for `create`, its callbacks never unwind,
    // and its context, the releaser, outlives the instance; every later call
    // is on the instance `create` answered, on its main thread, with no
    // other call in flight.
    unsafe {
        let instance = (table.create)(&host);
        releaser.instance.set(instance);
        let stereo = HaptoLayout {
            inputs: 2,
            outputs: 2,
        };
        assert!((table.activate)(instance, 48_000.0, 64, stereo));
        probe(|state| state.edit = Some(("gain", 6.0)));
        (table.idle)(instance);
    }
    assert!(releaser.instance.get().is_null(), "destroyed in the tick");
    assert_eq!(probe(|state| state.deactivations), 1, "deactivated");
    assert_eq!(probe(|state| state.drops), 0, "but left to leak");
    assert_eq!(thread_faults(), faults, "a host's right, not a fault");
}

/// An activation that goes on in freed memory shows only under Miri.
#[test]
fn a_destroy_inside_an_activation_leaks_what_the_activation_still_uses() {
    let table = plugin::<Probe>();
    let stereo = HaptoLayout {
        inputs: 2,
        outputs: 2,
    };
    // SAFETY: `create` takes a null host as one with no callbacks, and the
    // activation is a call on the live instance it answered, on its main
    // thread. Nothing calls into the instance after it.
    let activated = unsafe {
        let instance = (table.create)(std::ptr::null());
        probe(|state| state.destroy_in_activate = Some(instance));
        (table.activate)(instance, 48_000.0, 64, stereo)
    };
    assert!(activated, "the activation went on");
    assert_eq!(probe(|state| state.drops), 0, "in an instance that leaked");
}

#[test]
fn the_saved_block_round_trips_and_a_stranger_changes_nothing() {
    let host = TestHost::<Probe>::new();
    host.set(GAIN, 0.75);
    host.set(MODE, 1.0);
    let saved = host.save().expect("a block");
    let json: serde_json::Value = serde_json::from_slice(&saved).expect("JSON");
    assert_eq!(json["parameters"]["gain"], 12.0);
    assert_eq!(json["parameters"]["mode"], 2);
    host.set(GAIN, 0.0);
    assert_eq!(host.load(&saved), Ok(()));
    assert_eq!(host.get(GAIN), 0.75);
    assert_eq!(host.load(b"not a block"), Err(Refused), "not one");
    assert_eq!(host.load(b""), Err(Refused), "nor is nothing");
    assert_eq!(host.get(GAIN), 0.75, "and neither changed anything");
}

#[test]
fn null_pointers_are_answered_not_followed() {
    let table = plugin::<Probe>();
    let null = std::ptr::null_mut::<HaptoInstance>();
    let faults = thread_faults();
    let mut info = HaptoParamInfo {
        key: HaptoStr::new(""),
        name: HaptoStr::new(""),
        unit: HaptoStr::new(""),
        group: HaptoStr::new(""),
        host_id: 0,
        kind: 0,
        steps: 0,
        flags: 0,
        default_normalized: 0.0,
    };
    let block = HaptoProcess {
        input_count: 2,
        output_count: 2,
        frames: 64,
        ..HaptoProcess::NONE
    };
    let stereo = HaptoLayout {
        inputs: 2,
        outputs: 2,
    };
    // SAFETY: every call with a null instance, which each must refuse.
    unsafe {
        assert_eq!((table.param_count)(null), 0);
        assert!(!(table.param_info)(null, 0, &mut info));
        assert_eq!((table.get)(null, 0), 0.0);
        (table.set)(null, 0, 1.0);
        assert_eq!((table.text)(null, 0, 0.5, std::ptr::null_mut(), 8), 0);
        assert!(!(table.activate)(null, 48_000.0, 64, stereo));
        (table.deactivate)(null);
        (table.idle)(null);
        assert_eq!((table.latency)(null), 0);
        assert!(!(table.save)(null, std::ptr::null_mut(), None));
        assert!(!(table.load)(null, std::ptr::null(), 0));
        (table.reset)(null);
        assert_eq!((table.process)(null, &block), STATUS_CONTINUE);
        (table.destroy)(null);
        assert!(!(table.layout)(0, std::ptr::null_mut()));
    }
    let host = running(64);
    // SAFETY: a live instance with null arguments, which it must refuse.
    unsafe {
        assert!(!(table.param_info)(
            host.instance(),
            0,
            std::ptr::null_mut()
        ));
        assert!(!(table.save)(host.instance(), std::ptr::null_mut(), None));
        assert!(!(table.load)(host.instance(), std::ptr::null(), 4));
        let text = HaptoStr {
            data: std::ptr::null(),
            length: 3,
        };
        let mut normalized = 0.0;
        assert!(!(table.parse)(host.instance(), GAIN, text, &mut normalized));
        assert_eq!((table.process)(host.instance(), std::ptr::null()), 0);
        // A block with no channel lists plays nothing and writes nowhere.
        assert_eq!((table.process)(host.instance(), &block), STATUS_CONTINUE);
    }
    assert_eq!(thread_faults(), faults);
}

#[test]
#[cfg_attr(miri, ignore = "it reads the header's text, which runs no unsafe code")]
fn the_header_declares_every_struct_and_asserts_its_layout() {
    let text = header();
    assert!(text.starts_with("// hapto.h"));
    assert!(text.contains("#define HAPTO_ABI_VERSION 6u"));
    assert!(text.contains("#define HAPTO_TAIL_INFINITE 4294967295u"));
    assert!(text.contains("const HaptoPlugin* hapto_plugin(void);"));
    // An array spells its length after the name, as C declares one.
    assert!(text.contains("    uint32_t words[4];"));
    for item in super::abi::structs() {
        assert!(
            text.contains(&format!("typedef struct {} {{", item.name)),
            "{}",
            item.name
        );
        assert!(text.contains(&format!(
            "HAPTO_LAYOUT(sizeof({}) == {});",
            item.name, item.size
        )));
        let mut last = None;
        for field in &item.fields {
            assert!(
                last.is_none_or(|offset| field.offset > offset),
                "{}.{} in order",
                item.name,
                field.name
            );
            last = Some(field.offset);
            assert!(
                field.declaration.contains(field.name),
                "{}: {}",
                field.name,
                field.declaration
            );
        }
    }
    assert!(
        text.contains(
            "    uint32_t (*process)(HaptoInstance* instance, const HaptoProcess* block);"
        )
    );
    assert_eq!(
        std::mem::size_of::<super::HaptoPlugin>(),
        8 * 21,
        "a version, padded, then 20 calls"
    );
}

#[test]
#[cfg_attr(miri, ignore = "it reads the header's text, which runs no unsafe code")]
fn the_header_s_waits_are_the_loan_wait_s_and_the_main_thread_s_own() {
    // The header states each wait in words a C user can read, so no duration
    // it names may drift from the constant that Hapto waits for, however it
    // is written.
    let loan = crate::engine::LOAN_WAIT.as_secs_f64() * 1000.0;
    // The constant is built on macOS alone, but the header names the wait on
    // every system.
    let main_thread = 2000.0;
    #[cfg(target_os = "macos")]
    assert_eq!(
        crate::main_thread::PATIENCE.as_secs_f64() * 1000.0,
        main_thread
    );
    let named = durations_in_ms(&header());
    let names = |wait: f64| named.iter().any(|ms| (ms - wait).abs() < 1e-9);
    assert!(names(loan) && names(main_thread), "it names {named:?} ms");
    assert!(
        named.iter().all(|ms| [loan, main_thread]
            .iter()
            .any(|wait| (ms - wait).abs() < 1e-9)),
        "the header names {named:?} ms; the waits are {loan} and {main_thread} ms"
    );
}

#[test]
fn a_duration_is_read_however_it_is_written() {
    for written in [
        "up to 50 ms,",
        "50ms",
        "50-ms",
        "50 msec",
        "50 milliseconds",
        "fifty milliseconds",
        "fifty ms",
        "0.05 s",
        "0.05 seconds",
        "up to 50\n    // ms, and",
    ] {
        assert_eq!(durations_in_ms(written), [50.0], "{written:?}");
    }
    assert_eq!(durations_in_ms("twenty-five ms"), [25.0]);
    assert_eq!(durations_in_ms("one hundred milliseconds"), [100.0]);
    assert_eq!(durations_in_ms("1 second, then 2 ms"), [1000.0, 2.0]);
    for none in [
        "about 60 times a second",
        "C11's layout",
        "uint32_t frames",
        "HAPTO_MAX_FRAMES",
    ] {
        assert_eq!(durations_in_ms(none), Vec::<f64>::new(), "{none:?}");
    }
}

/// Every duration `text` names, in milliseconds. A duration is a number,
/// in digits or in words, then a unit of milliseconds or seconds, apart
/// from it by nothing, spaces or a hyphen: "50 ms", "50ms", "fifty
/// milliseconds", "0.05 s". A comment's line breaks count as spaces.
fn durations_in_ms(text: &str) -> Vec<f64> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let prose = text
        .lines()
        .map(|line| line.trim().trim_start_matches("//").trim())
        .collect::<Vec<_>>()
        .join(" ");
    // Each word or number, and whether only spaces or a hyphen part it from
    // the one before.
    let mut tokens: Vec<(String, bool)> = Vec::new();
    let (mut token, mut joined) = (String::new(), true);
    let chars: Vec<char> = prose.chars().collect();
    for (at, &c) in chars.iter().enumerate() {
        let digit = |c: char| c.is_ascii_digit();
        let in_number = digit(c)
            || (c == '.' && token.chars().all(digit) && !token.is_empty())
                && chars.get(at + 1).copied().is_some_and(digit);
        let continues = !token.is_empty()
            && if token.starts_with(digit) {
                in_number
            } else {
                c.is_alphabetic()
            };
        if continues {
            token.push(c);
            continue;
        }
        if !token.is_empty() {
            tokens.push((std::mem::take(&mut token).to_lowercase(), joined));
            joined = true;
        }
        if in_number || c.is_alphabetic() {
            token.push(c);
        } else if c != ' ' && c != '-' {
            joined = false;
        }
    }
    if !token.is_empty() {
        tokens.push((token.to_lowercase(), joined));
    }

    let mut found = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        // A number in digits, or the longest run of number words.
        let (mut value, mut next) = (None, at);
        if let Ok(number) = tokens[at].0.parse::<f64>() {
            (value, next) = (Some(number), at + 1);
        } else {
            let mut spelled = 0.0;
            while let Some((word, _)) = tokens.get(next).filter(|(_, joined)| next == at || *joined)
            {
                if let Some(one) = ONES.iter().position(|one| one == word) {
                    spelled += one as f64;
                } else if let Some(ten) = TENS.iter().position(|ten| ten == word) {
                    spelled += 10.0 * (ten + 2) as f64;
                } else if word == "hundred" && next > at {
                    spelled *= 100.0;
                } else {
                    break;
                }
                next += 1;
            }
            if next > at {
                value = Some(spelled);
            }
        }
        let scale = tokens
            .get(next)
            .filter(|(_, joined)| *joined)
            .and_then(|(unit, _)| match unit.as_str() {
                "ms" | "msec" | "msecs" | "millisecond" | "milliseconds" => Some(1.0),
                "s" | "sec" | "secs" | "second" | "seconds" => Some(1000.0),
                _ => None,
            });
        if let (Some(value), Some(scale)) = (value, scale) {
            found.push(value * scale);
        }
        at = next.max(at + 1);
    }
    found
}

#[test]
fn the_juce_settings_name_the_plugin() {
    let text = juce_settings::<Probe>("the probe");
    assert!(text.contains("Generated by `cargo xtask gen` from the probe."));
    for line in [
        "set(HAPTO_PLUGIN_NAME \"Probe\")",
        "set(HAPTO_PLUGIN_DESCRIPTION \"A \\\"probe\\\"\")",
        "set(HAPTO_PLUGIN_VERSION \"1.2.3\")",
        "set(HAPTO_PLUGIN_ID \"dev.hapto.probe\")",
        "set(HAPTO_PLUGIN_CODE \"prob\")",
        "set(HAPTO_PLUGIN_MANUFACTURER_CODE \"Hapt\")",
        "set(HAPTO_PLUGIN_IS_SYNTH FALSE)",
        "set(HAPTO_PLUGIN_MIDI_INPUT FALSE)",
        "set(HAPTO_PLUGIN_VST3_CATEGORIES \"Fx\" \"EQ\" \"Pitch Shift\")",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
}

#[test]
#[cfg_attr(miri, ignore = "it reads the header's text, which runs no unsafe code")]
fn the_header_spells_each_type_as_c_does() {
    use super::abi::CType;
    assert_eq!(
        <*const *const f32>::declare("inputs", &[]),
        "const float* const* inputs"
    );
    assert_eq!(
        <*const *mut f32>::declare("outputs", &[]),
        "float* const* outputs"
    );
    assert_eq!(<*mut HaptoInstance>::declare("", &[]), "HaptoInstance*");
    assert_eq!(
        <unsafe extern "C" fn(*mut HaptoInstance, u32, f64)>::declare(
            "set",
            &["instance", "index", "normalized"]
        ),
        "void (*set)(HaptoInstance* instance, uint32_t index, double normalized)"
    );
    assert_eq!(
        <unsafe extern "C" fn() -> u32>::declare("count", &[]),
        "uint32_t (*count)(void)"
    );
    assert_eq!(
        <Option<super::WriteFn>>::declare("write", &[]),
        "void (*write)(void*, const uint8_t*, size_t)"
    );
    let text = header();
    assert!(text.contains(
        "    bool (*save)(HaptoInstance* instance, void* context, void (*write)(void*, const uint8_t*, size_t));"
    ));
    assert!(text.contains("    const char* data;"));
}

#[test]
fn deactivation_takes_the_processor_back_and_reads_the_answers() {
    let host = running(8);
    probe(|state| {
        state.latency = 32;
        state.tail = Some(Tail::Infinite);
    });
    host.deactivate();
    assert_eq!(probe(|state| state.deactivations), 1);
    assert_eq!(
        (host.latency(), host.tail()),
        (0, TAIL_INFINITE),
        "the tail read at deactivation, the latency the activation's"
    );
    probe(|state| state.tail = Some(Tail::None));
    host.idle();
    assert_eq!((host.latency(), host.tail()), (32, TAIL_NONE));
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_LATENCY)]);
    probe(|state| state.tail = Some(Tail::Frames(7)));
    host.idle();
    assert_eq!(host.tail(), 7);
    assert_eq!(host.activate(48_000.0, 8, Width::STEREO), Ok(()));
    assert_eq!(
        probe(|state| state.deactivations),
        1,
        "nothing to hand back"
    );
    assert_eq!(host.destroy(), [], "no gesture was open");
    assert_eq!(
        probe(|state| state.deactivations),
        2,
        "destroy hands the processor back through the plugin"
    );
}

#[test]
fn an_activation_drops_a_reset_asked_of_the_processor_it_replaces() {
    let host = running(8);
    host.reset();
    assert_eq!(
        host.activate(48_000.0, 8, Width::STEREO),
        Ok(()),
        "a fresh processor"
    );
    let mut left = [0.0f32; 8];
    host.process_in_place(&mut [&mut left], 8);
    assert_eq!(probe(|state| state.resets), 0, "nothing to clear");
}

#[test]
fn every_status_reaches_the_host() {
    let host = running(8);
    let mut left = [0.0f32; 8];
    for (status, code) in [
        (Status::Continue, STATUS_CONTINUE),
        (Status::ContinueIfNotQuiet, STATUS_CONTINUE_IF_NOT_QUIET),
        (Status::Tail, STATUS_TAIL),
        (Status::Sleep, STATUS_SLEEP),
    ] {
        probe(|state| state.status = Some(status));
        assert_eq!(
            host.process_in_place(&mut [&mut left], 8),
            code,
            "{status:?}"
        );
    }
}

/// The probe as an instrument that takes MIDI and sends none: no input, or
/// a mono one.
struct Instrument(Probe);

impl Plugin for Instrument {
    const INFO: PluginInfo = PluginInfo {
        category: Category::Instrument,
        features: &[Feature::Synthesizer],
        layouts: &[Width::new(0, 2), Width::new(1, 2)],
        midi_input: true,
        midi_output: false,
        ..Probe::INFO
    };
    type Params = Table;
    type Processor = ProbeProcessor;

    fn new(params: Table, parts: Parts) -> Self {
        Instrument(Probe::new(params, parts))
    }

    fn idle(&mut self) {
        self.0.idle();
    }

    fn activate(&mut self, setup: &ProcessSetup) -> ProbeProcessor {
        self.0.activate(setup)
    }
}

#[test]
fn an_instrument_plays_with_no_input_or_a_narrower_one() {
    let host = TestHost::<Instrument>::new();
    assert_eq!(host.layouts(), [Width::new(0, 2), Width::new(1, 2)]);
    assert_eq!(
        host.activate(48_000.0, 8, Width::STEREO),
        Err(Refused),
        "not a listed layout"
    );
    assert_eq!(host.activate(48_000.0, 8, Width::new(0, 2)), Ok(()));
    let setup = probe(|state| state.setups[0]);
    assert_eq!(setup.layout, Width::new(0, 2));
    assert_eq!(setup.max_events, crate::engine::EVENTS, "it takes MIDI");
    host.set(GAIN, 0.75);
    let (mut left, mut right) = ([9.0f32; 8], [9.0f32; 8]);
    host.process(&[], &mut [&mut left, &mut right], 8);
    assert_eq!((left, right), ([12.0; 8], [12.0; 8]), "from silence");

    assert_eq!(host.activate(48_000.0, 8, Width::new(1, 2)), Ok(()));
    let input = [1.0f32; 8];
    host.process(&[&input], &mut [&mut left, &mut right], 8);
    assert_eq!(
        (left, right),
        ([13.0; 8], [12.0; 8]),
        "the second channel starts silent"
    );
    let settings = juce_settings::<Instrument>("the instrument");
    for line in [
        "set(HAPTO_PLUGIN_IS_SYNTH TRUE)",
        "set(HAPTO_PLUGIN_MIDI_INPUT TRUE)",
        "set(HAPTO_PLUGIN_MIDI_OUTPUT FALSE)",
        "set(HAPTO_PLUGIN_VST3_CATEGORIES \"Instrument\" \"Synth\")",
    ] {
        assert!(settings.contains(line), "{line}\n{settings}");
    }
}

/// A processor in a typed layout of one channel in and two out: it sends
/// its input out on both.
struct Spreads;

impl Processor for Spreads {
    type Layout = MonoToStereo;

    fn process(&mut self, mut block: Block<'_, MonoToStereo>) -> Status {
        for [left, right] in block.audio.frames_mut() {
            *right += *left;
        }
        Status::Continue
    }
}

/// A plugin around [`Spreads`], whose typed layout says its width: its
/// info lists none.
struct Typed;

impl Plugin for Typed {
    const INFO: PluginInfo = PluginInfo {
        layouts: &[],
        ..Probe::INFO
    };
    type Params = Table;
    type Processor = Spreads;

    fn new(_: Table, _: Parts) -> Self {
        Typed
    }

    fn activate(&mut self, _: &ProcessSetup) -> Spreads {
        Spreads
    }
}

#[test]
fn a_typed_bus_wider_out_than_in_plays_at_its_own_width() {
    let host = TestHost::<Typed>::new();
    assert_eq!(host.layouts(), [Width::new(1, 2)], "none listed");
    assert_eq!(
        host.activate(48_000.0, 8, Width::STEREO),
        Err(Refused),
        "not the bus's width"
    );
    assert_eq!(host.activate(48_000.0, 8, Width::new(1, 2)), Ok(()));
    let input = [0.5f32; 8];
    let (mut left, mut right) = ([9.0f32; 8], [9.0f32; 8]);
    host.process(&[&input], &mut [&mut left, &mut right], 8);
    assert_eq!(
        (left, right),
        ([0.5; 8], [0.5; 8]),
        "its audio holds two channels, the second silent on entry"
    );
}

/// A host whose callbacks record their names and can re-enter the instance:
/// tick it again from `begin_edit`, or destroy it from either edit
/// callback.
struct Reentrant {
    instance: Cell<*mut HaptoInstance>,
    calls: RefCell<Vec<&'static str>>,
    nest_on_begin: bool,
    destroy_on: &'static str,
}

impl Reentrant {
    /// The test's host from a callback's context.
    ///
    /// # Safety
    ///
    /// `context` points to a `Reentrant` that outlives `'a`, shared only
    /// through `&` references.
    unsafe fn from<'a>(context: *mut c_void) -> &'a Reentrant {
        // SAFETY: the caller's contract.
        unsafe { &*context.cast::<Reentrant>() }
    }

    fn heard(&self, call: &'static str) {
        self.calls.borrow_mut().push(call);
        if self.destroy_on == call {
            let instance = self.instance.replace(std::ptr::null_mut());
            if !instance.is_null() {
                // SAFETY: the instance this test made, destroyed on its main
                // thread from inside its own tick.
                unsafe { (plugin::<Probe>().destroy)(instance) };
            }
        }
    }

    fn host(&self) -> HaptoHost {
        HaptoHost {
            context: std::ptr::from_ref::<Reentrant>(self)
                .cast_mut()
                .cast::<c_void>(),
            begin_edit: Some(reentrant_begin),
            perform_edit: Some(reentrant_perform),
            end_edit: Some(reentrant_end),
            restart: Some(reentrant_restart),
            ..HaptoHost::NONE
        }
    }
}

unsafe extern "C" fn reentrant_begin(context: *mut c_void, _index: u32) {
    // SAFETY: the context is the test's `Reentrant`.
    let host = unsafe { Reentrant::from(context) };
    if host.nest_on_begin {
        let instance = host.instance.get();
        // SAFETY: the live instance, ticked again on its main thread from
        // inside its own tick, as a host's nested message loop would.
        unsafe { (plugin::<Probe>().idle)(instance) };
    }
    host.heard("begin");
}

unsafe extern "C" fn reentrant_perform(context: *mut c_void, _index: u32, _normalized: f64) {
    // SAFETY: as above.
    unsafe { Reentrant::from(context) }.heard("perform");
}

unsafe extern "C" fn reentrant_end(context: *mut c_void, _index: u32) {
    // SAFETY: as above.
    unsafe { Reentrant::from(context) }.heard("end");
}

unsafe extern "C" fn reentrant_restart(context: *mut c_void, _flags: u32) {
    // SAFETY: as above.
    unsafe { Reentrant::from(context) }.heard("restart");
}

/// Creates and activates the probe with `host`'s callbacks, queues an edit
/// and a latency change, and ticks it once.
fn tick_once_with(host: &Reentrant) {
    let table = plugin::<Probe>();
    let callbacks = host.host();
    // SAFETY: `callbacks` is readable for `create`, its callbacks never
    // unwind, and its context, the test's host, outlives the instance; every
    // later call is on the instance `create` answered, on its main thread.
    unsafe {
        let instance = (table.create)(&callbacks);
        host.instance.set(instance);
        let stereo = HaptoLayout {
            inputs: 2,
            outputs: 2,
        };
        assert!((table.activate)(instance, 48_000.0, 64, stereo));
        probe(|state| {
            state.edit = Some(("gain", 6.0));
            state.latency = 16;
        });
        (table.idle)(instance);
    }
}

#[test]
fn a_destroy_inside_a_tick_ends_the_ticks_calls_to_the_host() {
    let faults = thread_faults();
    let host = Box::new(Reentrant {
        instance: Cell::new(std::ptr::null_mut()),
        calls: RefCell::new(Vec::new()),
        nest_on_begin: false,
        destroy_on: "begin",
    });
    tick_once_with(&host);
    assert!(host.instance.get().is_null(), "destroyed in the tick");
    assert_eq!(
        *host.calls.borrow(),
        ["begin"],
        "no edit or restart after the destroy, whose host may be gone"
    );
    assert_eq!(probe(|state| state.deactivations), 1, "deactivated");
    assert_eq!(probe(|state| state.drops), 0, "but left to leak");
    assert_eq!(thread_faults(), faults);
}

#[test]
fn a_tick_nested_inside_a_tick_does_nothing() {
    let faults = thread_faults();
    let host = Box::new(Reentrant {
        instance: Cell::new(std::ptr::null_mut()),
        calls: RefCell::new(Vec::new()),
        nest_on_begin: true,
        destroy_on: "perform",
    });
    tick_once_with(&host);
    assert_eq!(probe(|state| state.idles), 1, "the nested tick did nothing");
    assert!(host.instance.get().is_null(), "destroyed in the outer tick");
    assert_eq!(
        probe(|state| state.drops),
        0,
        "left to leak, since the outer tick was still running"
    );
    assert_eq!(*host.calls.borrow(), ["begin", "perform"]);
    assert_eq!(thread_faults(), faults);
}

#[test]
fn the_juce_settings_refuse_keys_whose_juce_ids_collide() {
    const COLLIDING: &[ParamDecl] = &[
        ParamDecl::new("Aa", PARAMS[0].name, PARAMS[0].kind, PARAMS[0].default),
        ParamDecl::new("BB", PARAMS[0].name, PARAMS[0].kind, PARAMS[0].default),
    ];
    struct Collide;
    impl Params for Collide {
        fn declare(p: &mut Declarer) -> Self {
            p.extend(COLLIDING.iter().copied());
            Collide
        }
    }
    struct Colliding;
    impl Plugin for Colliding {
        const INFO: PluginInfo = Probe::INFO;
        type Params = Collide;
        type Processor = ProbeProcessor;
        fn new(_: Collide, _: Parts) -> Self {
            unreachable!("never created")
        }
        fn activate(&mut self, _: &ProcessSetup) -> ProbeProcessor {
            unreachable!("never created")
        }
    }
    let refused = std::panic::catch_unwind(|| juce_settings::<Colliding>("colliding keys"));
    let message = refused.expect_err("refused");
    let message = message
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(message.contains("\"BB\""), "{message}");
}

#[test]
fn the_juce_settings_refuse_a_midi_controllers_id_only_for_midi_input() {
    // A key whose JUCE id is the first of the MIDI controller parameters
    // JUCE adds for a plugin that takes MIDI input.
    const CONTROLLER: &[ParamDecl] = &[ParamDecl::new(
        "cc.bfgmpdl",
        PARAMS[0].name,
        PARAMS[0].kind,
        PARAMS[0].default,
    )];
    struct Controller;
    impl Params for Controller {
        fn declare(p: &mut Declarer) -> Self {
            p.extend(CONTROLLER.iter().copied());
            Controller
        }
    }
    struct Keyed<const MIDI_INPUT: bool>;
    impl<const MIDI_INPUT: bool> Plugin for Keyed<MIDI_INPUT> {
        const INFO: PluginInfo = PluginInfo {
            midi_input: MIDI_INPUT,
            ..Probe::INFO
        };
        type Params = Controller;
        type Processor = ProbeProcessor;
        fn new(_: Controller, _: Parts) -> Self {
            unreachable!("never created")
        }
        fn activate(&mut self, _: &ProcessSetup) -> ProbeProcessor {
            unreachable!("never created")
        }
    }
    let settings = juce_settings::<Keyed<false>>("no MIDI input");
    assert!(settings.contains("set(HAPTO_PLUGIN_MIDI_INPUT FALSE)"));
    let refused = std::panic::catch_unwind(|| juce_settings::<Keyed<true>>("MIDI input"));
    let message = refused.expect_err("refused");
    let message = message
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(message.contains("MIDI controller"), "{message}");
}

/// A plugin with no state but its parameter set, whose processor passes
/// audio through; `Send`, since it drops its parts, so its instance is lent
/// to any thread.
struct Mover(Arc<ParamSet>);

struct Through;

impl Processor for Through {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }
}

impl Plugin for Mover {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, parts: Parts) -> Self {
        Mover(Arc::clone(parts.set()))
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        Through
    }
}

/// The same plugin holding an `Rc`, so not `Send`: it may not leave the
/// thread that made it.
struct Fixed(Mover, std::marker::PhantomData<std::rc::Rc<()>>);

impl Plugin for Fixed {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(params: Table, parts: Parts) -> Self {
        Fixed(Mover::new(params, parts), std::marker::PhantomData)
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Through {
        self.0.activate(setup)
    }
}

#[test]
fn an_unbound_instance_holds_no_driver_and_no_timer() {
    let unbound = Instance::<Mover>::new_unbound(None, &crate::engine::LOAN_WAIT);
    assert!(
        !unbound.main().expect("lent here").holds_on_thread(),
        "what is not Send stays out of state that moves between threads"
    );
    assert_eq!(unbound.release(), crate::engine::Release::Free);
    let bound = Instance::<Fixed>::new(None);
    assert!(bound.main().expect("bound here").holds_on_thread());
    assert_eq!(bound.release(), crate::engine::Release::Free);
}

#[test]
#[should_panic(expected = "create answered null")]
fn a_test_host_made_as_the_export_makes_it_meets_the_refusal_of_a_send_plugin() {
    // `TestHost::new` binds this plugin to its thread, where its learn works
    // (the test below), so only the export's own table shows the refusal.
    let _refused = crate::cabi_test_host!(SendLearner);
}

/// Turns learn on and drops its parts, so it is `Send`.
struct SendLearner;

impl Plugin for SendLearner {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, mut parts: Parts) -> Self {
        parts.midi_learn(hapto_learn::Config::default());
        SendLearner
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        Through
    }
}

#[test]
fn the_c_interface_refuses_a_send_plugin_whose_dropped_parts_have_work() {
    written();
    // The table that `export_cabi!` picks for a `Send` plugin, as the JUCE
    // adapter calls it.
    let table = super::plugin_moving::<SendLearner>();
    // SAFETY: the table's own entry point, with no host, which it allows.
    let instance = unsafe { (table.create)(std::ptr::null()) };
    assert!(instance.is_null(), "the instance is refused");
    let lines = written();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Keep the `Parts` in a field")),
        "the line says what to change: {lines:?}"
    );
    // Bound to its thread, as a plugin that keeps its parts is, the same
    // plugin's learn works.
    let bound = Instance::<SendLearner>::new(None);
    let main = bound.main().expect("bound here");
    assert!(bound.activate(&main, crate::engine::Setup::FALLBACK, Width::STEREO));
    drop(main);
    assert_eq!(
        bound.holds_learn_audio(),
        Some(true),
        "the driver keeps the parts"
    );
    assert_eq!(bound.release(), crate::engine::Release::Free);
}

#[test]
fn learn_undo_a_saved_value_or_a_parameter_made_at_run_time_is_work_for_a_tick() {
    let parts = || {
        Parts::for_plugin::<SendLearner>()
            .expect("valid declarations")
            .1
    };
    let has_work = |parts: &Parts| crate::Driver::of(parts).has_work();
    assert!(!has_work(&parts()), "nothing turned on");
    let mut learn = parts();
    learn.midi_learn(hapto_learn::Config::default());
    assert!(has_work(&learn), "learn");
    let mut undo = parts();
    let _history = undo.undo(hapto_undo::Bound::default());
    assert!(has_work(&undo), "undo");
    let mut saved = parts();
    let _label = saved
        .saved_value("label", String::from("Untitled"))
        .expect("a free key");
    assert!(has_work(&saved), "a saved value");
    let made = parts();
    let _trim = made.add(
        "",
        hapto_params::FloatDecl::new("trim", "Trim", 0.0..=1.0, 1.0),
    );
    assert!(has_work(&made), "a parameter made at run time");
}

/// Turns learn on, so each activation takes learn's audio side.
struct Learner;

impl Plugin for Learner {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, mut parts: Parts) -> Self {
        parts.midi_learn(hapto_learn::Config::default());
        Learner
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        Through
    }
}

#[test]
fn a_release_refused_on_another_thread_drops_learn_s_audio_side_there() {
    let instance = Instance::<Learner>::new(None);
    let main = instance.main().expect("bound here");
    assert!(instance.activate(&main, crate::engine::Setup::FALLBACK, Width::STEREO));
    drop(main);
    assert_eq!(instance.holds_learn_audio(), Some(true));
    let release = std::thread::scope(|scope| scope.spawn(|| instance.release()).join())
        .expect("released there, the host not aborted");
    assert_eq!(release, crate::engine::Release::Leak);
    assert_eq!(
        instance.holds_learn_audio(),
        None,
        "dropped with the processor, inside the release's guard"
    );
    assert_eq!(
        instance.faults(),
        1,
        "the refused release, and nothing else"
    );
    // The plugin may not drop off its thread, so it leaks, as a shell
    // leaks it.
    Box::leak(instance);
}

thread_local! {
    /// The instance [`Busy`] has its host load into and tick from inside its
    /// activation.
    static BUSY: Cell<*mut HaptoInstance> = const { Cell::new(std::ptr::null_mut()) };
    /// What [`Busy`]'s participant holds, and how many idles it had.
    static BUSY_ZOOM: Rc<RefCell<Option<Json>>> = Rc::default();
    static BUSY_IDLES: Cell<u32> = const { Cell::new(0) };
}

/// Holds what a restore hands it.
struct Restored(Rc<RefCell<Option<Json>>>);

impl hapto_session::Participant for Restored {
    fn capture(&self) -> hapto_session::Section {
        self.0.borrow().clone().unwrap_or(Json::Null)
    }

    fn apply(
        &mut self,
        section: Option<&hapto_session::Section>,
    ) -> Result<(), hapto_session::ApplyError> {
        *self.0.borrow_mut() = section.cloned();
        Ok(())
    }
}

/// Keeps a participant, and has its host load a block and tick it from
/// inside its activation, as a host's nested message loop would.
struct Busy {
    _participant: Rc<RefCell<Restored>>,
    _registration: hapto_session::Registration,
}

impl Plugin for Busy {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, parts: Parts) -> Self {
        let participant = Rc::new(RefCell::new(Restored(BUSY_ZOOM.with(Rc::clone))));
        let registration = parts
            .session()
            .register("zoom", &participant)
            .expect("registered");
        Busy {
            _participant: participant,
            _registration: registration,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        // The load comes here, after the activation ticked the parts
        // itself, so only the nested tick could apply it.
        let block = br#"{"haptoStateVersion": 1, "parameters": {}, "extra": {"zoom": 2}}"#;
        // SAFETY: the live instance the test made, loaded into and ticked on
        // its main thread from inside one of its own calls, as the header
        // lets a host's nested message loop; `block` is valid for the call.
        unsafe {
            assert!((plugin::<Busy>().load)(
                BUSY.get(),
                block.as_ptr(),
                block.len()
            ));
            (plugin::<Busy>().idle)(BUSY.get());
        }
        Through
    }

    fn idle(&mut self) {
        BUSY_IDLES.with(|idles| idles.set(idles.get() + 1));
    }
}

#[test]
fn a_tick_while_the_plugin_is_busy_skips_hapto_s_tick_and_its_idle() {
    let host = TestHost::<Busy>::new();
    BUSY.set(host.instance());
    assert_eq!(host.activate(48_000.0, 64, Width::STEREO), Ok(()));
    assert_eq!(BUSY_IDLES.with(Cell::get), 0, "the nested tick ran no idle");
    assert_eq!(
        BUSY_ZOOM.with(|zoom| zoom.borrow().clone()),
        None,
        "nor Hapto's tick, which would have applied the load"
    );
    host.idle();
    assert_eq!(BUSY_IDLES.with(Cell::get), 1);
    assert_eq!(
        BUSY_ZOOM.with(|zoom| zoom.borrow().clone()),
        Some(Json::from(2))
    );
    assert_eq!(host.faults(), 0);
}

thread_local! {
    /// The instance [`SelfActivating`] loads into and activates from inside its
    /// first idle, and what that activation answered.
    static SELF_ACTIVATING: Cell<*mut HaptoInstance> = const { Cell::new(std::ptr::null_mut()) };
    static SELF_ACTIVATING_ACTIVATED: Cell<Option<bool>> = const { Cell::new(None) };
    /// What [`SelfActivating`]'s participant holds.
    static SELF_ACTIVATING_ZOOM: Rc<RefCell<Option<Json>>> = Rc::default();
}

/// Keeps a participant, and has its host load a block and activate it from
/// inside its first idle, as a host's nested message loop would.
struct SelfActivating {
    _participant: Rc<RefCell<Restored>>,
    _registration: hapto_session::Registration,
}

impl Plugin for SelfActivating {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, parts: Parts) -> Self {
        let participant = Rc::new(RefCell::new(Restored(SELF_ACTIVATING_ZOOM.with(Rc::clone))));
        let registration = parts
            .session()
            .register("zoom", &participant)
            .expect("registered");
        SelfActivating {
            _participant: participant,
            _registration: registration,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        Through
    }

    fn idle(&mut self) {
        if SELF_ACTIVATING_ACTIVATED.get().is_some() {
            return;
        }
        let block = br#"{"haptoStateVersion": 1, "parameters": {}, "extra": {"zoom": 2}}"#;
        let stereo = HaptoLayout {
            inputs: 2,
            outputs: 2,
        };
        let table = plugin::<SelfActivating>();
        // SAFETY: the live instance the test made, loaded into and activated
        // on its main thread from inside one of its own calls, as the header
        // lets a host's nested message loop; `block` is valid for the call.
        let activated = unsafe {
            assert!((table.load)(
                SELF_ACTIVATING.get(),
                block.as_ptr(),
                block.len()
            ));
            (table.activate)(SELF_ACTIVATING.get(), 48_000.0, 64, stereo)
        };
        SELF_ACTIVATING_ACTIVATED.set(Some(activated));
    }
}

#[test]
fn an_activation_refused_while_the_plugin_is_busy_ticks_no_parts() {
    let host = TestHost::<SelfActivating>::new();
    SELF_ACTIVATING.set(host.instance());
    host.expect_faults(1);
    host.idle();
    assert_eq!(
        SELF_ACTIVATING_ACTIVATED.get(),
        Some(false),
        "refused: the plugin is inside its idle"
    );
    assert_eq!(
        SELF_ACTIVATING_ZOOM.with(|zoom| zoom.borrow().clone()),
        None,
        "and the parts were not ticked from inside the plugin's own call"
    );
    host.idle();
    assert_eq!(
        SELF_ACTIVATING_ZOOM.with(|zoom| zoom.borrow().clone()),
        Some(Json::from(2)),
        "the next tick applies the load"
    );
    assert_eq!(host.faults(), 1);
}

/// Creates an instance from `table` on another thread, then activates and
/// destroys it on this one, and answers whether the activation took and the
/// faults counted here.
fn created_elsewhere_then_activated(table: &'static HaptoPlugin) -> (bool, u64) {
    let instance = std::thread::scope(|scope| {
        // SAFETY: `create` takes a null host as one with no callbacks.
        scope
            .spawn(|| Shared(unsafe { (table.create)(std::ptr::null()) }))
            .join()
            .expect("created on another thread")
    });
    let faults = thread_faults();
    let stereo = HaptoLayout {
        inputs: 2,
        outputs: 2,
    };
    // SAFETY: calls on the live instance `create` answered, with no other
    // call in flight; `destroy` is its last.
    let activated = unsafe {
        let activated = (table.activate)(instance.0, 48_000.0, 64, stereo);
        (table.destroy)(instance.0);
        activated
    };
    (activated, thread_faults() - faults)
}

#[test]
fn the_exported_table_lends_a_send_plugin_to_any_thread_and_keeps_any_other_where_it_was_made() {
    use super::BoundAtCreation as _;
    assert_eq!(
        created_elsewhere_then_activated(<super::Table<Mover>>::TABLE),
        (true, 0),
        "taken on any thread"
    );
    assert_eq!(
        created_elsewhere_then_activated(<super::Table<Fixed>>::TABLE),
        (false, 2),
        "bound where it was made: the activation and the destroy are refused here"
    );
}

#[test]
fn an_activation_with_no_block_size_takes_the_fallbacks() {
    let host = TestHost::<Probe>::new();
    assert_eq!(host.activate(96_000.0, 0, Width::STEREO), Ok(()));
    let setup = probe(|state| state.setups[0]);
    assert_eq!((setup.sample_rate, setup.max_frames), (96_000.0, 1024));
    assert_eq!(
        host.activate(48_000.0, crate::MAX_FRAMES, Width::STEREO),
        Ok(()),
        "at the limit"
    );
}

#[test]
fn an_activation_past_the_block_size_limit_builds_for_the_limit() {
    let host = TestHost::<Probe>::new();
    for promised in [crate::MAX_FRAMES + 1, u32::MAX as usize, usize::MAX] {
        assert_eq!(
            host.activate(48_000.0, promised, Width::STEREO),
            Ok(()),
            "{promised} frames"
        );
        let setup = probe(|state| state.setups.last().copied()).expect("built");
        assert_eq!(
            setup.max_frames,
            crate::MAX_FRAMES,
            "{promised} frames: longer blocks play in pieces"
        );
    }
}

#[test]
fn a_moving_plugin_takes_main_thread_calls_from_any_thread_however_many_ticks_ran() {
    // As JUCE's wrappers may call prepareToPlay off the message thread,
    // before the first tick or long after it.
    let host = TestHost::<Mover>::created_elsewhere();
    let (table, shared) = (host.table(), Shared(host.instance()));
    let elsewhere = || {
        std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let instance = shared;
                    let stereo = HaptoLayout {
                        inputs: 2,
                        outputs: 2,
                    };
                    // SAFETY: main-thread calls on the live instance, with no
                    // other call into it in flight.
                    unsafe {
                        (table.idle)(instance.0);
                        (table.activate)(instance.0, 48_000.0, 64, stereo)
                    }
                })
                .join()
                .expect("the other thread")
        })
    };
    assert!(elsewhere(), "taken before the first tick here");
    for _ in 0..100 {
        host.idle();
    }
    assert!(elsewhere(), "and after a hundred");
    assert_eq!(
        host.activate(48_000.0, 64, Width::STEREO),
        Ok(()),
        "and here"
    );
    assert_eq!(host.faults(), 0);
}

/// A call that holds the plugin until a test lets it go: `inside` opens once
/// it has the plugin, and `release` lets it finish.
struct Gates {
    inside: Latch,
    release: Latch,
}

impl Gates {
    fn new() -> Self {
        Gates {
            inside: Latch::new(1),
            release: Latch::new(1),
        }
    }
}

/// [`HeldActivation`]'s gates, and its ticks.
static ACTIVATION: LazyLock<Gates> = LazyLock::new(Gates::new);
static HELD_ACTIVATION_IDLES: AtomicU32 = AtomicU32::new(0);

/// A `Send` plugin whose activation holds the plugin until a test lets it
/// go.
struct HeldActivation(Mover);

impl Plugin for HeldActivation {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(params: Table, parts: Parts) -> Self {
        HeldActivation(Mover::new(params, parts))
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Through {
        ACTIVATION.inside.count_down();
        ACTIVATION.release.wait();
        self.0.activate(setup)
    }

    fn idle(&mut self) {
        HELD_ACTIVATION_IDLES.fetch_add(1, Ordering::Relaxed);
    }
}

/// The gates of each [`HeldTick`], by its number: one per test.
static TICKS: [LazyLock<Gates>; 3] = [
    LazyLock::new(Gates::new),
    LazyLock::new(Gates::new),
    LazyLock::new(Gates::new),
];
/// How many of each [`HeldTick`] dropped.
static HELD_TICK_DROPS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
/// How each [`HeldTick`] that [`watched`] makes waits for a loan, by its
/// number: up to [`PATIENCE`], counting each call that begins to wait.
static WAITS: [Watched; 3] = [const { Watched::new(PATIENCE) }; 3];

/// A table whose instances of [`HeldTick`] are bound to no thread, and wait
/// for a loan as `WAITS[GATE]` says. A test then meets a call while it
/// waits. The wait is long, since three threads must run before it runs
/// out, which the engine's own bound does not leave a loaded machine room
/// for.
fn watched<const GATE: usize>() -> &'static HaptoPlugin {
    const { &super::table::<HeldTick<GATE>>(create_watched::<GATE>) }
}

/// [`watched`]'s `create`.
///
/// # Safety
///
/// As [`HaptoPlugin::create`] and `hapto.h`'s pointer rules say.
unsafe extern "C" fn create_watched<const GATE: usize>(
    host: *const HaptoHost,
) -> *mut HaptoInstance {
    // SAFETY: the header's contract: `host` is null or valid for reading
    // one `HaptoHost` during this call, which copies it at once.
    let host = unsafe { host.as_ref() }.copied().unwrap_or(HaptoHost::NONE);
    let instance = Instance::<HeldTick<GATE>>::new_unbound(Some(Callbacks(host)), &WAITS[GATE]);
    Box::into_raw(instance).cast()
}

/// A `Send` plugin whose tick holds the plugin until a test lets it go.
struct HeldTick<const GATE: usize>(Mover);

impl<const GATE: usize> Drop for HeldTick<GATE> {
    fn drop(&mut self) {
        HELD_TICK_DROPS[GATE].fetch_add(1, Ordering::Relaxed);
    }
}

impl<const GATE: usize> Plugin for HeldTick<GATE> {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(params: Table, parts: Parts) -> Self {
        HeldTick(Mover::new(params, parts))
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Through {
        self.0.activate(setup)
    }

    fn idle(&mut self) {
        TICKS[GATE].inside.count_down();
        TICKS[GATE].release.wait();
    }
}

/// A main-thread activation of the instance behind `shared`, as a host's
/// own thread makes it.
fn activate_on(table: &'static HaptoPlugin, shared: Shared) -> bool {
    let stereo = HaptoLayout {
        inputs: 2,
        outputs: 2,
    };
    // SAFETY: a main-thread call on the live instance; the tests that make
    // it overlap it with another call on purpose.
    unsafe { (table.activate)(shared.0, 48_000.0, 64, stereo) }
}

#[test]
fn a_tick_while_an_activation_runs_elsewhere_skips_without_a_fault() {
    // JUCE's VST3 wrapper calls prepareToPlay from `setActive` on the host's
    // thread, holding no lock, while the adapter's timer ticks on the
    // message thread.
    let host = TestHost::<HeldActivation>::created_elsewhere();
    let (table, shared) = (host.table(), Shared(host.instance()));
    written();
    let activated = std::thread::scope(|scope| {
        let activation = scope.spawn(move || activate_on(table, shared));
        ACTIVATION.inside.wait();
        host.idle();
        ACTIVATION.release.count_down();
        activation.join().expect("the host's thread")
    });
    assert!(activated, "the activation ran whole");
    assert_eq!(
        HELD_ACTIVATION_IDLES.load(Ordering::Relaxed),
        0,
        "the tick skipped"
    );
    assert_eq!(host.faults(), 0, "and counted nothing");
    host.idle();
    assert_eq!(
        HELD_ACTIVATION_IDLES.load(Ordering::Relaxed),
        1,
        "the next tick runs"
    );
    assert_eq!(written(), Vec::<String>::new(), "and reports nothing");
}

/// Activates `host`'s instance on another thread once its tick, on this
/// one, has the plugin, and answers whether the activation took. The tick
/// lets go once the activation has its answer or, for an instance that
/// waits as `watched` says, once it waits for the plugin.
fn activated_during_a_tick<const GATE: usize>(
    host: &TestHost<HeldTick<GATE>>,
    watched: Option<&Watched>,
) -> bool {
    let (table, shared) = (host.table(), Shared(host.instance()));
    let returned = &AtomicBool::new(false);
    std::thread::scope(|scope| {
        let activation = scope.spawn(move || {
            TICKS[GATE].inside.wait();
            let activated = activate_on(table, shared);
            returned.store(true, Ordering::Release);
            activated
        });
        scope.spawn(move || {
            wait_until("the activation to wait or answer", || {
                returned.load(Ordering::Acquire)
                    || watched.is_some_and(|watched| watched.waits() > 0)
            });
            TICKS[GATE].release.count_down();
        });
        host.idle();
        activation.join().expect("the host's thread")
    })
}

#[test]
fn an_activation_while_a_tick_runs_elsewhere_waits_and_takes_it() {
    let host = TestHost::<HeldTick<0>>::create(watched::<0>(), true, 0);
    assert!(
        activated_during_a_tick(&host, Some(&WAITS[0])),
        "it waited for the tick, then took the plugin"
    );
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_main_thread_call_held_off_past_the_wait_is_refused_and_counted() {
    // A host holding a lock of its own across both threads would deadlock
    // here but for the bound: the tick lets go only once the activation
    // has given up.
    let host = TestHost::<HeldTick<1>>::created_elsewhere();
    host.expect_faults(1);
    assert!(!activated_during_a_tick(&host, None), "refused");
    assert_eq!(host.faults(), 1, "and counted");
    written();
    host.idle();
    let lines = written();
    assert!(
        lines.len() == 1 && lines[0].contains("waited too long for a call on another thread"),
        "reported as a wait that ran out, not as a wrong thread: {lines:?}"
    );
}

#[test]
fn a_destroy_while_another_thread_ticks_leaks_the_instance_without_waiting() {
    // A host that breaks the header's rule that no other call is in flight
    // during `destroy`. The tick goes on using the instance after it lets
    // the plugin go, until it returns, so the destroy may not wait for it
    // and then free the instance under it.
    let table = watched::<2>();
    // SAFETY: `create` takes a null host as one with no callbacks.
    let shared = Shared(unsafe { (table.create)(std::ptr::null()) });
    let destroyed = &AtomicBool::new(false);
    let (faults, lines) = std::thread::scope(|scope| {
        scope.spawn(move || {
            let instance = shared;
            // SAFETY: a tick on the live instance, which the destroy below
            // overlaps on purpose.
            unsafe { (table.idle)(instance.0) };
        });
        let destroy = scope.spawn(move || {
            let instance = shared;
            TICKS[2].inside.wait();
            // SAFETY: the live instance, destroyed while another thread's
            // tick holds it: a host's breach the destroy must survive.
            unsafe { (table.destroy)(instance.0) };
            destroyed.store(true, Ordering::Release);
            (thread_faults(), written())
        });
        // A destroy that waited for the tick would take the plugin as the
        // tick lets it go, so the tick lets go once the destroy waits.
        wait_until("the destroy to wait or return", || {
            destroyed.load(Ordering::Acquire) || WAITS[2].waits() > 0
        });
        TICKS[2].release.count_down();
        destroy.join().expect("the destroying thread")
    });
    assert_eq!(faults, 1, "the destroy was refused, and counted");
    assert!(
        lines.len() == 1 && lines[0].contains("released while one held it and leaked"),
        "and reported where it was made: {lines:?}"
    );
    assert_eq!(
        HELD_TICK_DROPS[2].load(Ordering::Relaxed),
        0,
        "the plugin never dropped: the instance leaked"
    );
    assert_eq!(WAITS[2].waits(), 0, "the destroy did not wait");
}

/// [`Syncer`]'s plugin calls and drops.
static SYNCER_IDLES: AtomicU32 = AtomicU32::new(0);
static SYNCER_DEACTIVATIONS: AtomicU32 = AtomicU32::new(0);
static SYNCER_DROPS: AtomicU32 = AtomicU32::new(0);

/// A `Send` plugin whose tick syncs the gain, so the host's `restart`
/// callback runs inside it.
struct Syncer(Mover, ProgramParams);

impl Drop for Syncer {
    fn drop(&mut self) {
        SYNCER_DROPS.fetch_add(1, Ordering::Relaxed);
    }
}

impl Plugin for Syncer {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(params: Table, parts: Parts) -> Self {
        let mover = Mover::new(params, parts);
        let program = mover.0.program();
        Syncer(mover, program)
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Through {
        self.0.activate(setup)
    }

    fn deactivate(&mut self, _: Through) {
        SYNCER_DEACTIVATIONS.fetch_add(1, Ordering::Relaxed);
    }

    fn idle(&mut self) {
        let count = SYNCER_IDLES.fetch_add(1, Ordering::Relaxed);
        let gain = self.0.0.id("gain").expect("declared");
        let _ = self.1.sync(gain, count as f32 + 1.0);
    }
}

/// The instance [`tick_then_destroy_inside`] destroys from inside its tick.
static INSIDE: std::sync::atomic::AtomicPtr<HaptoInstance> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// The host's `restart` callback: ticks the instance again, as a nested
/// message loop would, then destroys it.
unsafe extern "C" fn tick_then_destroy_inside(_context: *mut c_void, _flags: u32) {
    let instance = INSIDE.swap(std::ptr::null_mut(), Ordering::Relaxed);
    if !instance.is_null() {
        let table = super::plugin_moving::<Syncer>();
        // SAFETY: the instance this test made, called from inside its own
        // tick on the thread that ticks it, as the header lets a callback.
        unsafe {
            (table.idle)(instance);
            (table.destroy)(instance);
        }
    }
}

#[test]
fn a_moving_plugin_called_from_inside_its_own_tick_shares_that_tick_s_loan() {
    let faults = thread_faults();
    let table = super::plugin_moving::<Syncer>();
    let host = HaptoHost {
        restart: Some(tick_then_destroy_inside),
        ..HaptoHost::NONE
    };
    // SAFETY: `host` is readable for `create`, and its callback never
    // unwinds; every later call is on the instance `create` answered, with
    // no other call in flight.
    unsafe {
        let instance = (table.create)(&host);
        let stereo = HaptoLayout {
            inputs: 2,
            outputs: 2,
        };
        assert!((table.activate)(instance, 48_000.0, 64, stereo));
        INSIDE.store(instance, Ordering::Relaxed);
        (table.idle)(instance);
    }
    assert!(
        INSIDE.load(Ordering::Relaxed).is_null(),
        "destroyed in the tick"
    );
    assert_eq!(
        SYNCER_IDLES.load(Ordering::Relaxed),
        1,
        "the nested tick did nothing"
    );
    assert_eq!(
        SYNCER_DEACTIVATIONS.load(Ordering::Relaxed),
        1,
        "deactivated"
    );
    assert_eq!(SYNCER_DROPS.load(Ordering::Relaxed), 0, "but left to leak");
    assert_eq!(thread_faults(), faults, "a host's right, not a fault");
}

// Only the VST3 shell starts a timer, so only a build with both has one
// to refuse.
#[cfg(feature = "vst3")]
#[test]
fn an_instance_bound_to_no_thread_starts_no_timer() {
    let table = super::plugin_moving::<Mover>();
    // SAFETY: `create` takes a null host as one with no callbacks.
    let pointer = unsafe { (table.create)(std::ptr::null()) };
    // SAFETY: the live instance `create` answered, used only before the
    // `destroy` below.
    let instance = unsafe { super::instance::<Mover>(pointer) }.expect("created");
    let faults = instance.faults();
    instance.start_timer(crate::engine::timer::Source::Thread);
    assert!(
        instance.timer_handle().is_none(),
        "no timer: no thread owns it"
    );
    assert_eq!(instance.faults(), faults + 1, "refused and counted");
    // SAFETY: the same instance, with no other call into it in flight.
    unsafe { (table.destroy)(pointer) };
}

/// A plugin whose migration refuses every older block, with a reason.
struct Stuck;

struct StuckProcessor;

impl Processor for StuckProcessor {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }
}

impl Plugin for Stuck {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    const SCHEMA_VERSION: u64 = 1;
    type Processor = StuckProcessor;

    fn new(_: Table, _: Parts) -> Self {
        Stuck
    }

    fn migrate(_: u64, _: &mut Map<String, Json>) -> Result<(), Box<dyn Error + Send + Sync>> {
        Err("no whole steps".into())
    }

    fn activate(&mut self, _: &ProcessSetup) -> StuckProcessor {
        StuckProcessor
    }
}

#[test]
fn the_first_refused_load_writes_the_reason_and_is_no_fault_through_the_cabi_exporter() {
    let host = TestHost::<Stuck>::new();
    let older = br#"{"haptoStateVersion":1,"pluginStateVersion":0,"parameters":{}}"#;
    let faults = thread_faults();
    written();
    assert_eq!(host.load(older), Err(Refused), "the host's answer stands");
    let lines = written();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("hapto: Probe (instance "), "{lines:?}");
    assert!(
        lines[0].contains("): the host's saved state was refused: "),
        "{lines:?}"
    );
    assert!(
        lines[0].ends_with(": the plugin could not upgrade the saved block: no whole steps."),
        "{lines:?}"
    );
    assert_eq!(host.load(older), Err(Refused), "refused again");
    assert_eq!(written(), Vec::<String>::new(), "and said once");
    assert_eq!(thread_faults(), faults, "a refused load is no fault");
}

/// Declares one key twice, which the set refuses.
struct Twice;

impl Params for Twice {
    fn declare(p: &mut Declarer) -> Self {
        p.extend([PARAMS[0], PARAMS[0]]);
        Twice
    }
}

/// A plugin whose declarations are refused, so no instance is built.
struct Unbuilt;

impl Plugin for Unbuilt {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Twice;
    type Processor = Through;

    fn new(_: Twice, _: Parts) -> Self {
        unreachable!("never built")
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        unreachable!("never built")
    }
}

#[test]
fn a_refused_declaration_builds_no_instance_and_says_why_through_the_cabi_exporter() {
    let faults = thread_faults();
    written();
    let table = plugin::<Unbuilt>();
    // SAFETY: `create` takes a null host as one with no callbacks.
    let instance = unsafe { (table.create)(std::ptr::null()) };
    assert!(instance.is_null(), "no instance");
    assert_eq!(thread_faults(), faults + 1, "the refusal counts as a fault");
    let lines = written();
    let refusal = "hapto: Probe: no instance was built, since a declaration was refused: \
                   key \"gain\" is declared twice.";
    assert!(lines.iter().any(|line| line == refusal), "{lines:?}");
}

/// A plugin that ties a registered controller to a key that none of its
/// parameters has, so no instance is built. It is `Send`, so it has a table
/// whose instances are bound to no thread as well.
struct Untied;

impl Plugin for Untied {
    const INFO: PluginInfo = PluginInfo {
        name: "Untied",
        midi_input: true,
        registered_controllers: &[crate::RegisteredController::new(0x3D, 0, "azimuth")],
        ..Probe::INFO
    };
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, _: Parts) -> Self {
        unreachable!("never built")
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        unreachable!("never built")
    }
}

#[test]
fn a_registered_controller_tied_to_no_parameter_builds_no_instance_through_the_cabi_exporter() {
    let refusal = "hapto: Untied: no instance was built, since a declaration was refused: \
                   no declared parameter has the key \"azimuth\" (registered controller bank \
                   0x3D, index 0x00).";
    for table in [plugin::<Untied>(), super::plugin_moving::<Untied>()] {
        let faults = thread_faults();
        written();
        // SAFETY: `create` takes a null host as one with no callbacks.
        let instance = unsafe { (table.create)(std::ptr::null()) };
        assert!(instance.is_null(), "no instance");
        assert_eq!(thread_faults(), faults + 1, "the refusal counts as a fault");
        let lines = written();
        assert!(lines.iter().any(|line| line == refusal), "{lines:?}");
    }
}

/// The handle that the last [`Posting`] made, which a test takes.
static POSTING: std::sync::Mutex<Option<crate::PluginHandle<Posting>>> =
    std::sync::Mutex::new(None);

/// The handle that the last [`PostingFixed`] made, which a test takes.
static POSTING_FIXED: std::sync::Mutex<Option<crate::PluginHandle<PostingFixed>>> =
    std::sync::Mutex::new(None);

/// A plugin that keeps a handle, as one whose thread watches a folder does,
/// and that counts what its handle's closures did. It is `Send`, so the C
/// interface binds its engine to no thread.
struct Posting(u32);

impl Plugin for Posting {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, parts: Parts) -> Self {
        *POSTING.lock().expect("the handle's lock") = Some(crate::PluginHandle::of(&parts));
        Posting(0)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        Through
    }
}

/// The same plugin, not `Send`, whose engine is bound to its thread.
struct PostingFixed(u32, std::marker::PhantomData<Rc<()>>);

impl Plugin for PostingFixed {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(_: Table, parts: Parts) -> Self {
        *POSTING_FIXED.lock().expect("the handle's lock") = Some(crate::PluginHandle::of(&parts));
        PostingFixed(0, std::marker::PhantomData)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Through {
        Through
    }
}

#[test]
fn an_instance_bound_to_no_thread_runs_what_its_handle_sends_at_its_tick() {
    let host = TestHost::<Posting>::created_elsewhere();
    let handle = POSTING
        .lock()
        .expect("the handle's lock")
        .take()
        .expect("the plugin kept its handle");
    let (sender, received) = std::sync::mpsc::channel();
    let posted = handle.post(move |posting| {
        posting.0 += 1;
        let _ = sender.send(posting.0);
    });
    assert_eq!(posted, Ok(()));
    host.idle();
    assert_eq!(received.try_recv(), Ok(1), "the tick ran it");
    let broken = handle.post(|_| panic!("the posted closure breaks"));
    assert_eq!(broken, Ok(()));
    assert_eq!(ticked(&host), POSTED_PANIC);
}

/// What an instance reports of a closure that panicked at its tick.
const POSTED_PANIC: (u64, bool) = (1, true);

/// Ticks `host` twice, because a tick reports what the one before it counted,
/// and returns how many faults it counted and whether it wrote one line, about
/// a closure that the plugin sent.
fn ticked<P: Plugin>(host: &TestHost<P>) -> (u64, bool) {
    host.expect_faults(1);
    written();
    let faults = thread_faults();
    host.idle();
    host.idle();
    let lines = written();
    let told = matches!(&lines[..], [line] if line.contains("a closure that the plugin sent"));
    (thread_faults() - faults, told)
}

#[test]
fn an_instance_bound_to_its_thread_runs_what_its_handle_sends_at_its_tick() {
    let host = TestHost::<PostingFixed>::new();
    let handle = POSTING_FIXED
        .lock()
        .expect("the handle's lock")
        .take()
        .expect("the plugin kept its handle");
    let (sender, received) = std::sync::mpsc::channel();
    let posted = handle.post(move |posting| {
        posting.0 += 1;
        let _ = sender.send(posting.0);
    });
    assert_eq!(posted, Ok(()));
    host.idle();
    assert_eq!(received.try_recv(), Ok(1), "the tick ran it");
    let broken = handle.post(|_| panic!("the posted closure breaks"));
    assert_eq!(broken, Ok(()));
    assert_eq!(ticked(&host), POSTED_PANIC);
}
