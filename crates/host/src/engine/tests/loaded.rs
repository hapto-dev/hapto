//! What every shell tells its host of an edit when a load writes the
//! parameter before the next tick: nothing of a value that the load replaced,
//! whatever kind of load it was, and every edit that the parameter still
//! holds. A host reads the values itself after a load of its own, and is asked
//! to after any other.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use hapto_undo::{Bound, History};

use super::{Adder, Edit, Gain, Probe, Shell};
use crate::{Parts, Plugin, PluginInfo, Preset, PresetRef, Presets, ProcessSetup};

/// What [`Loading`] hands the test, which runs it on the test's own thread.
struct Kit {
    parts: Rc<RefCell<Parts>>,
    gain: Gain,
    history: History,
}

thread_local! {
    static KIT: RefCell<Option<Kit>> = const { RefCell::new(None) };
}

fn kit<R>(f: impl FnOnce(&mut Kit) -> R) -> R {
    KIT.with(|kit| f(kit.borrow_mut().as_mut().expect("a plugin was made")))
}

const FACTORY: &[Preset] = &[
    Preset::new(
        "Low",
        r#"{"haptoStateVersion":1,"parameters":{"gain":2.5}}"#,
    ),
    Preset::new(
        "High",
        r#"{"haptoStateVersion":1,"parameters":{"gain":7.5}}"#,
    ),
];

/// Has two factory presets, which MIDI Program Change loads too, and an undo
/// history. Its presets leave the gain as it is if `KEEPS`.
struct Loading<const KEEPS: bool> {
    _parts: Rc<RefCell<Parts>>,
    gain: Gain,
}

type Changing = Loading<false>;
type Keeping = Loading<true>;

impl<const KEEPS: bool> Plugin for Loading<KEEPS> {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    const PRESETS: Presets = Presets::new(FACTORY)
        .with_program_change()
        .with_kept(if KEEPS { &["gain"] } else { &[] });
    type Params = Gain;
    type Processor = Adder;

    fn new(gain: Gain, mut parts: Parts) -> Self {
        let history = parts.undo(Bound::default());
        let parts = Rc::new(RefCell::new(parts));
        KIT.set(Some(Kit {
            parts: Rc::clone(&parts),
            gain: gain.clone(),
            history,
        }));
        Loading {
            _parts: parts,
            gain,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.gain.clone())
    }
}

/// A new instance, ticked until it has told its host everything that came
/// before, and its saved block with the gain at 2.5.
fn settled<S: Shell>() -> (S, Vec<u8>) {
    let mut host = S::create();
    host.write(0.25);
    let block = host.save();
    host.write(0.0);
    host.tick();
    host.edits();
    (host, block)
}

/// The user clicks the gain to `real`.
fn click(real: f32) {
    kit(|kit| assert!(kit.parts.borrow().ui().write(&kit.gain.gain, real)));
}

/// Loads the factory preset `name`, as the plugin's page does.
fn load_preset(name: &str) {
    let preset = PresetRef::Factory(name.into());
    kit(|kit| kit.parts.borrow().presets().load(&preset)).expect("a preset of the plugin's");
}

/// Ticks once, and asserts that the host heard `expected` of the gain and
/// that its value is `gain`. A value that the shell's host doesn't hear
/// matches any.
#[track_caller]
fn assert_tick<S: Shell>(host: &mut S, expected: &[Edit], gain: f64) {
    host.tick();
    let heard = host.edits();
    let matches = |(heard, expected): (&Edit, &Edit)| match (heard, expected) {
        (Edit::Value(None), Edit::Value(_)) => true,
        (heard, expected) => heard == expected,
    };
    assert!(
        heard.len() == expected.len() && heard.iter().zip(expected).all(matches),
        "heard {heard:?}, expected {expected:?}"
    );
    assert_eq!(host.gain(), gain);
}

fn value(normalized: f64) -> Edit {
    Edit::Value(Some(normalized))
}

through_every_shell!(
    Changing:
    a_click_that_the_host_s_load_replaced_is_not_told,
    a_click_that_a_preset_replaced_is_not_told_and_the_host_reads_the_values_again,
    a_replay_that_a_load_replaced_is_not_told,
    a_click_that_a_load_on_another_thread_replaced_is_not_told,
    a_drag_across_a_load_is_one_gesture_without_the_replaced_value,
    an_edit_after_the_load_is_told_at_the_same_tick,
);

through_every_shell!(
    Keeping:
    a_click_on_a_parameter_that_a_preset_leaves_as_it_is_is_told,
);

fn a_click_that_the_host_s_load_replaced_is_not_told<S: Shell>() {
    let (mut host, block) = settled::<S>();
    click(8.0);
    assert_eq!(host.load(&block), Ok(()));
    assert_tick(&mut host, &[], 0.25);
    assert_tick(&mut host, &[], 0.25);
    host.expect_faults(0);
}

fn a_click_that_a_preset_replaced_is_not_told_and_the_host_reads_the_values_again<S: Shell>() {
    let (mut host, _) = settled::<S>();
    click(8.0);
    load_preset("Low");
    assert_tick(&mut host, &[Edit::Reread], 0.25);
    assert_tick(&mut host, &[], 0.25);
    host.expect_faults(0);
}

fn a_replay_that_a_load_replaced_is_not_told<S: Shell>() {
    let (mut host, block) = settled::<S>();
    click(8.0);
    assert_tick(&mut host, &[Edit::Begin, value(0.8), Edit::End], 0.8);
    kit(|kit| assert!(kit.history.undo().expect("no gesture is open")));
    assert_eq!(host.gain(), 0.0);
    assert_eq!(host.load(&block), Ok(()));
    assert_tick(&mut host, &[], 0.25);
    host.expect_faults(0);
}

fn a_click_that_a_load_on_another_thread_replaced_is_not_told<S: Shell>() {
    let (mut host, block) = settled::<S>();
    click(8.0);
    let saved = kit(|kit| Arc::clone(kit.parts.borrow().saved()));
    std::thread::scope(|scope| {
        scope.spawn(|| saved.load(&block).expect("a block that it saved"));
    });
    assert_tick(&mut host, &[], 0.25);
    host.expect_faults(0);
}

fn a_drag_across_a_load_is_one_gesture_without_the_replaced_value<S: Shell>() {
    let (mut host, block) = settled::<S>();
    let drag = kit(|kit| kit.parts.borrow().ui().begin(&kit.gain.gain));
    drag.write(6.0);
    assert_tick(&mut host, &[Edit::Begin, value(0.6)], 0.6);
    drag.write(7.0);
    assert_eq!(host.load(&block), Ok(()));
    assert_tick(&mut host, &[], 0.25);
    // The user drags on after the load.
    drag.write(8.0);
    assert_tick(&mut host, &[value(0.8)], 0.8);
    drag.write(9.0);
    assert_eq!(host.load(&block), Ok(()));
    drop(drag);
    assert_tick(&mut host, &[Edit::End], 0.25);
    host.expect_faults(0);
}

fn an_edit_after_the_load_is_told_at_the_same_tick<S: Shell>() {
    let (mut host, block) = settled::<S>();
    click(8.0);
    assert_eq!(host.load(&block), Ok(()));
    click(9.0);
    assert_tick(&mut host, &[Edit::Begin, value(0.9), Edit::End], 0.9);
    click(8.0);
    load_preset("High");
    click(6.0);
    let told = [Edit::Begin, value(0.6), Edit::End, Edit::Reread];
    assert_tick(&mut host, &told, 0.6);
    host.expect_faults(0);
}

fn a_click_on_a_parameter_that_a_preset_leaves_as_it_is_is_told<S: Shell>() {
    let (mut host, _) = settled::<S>();
    click(8.0);
    load_preset("Low");
    let told = [Edit::Begin, value(0.8), Edit::End, Edit::Reread];
    assert_tick(&mut host, &told, 0.8);
    host.expect_faults(0);
}

/// A MIDI Program Change loads its preset at the tick, before the C
/// interface's host is told the edits.
#[cfg(feature = "cabi")]
#[test]
fn a_click_that_a_midi_program_change_replaced_is_not_told() {
    use crate::cabi::{HaptoPacket, HostCall, MidiBlock, RESTART_VALUES, TestHost};
    let host = TestHost::<Changing>::new();
    let stereo = crate::layout::Width::STEREO;
    assert_eq!(host.activate(super::SAMPLE_RATE, 64, stereo), Ok(()));
    host.idle();
    host.calls();
    click(8.0);
    // Program 2, which the second factory preset has, on channel 1.
    let change = HaptoPacket {
        frame: 0,
        words: [0x40C0_0000, 0x0100_0000, 0, 0],
    };
    let midi = MidiBlock {
        midi_in: &[change],
        midi_out: &mut [],
        midi_1_out: false,
        midi_in_dropped: 0,
    };
    host.process_with_midi(&mut [&mut [0.0; 8], &mut [0.0; 8]], 8, midi);
    host.idle();
    let edits = |calls: Vec<HostCall>| -> Vec<HostCall> {
        let listed = |call: &HostCall| !matches!(call, HostCall::Restart(flags) if flags & RESTART_VALUES == 0);
        calls.into_iter().filter(listed).collect()
    };
    assert!(
        matches!(edits(host.calls())[..], [HostCall::Restart(_)]),
        "only a request to read the values again"
    );
    assert_eq!(host.get(0), 0.75);
}
