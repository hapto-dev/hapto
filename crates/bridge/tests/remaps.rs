//! The plugin's remaps through the native side: the state of each that the
//! snapshot and the ticks carry, and the page's messages that teach, forget
//! and reverse one, with a fake learn and a buffer standing in for the page.

use std::cell::RefCell;
use std::rc::Rc;
use std::slice;

use hapto_bridge::{
    BoundValues, Dispatcher, LearnReading, LearnState, Learning, NativeMessage, PROTOCOL_VERSION,
    Refusals, RemapState,
};
use hapto_params::{ParamId, ParamSet};
use serde_json::{Value, json};

/// A learn with two remaps and no parameters.
struct Held {
    changes: u64,
    states: Vec<RemapState>,
    /// Whether learn can't be read now, as while the plugin holds it.
    busy: bool,
}

#[derive(Clone)]
struct FakeLearn(Rc<RefCell<Held>>);

impl FakeLearn {
    /// Changes the remap `key` with `change`, and moves the changes.
    fn change(&self, key: &str, change: impl FnOnce(&mut RemapState)) {
        let mut held = self.0.borrow_mut();
        held.changes += 1;
        let mut states = held.states.iter_mut();
        change(states.find(|state| state.remap == key).expect("a remap"));
    }
}

impl Learning for FakeLearn {
    fn changes(&mut self) -> u64 {
        self.0.borrow().changes
    }

    fn read(&self, _param: ParamId) -> Option<LearnReading> {
        None
    }

    fn learn(&mut self, _param: ParamId) {}

    fn forget(&mut self, _param: ParamId) {}

    fn cancel(&mut self, _param: ParamId) {}

    fn remaps(&self) -> Option<Vec<RemapState>> {
        let held = self.0.borrow();
        (!held.busy).then(|| held.states.clone())
    }

    /// The other remap loses its controller to the one that's taught.
    fn learn_remap(&mut self, remap: &str) {
        let other = if remap == "soft" { "sustain" } else { "soft" };
        self.change(other, |state| state.controller = None);
        self.change(remap, |state| state.learn = LearnState::Armed);
    }

    fn forget_remap(&mut self, remap: &str) {
        self.change(remap, |state| state.learn = LearnState::Off);
    }

    fn cancel_remap(&mut self, remap: &str) {
        self.change(remap, |state| state.learn = LearnState::Learned);
    }

    fn reverse_remap(&mut self, remap: &str, reversed: bool) {
        self.change(remap, |state| state.reversed = reversed);
    }
}

fn state(remap: &str, learn: LearnState, controller: Option<&str>) -> RemapState {
    RemapState {
        remap: remap.to_owned(),
        learn,
        controller: controller.map(str::to_owned),
        reversed: false,
    }
}

fn sustain() -> RemapState {
    state("sustain", LearnState::Off, Some("CC 64"))
}

fn soft() -> RemapState {
    state("soft", LearnState::Learned, Some("CC 4 on channel 2"))
}

/// The native side of a page, with what its learn holds.
fn native() -> (Dispatcher<Vec<String>>, FakeLearn) {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let ui = set.take_ui().expect("the first UI handle");
    let learn = FakeLearn(Rc::new(RefCell::new(Held {
        changes: 0,
        states: vec![sustain(), soft()],
        busy: false,
    })));
    let native = Dispatcher::new(ui, BoundValues::new(), Vec::new()).with_learning(learn.clone());
    (native, learn)
}

/// As [`native`], with a page that listens, its snapshot taken.
fn listening() -> (Dispatcher<Vec<String>>, FakeLearn) {
    let (mut native, learn) = native();
    native.receive(&ready().to_string());
    native.outbox_mut().clear();
    (native, learn)
}

fn ready() -> Value {
    json!({ "type": "ready", "protocol": PROTOCOL_VERSION })
}

/// The state of each remap that the page got since the last call.
fn got(native: &mut Dispatcher<Vec<String>>) -> Vec<RemapState> {
    std::mem::take(native.outbox_mut())
        .iter()
        .map(|text| match serde_json::from_str(text) {
            Ok(NativeMessage::Remap { state }) => state,
            other => panic!("a remap's state, got {other:?}"),
        })
        .collect()
}

#[test]
fn a_snapshot_carries_each_remap_s_state_and_none_for_a_plugin_with_no_remaps() {
    let (mut native, learn) = native();
    let snapshot = |native: &mut Dispatcher<Vec<String>>| {
        native.receive(&ready().to_string());
        native.outbox_mut().pop().expect("a snapshot")
    };
    let Ok(NativeMessage::Snapshot { remaps, .. }) = serde_json::from_str(&snapshot(&mut native))
    else {
        panic!("a snapshot");
    };
    assert_eq!(remaps, [sustain(), soft()]);
    learn.0.borrow_mut().states.clear();
    let text = snapshot(&mut native);
    assert!(!text.contains("remaps"), "{text}");
}

#[test]
fn a_message_about_a_remap_reaches_learn_and_is_answered_with_the_remap_s_state() {
    let (mut native, _) = listening();
    native.receive(r#"{"type":"reverseRemap","remap":"soft","reversed":true}"#);
    let reversed = RemapState {
        reversed: true,
        ..soft()
    };
    assert_eq!(got(&mut native), slice::from_ref(&reversed));
    native.receive(r#"{"type":"forgetRemap","remap":"soft"}"#);
    let forgotten = RemapState {
        learn: LearnState::Off,
        ..reversed
    };
    assert_eq!(got(&mut native), slice::from_ref(&forgotten));
    // Answered though it changes nothing.
    native.receive(r#"{"type":"forgetRemap","remap":"soft"}"#);
    assert_eq!(got(&mut native), slice::from_ref(&forgotten));
    native.tick();
    assert_eq!(got(&mut native), [], "each answer was the state");
    native.receive(r#"{"type":"cancelLearnRemap","remap":"soft"}"#);
    let kept = RemapState {
        learn: LearnState::Learned,
        ..forgotten
    };
    assert_eq!(got(&mut native), [kept]);
}

#[test]
fn a_remap_that_loses_its_controller_to_another_reaches_the_page_at_the_tick() {
    let (mut native, _) = listening();
    native.receive(r#"{"type":"learnRemap","remap":"sustain"}"#);
    let armed = state("sustain", LearnState::Armed, Some("CC 64"));
    assert_eq!(got(&mut native), [armed]);
    native.tick();
    assert_eq!(got(&mut native), [state("soft", LearnState::Learned, None)]);
    native.tick();
    assert_eq!(got(&mut native), [], "posted once");
}

#[test]
fn a_remap_that_changes_elsewhere_reaches_the_page_once_when_learn_says_that_one_did() {
    let (mut native, learn) = listening();
    learn.0.borrow_mut().states[0].reversed = true;
    native.tick();
    assert_eq!(got(&mut native), [], "learn's changes didn't move");
    learn.change("sustain", |state| state.learn = LearnState::Learned);
    let learned = RemapState {
        learn: LearnState::Learned,
        reversed: true,
        ..sustain()
    };
    native.tick();
    assert_eq!(got(&mut native), [learned]);
    native.tick();
    assert_eq!(got(&mut native), [], "posted once");
}

#[test]
fn a_remap_that_can_t_be_read_keeps_the_state_the_page_has_until_it_can() {
    let (mut native, learn) = listening();
    learn.0.borrow_mut().busy = true;
    native.receive(r#"{"type":"reverseRemap","remap":"sustain","reversed":true}"#);
    assert_eq!(got(&mut native), [sustain()]);
    native.tick();
    assert_eq!(got(&mut native), []);
    learn.0.borrow_mut().busy = false;
    native.tick();
    let reversed = RemapState {
        reversed: true,
        ..sustain()
    };
    assert_eq!(got(&mut native), [reversed]);
}

#[test]
fn the_remaps_of_a_snapshot_taken_while_they_can_t_be_read_come_at_a_later_tick() {
    let (mut native, learn) = native();
    learn.0.borrow_mut().busy = true;
    native.receive(&ready().to_string());
    native.outbox_mut().clear();
    learn.0.borrow_mut().busy = false;
    native.tick();
    assert_eq!(got(&mut native), [sustain(), soft()]);
}

#[test]
fn a_message_about_a_remap_that_the_plugin_lacks_is_counted_and_unanswered() {
    let (mut native, _) = listening();
    for message in [
        r#"{"type":"learnRemap","remap":"sustian"}"#,
        r#"{"type":"forgetRemap","remap":""}"#,
        r#"{"type":"cancelLearnRemap","remap":"gain"}"#,
        r#"{"type":"reverseRemap","remap":"una_corda","reversed":true}"#,
    ] {
        native.receive(message);
    }
    assert_eq!(got(&mut native), []);
    let refused = Refusals {
        unknown_remaps: 4,
        ..Refusals::default()
    };
    assert_eq!(native.refusals(), refused);
}
