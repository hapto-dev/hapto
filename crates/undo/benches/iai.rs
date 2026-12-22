//! Instruction counts for undo: the tick, which a plugin makes about 60 times
//! a second whether anything changed or not, and an undo and a redo. Run by
//! CI with iai-callgrind, which compares them with the pull request's base.

#![allow(missing_docs, reason = "the benchmark macros generate public items")]

use hapto_params::{Declarer, Float, FloatDecl, ParamSet, Params, UiParams, Value};
use hapto_undo::{Bound, History};
use iai_callgrind::{library_benchmark, library_benchmark_group, main};

struct Listed {
    knob: Float,
}

impl Params for Listed {
    fn declare(p: &mut Declarer) -> Self {
        Listed {
            knob: p.add(FloatDecl::new("knob", "Knob", 0.0..=1.0, 0.0)),
        }
    }
}

/// A plugin with undo on, a knob, a parameter that no host lists and two plain
/// values. The benchmarks take it in a box and hand it back, so the count
/// includes the move of one pointer and none of the teardown.
struct Plugin {
    history: History,
    ui: UiParams,
    knob: Float,
    /// A parameter that no host lists, as `Parts::add` makes one.
    unlisted: Float,
    number: Value<u32>,
    text: Value<String>,
    /// Kept, because a tick forgets a value with no handle left.
    _others: Vec<Value<u32>>,
}

/// A plugin with `others` more plain values in undo.
fn plugin(others: u32) -> Box<Plugin> {
    let (set, Listed { knob }) = ParamSet::declare::<Listed>().expect("valid");
    let ui = set.take_ui().expect("the first UI handle");
    let history = History::new(&ui, Bound::default()).expect("the first history");
    history.enroll_params();
    let drive = FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.0);
    let (unlisted, _) = Declarer::run_time_one(&set, Box::new(|_| None), drive);
    let number = Value::new(0, &set);
    history.enroll(&number, "Number").expect("a new value");
    let text = Value::new(String::new(), &set);
    history.enroll(&text, "Text").expect("a new value");
    let others: Vec<_> = (0..others).map(|other| Value::new(other, &set)).collect();
    for other in &others {
        history.enroll(other, "Other").expect("a new value");
    }
    let plugin = Box::new(Plugin {
        history,
        ui,
        knob,
        unlisted,
        number,
        text,
        _others: others,
    });
    // The queues and the history get their room here, outside the count.
    for write in [
        write_number,
        write_text,
        click_knob,
        click_unlisted,
        write_number,
    ] {
        write(&plugin, 1);
        plugin.history.tick();
    }
    assert_eq!(plugin.history.undo(), Ok(true));
    assert_eq!(plugin.history.redo(), Ok(true));
    plugin.history.tick();
    plugin
}

fn write_number(plugin: &Plugin, to: u8) {
    plugin.number.set(plugin.number.get() + u32::from(to));
}

fn write_text(plugin: &Plugin, to: u8) {
    plugin.text.set(format!("a text of 24 characters{to}"));
}

fn click_knob(plugin: &Plugin, to: u8) {
    assert!(plugin.ui.write(&plugin.knob, f32::from(to) / 4.0));
}

fn click_unlisted(plugin: &Plugin, to: u8) {
    assert!(plugin.ui.write(&plugin.unlisted, f32::from(to) / 4.0));
}

/// A plugin after `write`, which no tick has recorded.
fn written(write: fn(&Plugin, u8)) -> Box<Plugin> {
    let plugin = plugin(0);
    write(&plugin, 2);
    plugin
}

/// A plugin after `write`, recorded as the newest step.
fn recorded(write: fn(&Plugin, u8)) -> Box<Plugin> {
    let plugin = written(write);
    plugin.history.tick();
    plugin
}

/// A plugin after `write` was undone.
fn undone(write: fn(&Plugin, u8)) -> Box<Plugin> {
    let plugin = recorded(write);
    assert_eq!(plugin.history.undo(), Ok(true));
    plugin
}

#[library_benchmark]
#[bench::nothing_to_record(plugin(0))]
#[bench::nothing_in_a_hundred_values(plugin(98))]
#[bench::a_number(written(write_number))]
#[bench::a_text(written(write_text))]
#[bench::a_knob(written(click_knob))]
#[bench::an_unlisted_parameter(written(click_unlisted))]
fn tick(state: Box<Plugin>) -> Box<Plugin> {
    state.history.tick();
    state
}

#[library_benchmark]
#[bench::a_number(recorded(write_number))]
#[bench::a_knob(recorded(click_knob))]
fn undo(state: Box<Plugin>) -> Box<Plugin> {
    assert_eq!(state.history.undo(), Ok(true));
    state
}

#[library_benchmark]
#[bench::a_number(undone(write_number))]
#[bench::a_knob(undone(click_knob))]
fn redo(state: Box<Plugin>) -> Box<Plugin> {
    assert_eq!(state.history.redo(), Ok(true));
    state
}

library_benchmark_group!(name = history; benchmarks = tick, undo, redo);
main!(library_benchmark_groups = history);
