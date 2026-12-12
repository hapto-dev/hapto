//! What every shell tells its host of the parameter writes made on the audio
//! thread: a learned controller's, only when the plugin turns learn's relay
//! on, the processor's own edits always, and its syncs as a request to re-read
//! every value. Each burst is one gesture, and the relay stands aside while
//! the user holds the parameter.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hapto_learn::{Config, Control, LearnAudio, Mapping, Source};
use hapto_params::{AudioParams, Declarer, Float, FloatDecl, ParamId, Params, RELAY_IDLE_TICKS};
use hapto_ump::EventList;
use hapto_undo::{Bound, History};

use super::{Edit, Probe, Shell};
use crate::layout::Stereo;
use crate::{Block, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

/// One parameter, the gain, from 0 to 10 in steps of 0.5, which hosts list
/// first.
#[derive(Clone)]
struct Stepped {
    gain: Float,
}

impl Params for Stepped {
    fn declare(p: &mut Declarer) -> Self {
        Stepped {
            gain: p.add(FloatDecl::new("gain", "Gain", 0.0..=10.0, 0.0).with_step(0.5)),
        }
    }
}

/// What [`Relayed`] hands the test, which runs it on the test's own thread.
struct Kit {
    parts: Rc<RefCell<Parts>>,
    gain: Float,
    /// Learn's audio side, which a block would feed.
    learn: LearnAudio,
    history: History,
}

thread_local! {
    static KIT: RefCell<Option<Kit>> = const { RefCell::new(None) };
    /// Whether the next plugin turns learn's relay on.
    static TELL_HOST: Cell<bool> = const { Cell::new(false) };
    /// What the processor's next block writes to the gain.
    static EDIT: Cell<Option<Own>> = const { Cell::new(None) };
}

fn kit<R>(f: impl FnOnce(&mut Kit) -> R) -> R {
    KIT.with(|kit| f(kit.borrow_mut().as_mut().expect("a plugin was made")))
}

/// Keeps its parts, with learn on and the relay as [`TELL_HOST`] says, and an
/// undo history.
struct Relayed {
    _parts: Rc<RefCell<Parts>>,
    gain: ParamId,
}

impl Plugin for Relayed {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    type Params = Stepped;
    type Processor = Editing;

    fn new(params: Stepped, mut parts: Parts) -> Self {
        let history = parts.undo(Bound::default());
        let mut config = Config::default();
        config.tell_host = TELL_HOST.get();
        parts.midi_learn(config);
        // As an activation would take it. These tests feed it themselves.
        let learn = Driver::of(&parts).learn_audio().expect("learn is on");
        let gain = params.gain.id();
        let parts = Rc::new(RefCell::new(parts));
        KIT.set(Some(Kit {
            parts: Rc::clone(&parts),
            gain: params.gain,
            learn,
            history,
        }));
        Relayed {
            _parts: parts,
            gain,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Editing {
        let audio = kit(|kit| kit.parts.borrow().set().audio());
        Editing {
            audio,
            gain: self.gain,
        }
    }
}

/// A write of the processor's own, from the audio thread.
#[derive(Debug, Clone, Copy)]
enum Own {
    /// An edit, which the host records.
    Edit(f32),
    /// A sync, as for a message whose MIDI the host records itself.
    Sync(f32),
}

/// Writes the gain from the audio thread as [`EDIT`] asks, as a processor does
/// when it changes one of its own parameters.
struct Editing {
    audio: AudioParams,
    gain: ParamId,
}

impl Processor for Editing {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        match EDIT.take() {
            Some(Own::Edit(value)) => assert!(self.audio.edit(self.gain, value)),
            Some(Own::Sync(value)) => assert!(self.audio.sync(self.gain, value)),
            None => {}
        }
        Status::Continue
    }
}

/// A new instance of a plugin that turns the relay on or not, ticked until it
/// has told its host everything that came before.
fn settled<S: Shell>(tell_host: bool) -> S {
    TELL_HOST.set(tell_host);
    let mut host = S::create();
    host.tick();
    host.edits();
    host
}

/// Maps MIDI controller 7, on any channel, to the gain.
fn map(host: &mut impl Shell) {
    kit(|kit| {
        let parts = kit.parts.borrow();
        let seven = Mapping::new(Source::any(Control::Cc(7)));
        parts.learn().map(&kit.gain, seven).expect("mapped");
    });
    host.tick();
    host.edits();
}

/// Controller 7 moves to `value`, as a block would bring it to learn's
/// audio side.
fn controller(value: u8) {
    let mut events = EventList::with_capacity(1);
    events.push(super::upgraded_cc(0, 7, value));
    kit(|kit| kit.learn.process(&mut events));
}

/// Ticks `count` times, and returns what the host heard of the gain.
fn ticks<S: Shell>(host: &mut S, count: u32) -> Vec<Edit> {
    for _ in 0..count {
        host.tick();
    }
    host.edits()
}

/// Asserts that `heard` is `expected`, where a value that the shell's host
/// doesn't hear matches any.
#[track_caller]
fn assert_heard(heard: &[Edit], expected: &[Edit]) {
    let matches = |(heard, expected): (&Edit, &Edit)| match (heard, expected) {
        (Edit::Value(None), Edit::Value(_)) => true,
        (heard, expected) => heard == expected,
    };
    assert!(
        heard.len() == expected.len() && heard.iter().zip(expected).all(matches),
        "heard {heard:?}, expected {expected:?}"
    );
}

fn value(normalized: f64) -> Edit {
    Edit::Value(Some(normalized))
}

through_every_shell!(
    Relayed:
    a_learned_write_is_not_told_unless_the_plugin_turns_the_relay_on,
    a_learned_burst_is_one_gesture_with_the_snapped_value_at_each_tick,
    the_relay_stands_aside_while_the_user_holds_the_parameter,
    the_processor_s_own_edit_is_told_and_its_gesture_ends_after_a_deactivation,
    the_processor_s_own_sync_asks_the_host_to_re_read_and_drops_an_edit_waiting,
    a_relayed_value_that_the_user_replaced_before_the_tick_is_not_told,
);

fn a_learned_write_is_not_told_unless_the_plugin_turns_the_relay_on<S: Shell>() {
    let mut host = settled::<S>(false);
    map(&mut host);
    controller(100);
    host.tick();
    controller(30);
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS + 1), &[]);
    assert_eq!(kit(|kit| kit.gain.get()), 2.5, "learn wrote the gain");
    host.expect_faults(0);
}

fn a_learned_burst_is_one_gesture_with_the_snapped_value_at_each_tick<S: Shell>() {
    let mut host = settled::<S>(true);
    map(&mut host);
    // 64 of 127 is 5.04, which snaps to 5.
    controller(64);
    host.tick();
    assert_heard(&host.edits(), &[Edit::Begin, value(0.5)]);
    controller(0);
    controller(127);
    host.tick();
    assert_heard(&host.edits(), &[value(1.0)]);
    // Moved within one step, it changes nothing, so the host hears nothing.
    controller(126);
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS - 1), &[]);
    host.tick();
    assert_heard(&host.edits(), &[Edit::End]);
    assert_eq!(kit(|kit| kit.history.len()), 0, "no undo step");
    host.expect_faults(0);
}

fn the_relay_stands_aside_while_the_user_holds_the_parameter<S: Shell>() {
    let mut host = settled::<S>(true);
    map(&mut host);
    let drag = kit(|kit| kit.parts.borrow().ui().begin(&kit.gain));
    host.tick();
    assert_heard(&host.edits(), &[Edit::Begin]);
    controller(127);
    host.tick();
    assert_heard(&host.edits(), &[]);
    drop(drag);
    host.tick();
    assert_heard(&host.edits(), &[Edit::End]);
    // The burst that began while the user held it goes untold to its end.
    controller(0);
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS + 1), &[]);

    // The user takes hold in the middle of a burst: its own value is told in
    // the bracket that's open, and its end ends it.
    controller(64);
    host.tick();
    assert_heard(&host.edits(), &[Edit::Begin, value(0.5)]);
    let drag = kit(|kit| kit.parts.borrow().ui().begin(&kit.gain));
    drag.write(2.0);
    controller(127);
    host.tick();
    assert_heard(&host.edits(), &[value(0.2)]);
    controller(0);
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS + 1), &[]);
    drop(drag);
    host.tick();
    assert_heard(&host.edits(), &[Edit::End]);
    host.expect_faults(0);
}

fn the_processor_s_own_edit_is_told_and_its_gesture_ends_after_a_deactivation<S: Shell>() {
    let mut host = settled::<S>(false);
    assert_eq!(host.activate(), Ok(()));
    host.start();
    EDIT.set(Some(Own::Edit(2.6)));
    host.play(0.0);
    host.tick();
    assert_heard(&host.edits(), &[Edit::Begin, value(0.25)]);
    host.deactivate();
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS - 1), &[]);
    host.tick();
    assert_heard(&host.edits(), &[Edit::End]);
    assert_eq!(kit(|kit| kit.history.len()), 0, "no undo step");
    host.expect_faults(0);
}

fn the_processor_s_own_sync_asks_the_host_to_re_read_and_drops_an_edit_waiting<S: Shell>() {
    let mut host = settled::<S>(false);
    assert_eq!(host.activate(), Ok(()));
    host.start();
    EDIT.set(Some(Own::Sync(4.0)));
    host.play(0.0);
    host.tick();
    assert_heard(&host.edits(), &[Edit::Reread]);
    // An edit, and then a sync in the same tick: the host hears no stale
    // value, only the request to re-read.
    EDIT.set(Some(Own::Edit(9.0)));
    host.play(0.0);
    EDIT.set(Some(Own::Sync(1.0)));
    host.play(0.0);
    host.tick();
    assert_heard(&host.edits(), &[Edit::Reread]);
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS + 1), &[]);
    assert_eq!(kit(|kit| kit.gain.get()), 1.0);
    host.expect_faults(0);
}

fn a_relayed_value_that_the_user_replaced_before_the_tick_is_not_told<S: Shell>() {
    let mut host = settled::<S>(true);
    map(&mut host);
    controller(127);
    kit(|kit| assert!(kit.parts.borrow().ui().write(&kit.gain, 3.0)));
    host.tick();
    assert_heard(&host.edits(), &[Edit::Begin, value(0.3), Edit::End]);
    assert_heard(&ticks(&mut host, RELAY_IDLE_TICKS + 1), &[]);
    assert_eq!(kit(|kit| kit.gain.get()), 3.0);
    host.expect_faults(0);
}

/// The C interface's host hears the end of the gesture that a burst left
/// open as the instance is destroyed.
#[cfg(feature = "cabi")]
#[test]
fn a_burst_open_as_the_instance_is_destroyed_is_ended() {
    use crate::cabi::{HostCall, TestHost};
    TELL_HOST.set(false);
    let host = TestHost::<Relayed>::new();
    assert_eq!(
        host.activate(super::SAMPLE_RATE, 64, crate::layout::Width::STEREO),
        Ok(())
    );
    EDIT.set(Some(Own::Edit(5.0)));
    let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
    host.process_in_place(&mut [&mut left, &mut right], 8);
    host.idle();
    assert_eq!(
        host.calls(),
        [HostCall::Begin(0), HostCall::Perform(0, 0.5)]
    );
    assert_eq!(host.destroy(), [HostCall::End(0)]);
}

/// While the C interface's host hears a burst, the values that it sends back
/// to the plugin, as the JUCE adapter does each one that it's told, are
/// ignored, so an old one never steps the gain back. Its own writes land
/// again once the burst ends.
#[cfg(feature = "cabi")]
#[test]
fn the_c_interface_ignores_the_values_that_its_host_sends_back_during_a_burst() {
    use crate::cabi::TestHost;
    TELL_HOST.set(false);
    let host = TestHost::<Relayed>::new();
    assert_eq!(
        host.activate(super::SAMPLE_RATE, 64, crate::layout::Width::STEREO),
        Ok(())
    );
    let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
    EDIT.set(Some(Own::Edit(2.0)));
    host.process_in_place(&mut [&mut left, &mut right], 8);
    host.idle();
    EDIT.set(Some(Own::Edit(6.0)));
    host.process_in_place(&mut [&mut left, &mut right], 8);
    // The host sends back the first value, which it was told, after the
    // second.
    host.set(0, 0.2);
    assert_eq!(kit(|kit| kit.gain.get()), 6.0);
    for _ in 0..=RELAY_IDLE_TICKS {
        host.idle();
    }
    host.set(0, 0.2);
    assert_eq!(kit(|kit| kit.gain.get()), 2.0);
}

/// The same for a VST3 host, whose echo comes in a later block's parameter
/// changes.
#[cfg(feature = "vst3")]
#[test]
fn a_vst3_host_s_values_sent_back_during_a_burst_are_ignored() {
    use hapto_params::host_id;

    use crate::vst3::TestHost;
    TELL_HOST.set(false);
    let mut host = TestHost::<Relayed>::new();
    let _ = host.setup(super::SAMPLE_RATE, 64);
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    let block = |host: &mut TestHost<Relayed>, changes: &[(u32, f64)]| {
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        let channels = &mut [&mut left[..], &mut right[..]];
        assert_eq!(host.process_in_place(channels, 8, changes), Ok(()));
    };
    EDIT.set(Some(Own::Edit(2.0)));
    block(&mut host, &[]);
    host.tick();
    EDIT.set(Some(Own::Edit(6.0)));
    block(&mut host, &[]);
    let echo = [(host_id("gain"), 0.2)];
    block(&mut host, &echo);
    assert_eq!(kit(|kit| kit.gain.get()), 6.0);
    // Through the host's controller too, once it stops processing.
    assert_eq!(host.stop(), Ok(()));
    assert_eq!(host.set_normalized(host_id("gain"), 0.2), Ok(()));
    assert_eq!(kit(|kit| kit.gain.get()), 6.0);
    for _ in 0..=RELAY_IDLE_TICKS {
        host.tick();
    }
    assert_eq!(host.set_normalized(host_id("gain"), 0.2), Ok(()));
    assert_eq!(kit(|kit| kit.gain.get()), 2.0);
    assert_eq!(host.start(), Ok(()));
    block(&mut host, &[(host_id("gain"), 0.4)]);
    assert_eq!(kit(|kit| kit.gain.get()), 4.0);
}
