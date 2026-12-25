//! Instruction counts for parameter and value calls. On the audio thread,
//! they are a host's write, one kind of parameter at a time, the reads a
//! block makes and a live value's writes. Off it, they are a knob's click and
//! one move of its drag, a plain value's writes, with undo tracking it and
//! without, a project load's writes, and the tick that takes the live values.
//! Run by CI with iai-callgrind, which compares them with the pull request's
//! base.

#![allow(missing_docs, reason = "the benchmark macros generate public items")]

use std::hint::black_box;
use std::sync::Arc;

use hapto_params::{
    AnyParam, AudioParams, Changes, Declarer, Float, FloatDecl, Gesture, Kind, LiveValue,
    LiveWriter, ParamDecl, ParamId, ParamSet, ParamSetBuilder, ProgramParams, RestoreWriter,
    Tracker, UiParams, Value,
};
use iai_callgrind::{library_benchmark, library_benchmark_group, main};

const LABELS: [&str; 4] = ["a", "b", "c", "d"];

/// A set of one parameter of `kind`, and a handle to write it.
fn one(kind: Kind) -> (Arc<ParamSet>, AudioParams, ParamId) {
    let mut builder = ParamSetBuilder::new();
    builder
        .add(ParamDecl::new("p", "p", kind, 0.0))
        .expect("valid");
    let set = builder.build();
    let audio = set.audio();
    let id = set.ids().next().expect("one parameter");
    (set, audio, id)
}

#[library_benchmark]
#[bench::skewed(one(Kind::continuous(20.0, 20_000.0, 0.0, Some(1_000.0))), 0.37)]
#[bench::stepped_past_the_last_point(one(Kind::continuous(0.0, 10.0, 3.0, None)), 0.95)]
#[bench::bool(one(Kind::Bool), 0.8)]
#[bench::choice(one(Kind::choice(&LABELS)), 0.6)]
fn host_write(
    state: (Arc<ParamSet>, AudioParams, ParamId),
    normalized: f64,
) -> (Arc<ParamSet>, AudioParams, ParamId) {
    let (_set, audio, id) = &state;
    audio.host_write(black_box(*id), black_box(normalized));
    state
}

/// Four continuous parameters, bound, the audio thread's handle to their
/// set, and what a block last saw of them, as a `Changes` and as a sum of
/// counts. Each benchmark below hands it back, so its teardown falls outside
/// the count.
struct Four {
    audio: AudioParams,
    params: [Float; 4],
    changes: Changes,
    seen: u64,
}

fn four() -> Four {
    let decl = |key| ParamDecl::new(key, key, Kind::continuous(0.0, 1.0, 0.0, None), 0.0);
    let set = ParamSet::from_decls(["a", "b", "c", "d"].map(decl)).expect("valid");
    let params = ["a", "b", "c", "d"].map(|key| set.bind(key).expect("continuous"));
    let mut changes = Changes::new();
    let [a, b, c, d] = &params;
    assert!(changes.moved([a, b, c, d]), "the first check");
    Four {
        audio: set.audio(),
        params,
        changes,
        seen: 0,
    }
}

#[library_benchmark]
#[bench::float(four())]
fn get(state: Four) -> Four {
    black_box(black_box(&state.params[0]).get());
    state
}

// The check a block makes when nothing moved.
#[library_benchmark]
#[bench::four_members(four())]
fn moved(mut state: Four) -> Four {
    let [a, b, c, d] = &state.params;
    let members: [&dyn AnyParam; 4] = black_box([a, b, c, d]);
    black_box(state.changes.moved(members));
    state
}

// What `moved` replaces: four counts by id, summed by hand and compared.
#[library_benchmark]
#[bench::four_members(four())]
fn summed_by_id(state: Four) -> Four {
    let ids = black_box(state.params.each_ref().map(Float::id));
    let now = ids
        .iter()
        .fold(0_u64, |sum, &id| sum.wrapping_add(state.audio.changes(id)));
    black_box(now != state.seen);
    state
}

/// A parameter as the main thread writes it, from a page or an editor.
struct Knob {
    ui: UiParams,
    param: Float,
}

/// A parameter that the host lists, or one made at run time, which it
/// doesn't.
fn knob(listed: bool) -> Box<Knob> {
    let decl = ParamDecl::new("a", "a", Kind::continuous(0.0, 1.0, 0.0, None), 0.0);
    let set = ParamSet::from_decls([decl]).expect("valid");
    let param = if listed {
        set.bind("a").expect("continuous")
    } else {
        let decl = FloatDecl::new("b", "b", 0.0..=1.0, 0.0);
        Declarer::run_time_one(&set, Box::new(|_| None), decl).0
    };
    let ui = set.take_ui().expect("the first UI handle");
    assert!(ui.write(&param, 0.25), "a click before the counted one");
    Box::new(Knob { ui, param })
}

#[library_benchmark]
#[bench::listed(knob(true))]
#[bench::unlisted(knob(false))]
fn knob_click(state: Box<Knob>) -> Box<Knob> {
    black_box(state.ui.write(&state.param, black_box(0.5)));
    state
}

/// A knob whose drag is open and has moved once.
fn dragged_knob(listed: bool) -> Box<(Gesture, Knob)> {
    let knob = knob(listed);
    let drag = knob.ui.begin(&knob.param);
    drag.write(0.75);
    Box::new((drag, *knob))
}

#[library_benchmark]
#[bench::listed(dragged_knob(true))]
#[bench::unlisted(dragged_knob(false))]
fn knob_move(state: Box<(Gesture, Knob)>) -> Box<(Gesture, Knob)> {
    black_box(state.0.write(black_box(0.5)));
    state
}

fn loading_param() -> (ProgramParams, ParamId) {
    let (set, _, id) = one(Kind::continuous(0.0, 1.0, 0.0, None));
    (set.program(), id)
}

#[library_benchmark]
#[bench::float(loading_param())]
fn param_load(state: (ProgramParams, ParamId)) -> (ProgramParams, ParamId) {
    state.0.load().restore(black_box(state.1), black_box(0.5));
    state
}

library_benchmark_group!(
    name = params;
    benchmarks = host_write, get, moved, summed_by_id, knob_click, knob_move, param_load
);

/// A plain value, and the tracker that undo's enrollment takes, if it took
/// one.
struct Plain<T: Clone> {
    value: Value<T>,
    /// Kept, because the value queues no commit once its tracker drops.
    _tracker: Option<Tracker<T>>,
}

/// A plain value that undo doesn't track, written once.
fn untracked_value<T: Clone>(first: T, second: T) -> Plain<T> {
    let set = ParamSet::from_decls([]).expect("valid");
    let value = Value::new(first, &set);
    // A thread's first write sets up the thread-local that holds its restore
    // marks. No later write pays for that, so the write is made here, outside
    // the count.
    value.set(second);
    Plain {
        value,
        _tracker: None,
    }
}

/// A plain value that undo tracks, written once and its commit taken.
fn tracked_value<T: Clone>(first: T, second: T) -> Plain<T> {
    let set = ParamSet::from_decls([]).expect("valid");
    let value = Value::new(first, &set);
    let tracker = value.take_tracker().expect("the value's first tracker");
    // As in `untracked_value`, and the write gives the commit queue room.
    // Taking the commit, as undo's tick does, empties the queue, so the
    // counted write queues its own commit instead of coalescing with this one.
    value.set(second);
    drop(tracker.take());
    Plain {
        value,
        _tracker: Some(tracker),
    }
}

#[library_benchmark]
#[bench::untracked(untracked_value(0, 1))]
#[bench::tracked(tracked_value(0, 1))]
fn plain_set(state: Plain<u32>) -> Plain<u32> {
    state.value.set(black_box(2));
    state
}

fn text(number: u32) -> String {
    format!("{number:024}")
}

// A clone of the text allocates, so a write that makes one shows here.
#[library_benchmark]
#[bench::untracked(untracked_value(text(0), text(1)), text(2))]
#[bench::tracked(tracked_value(text(0), text(1)), text(2))]
fn plain_set_text(state: Plain<String>, next: String) -> Plain<String> {
    state.value.set(black_box(next));
    state
}

/// A plain value that undo tracks, and the writer that marks a load's writes.
fn loading_value() -> (Plain<u32>, RestoreWriter) {
    let set = ParamSet::from_decls([]).expect("valid");
    let value = Value::new(0, &set);
    let tracker = value.take_tracker().expect("the value's first tracker");
    value.set(1);
    drop(tracker.take());
    let plain = Plain {
        value,
        _tracker: Some(tracker),
    };
    let writer = set.clock().writer();
    // A thread's first mark allocates, so it comes before the count.
    drop(writer.applying());
    (plain, writer)
}

#[library_benchmark]
#[bench::tracked(loading_value())]
fn plain_load(state: (Plain<u32>, RestoreWriter)) -> (Plain<u32>, RestoreWriter) {
    let applying = state.1.applying();
    state.0.value.set(black_box(2));
    drop(applying);
    state
}

#[library_benchmark]
#[bench::equal(untracked_value(0, 1))]
fn plain_set_if_changed(state: Plain<u32>) -> Plain<u32> {
    black_box(state.value.set_if_changed(black_box(1)));
    state
}

// The close queues one commit, because undo tracks the value.
#[library_benchmark]
#[bench::tracked(tracked_value(0, 1))]
fn plain_gesture(state: Plain<u32>) -> Plain<u32> {
    let gesture = state.value.begin();
    gesture.set(black_box(2));
    drop(gesture);
    state
}

/// A meter's live value, its set, which ticks it, and its processor's
/// writer. The benchmarks take it in a box and hand it back, so the count
/// includes the move of one pointer, whatever the writer's size.
struct Meter<T: Copy + Send> {
    set: Arc<ParamSet>,
    /// Kept, because a tick lets go of a live value with no handle left.
    _level: LiveValue<T>,
    writer: LiveWriter<T>,
}

/// A meter that rests at `rest`, whose last tick took `written`.
fn meter<T: Copy + PartialEq + Send + 'static>(rest: T, written: T) -> Box<Meter<T>> {
    let set = ParamSet::from_decls([]).expect("valid");
    let level = LiveValue::new(rest, &set);
    let mut writer = level.writer();
    writer.write(written);
    set.tick_live(true);
    Box::new(Meter {
        set,
        _level: level,
        writer,
    })
}

/// A meter with `peak` written that no tick has taken, so the counted write
/// combines with it, as every block but the first between two ticks does.
fn meter_with_a_peak_waiting<T: Copy + PartialEq + Send + 'static>(
    rest: T,
    peak: T,
) -> Box<Meter<T>> {
    let mut meter = meter(rest, peak);
    meter.writer.write(peak);
    meter
}

#[library_benchmark]
#[bench::peak_waiting(meter_with_a_peak_waiting(0.0_f32, 0.5))]
fn live_write_max(mut state: Box<Meter<f32>>) -> Box<Meter<f32>> {
    state.writer.write_max(black_box(0.75));
    state
}

// The first channel takes the new peak and the second keeps the one waiting.
#[library_benchmark]
#[bench::peak_waiting(meter_with_a_peak_waiting([0.0_f32; 2], [0.5; 2]))]
fn live_write_max_stereo(mut state: Box<Meter<[f32; 2]>>) -> Box<Meter<[f32; 2]>> {
    state.writer.write_max(black_box([0.75, 0.25]));
    state
}

// Enough channels that the compiler handles several at once.
#[library_benchmark]
#[bench::peak_waiting(meter_with_a_peak_waiting([0.0_f32; 64], [0.5; 64]))]
fn live_write_max_many(mut state: Box<Meter<[f32; 64]>>) -> Box<Meter<[f32; 64]>> {
    state.writer.write_max(black_box([0.75; 64]));
    state
}

// The write of a value that isn't a level: which of 128 keys are down.
#[library_benchmark]
#[bench::keys(meter([0_u8; 128], [1; 128]))]
fn live_write(mut state: Box<Meter<[u8; 128]>>) -> Box<Meter<[u8; 128]>> {
    state.writer.write(black_box([2; 128]));
    state
}

#[library_benchmark]
#[bench::unchanged(meter(0.0_f32, 0.5))]
#[bench::peak_waiting(meter_with_a_peak_waiting(0.0_f32, 0.5))]
fn live_tick(state: Box<Meter<f32>>) -> Box<Meter<f32>> {
    state.set.tick_live(black_box(true));
    state
}

library_benchmark_group!(
    name = values;
    benchmarks = plain_set, plain_set_text, plain_set_if_changed, plain_gesture, plain_load,
        live_write_max, live_write_max_stereo, live_write_max_many, live_write, live_tick
);
main!(library_benchmark_groups = params, values);
