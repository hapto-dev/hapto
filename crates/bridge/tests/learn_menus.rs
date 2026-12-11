//! A parameter's MIDI learn and its menu through the native side: the learn
//! state and the controller's name that each parameter's state carries, the
//! page's learn and forget, and the requests about a menu that the dispatcher
//! hands to the plugin's side, with a fake learn and a buffer standing in for
//! the page.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use hapto_bridge::{
    BoundValues, Dispatcher, LearnReading, LearnState, Learning, MenuCall, MenuItem, NativeMessage,
    PROTOCOL_VERSION, Refusals,
};
use hapto_params::{Kind, ParamDecl, ParamId, ParamSet};
use serde_json::{Value, json};

/// What the fake learn holds: each parameter's learn, and how often it
/// changed.
#[derive(Debug, Default)]
struct Held {
    changes: u64,
    learn: HashMap<ParamId, LearnReading>,
    /// Whether learn can't be read now, as while the plugin holds it.
    busy: bool,
}

/// A learn that arms and forgets at once, and moves its changes with each.
#[derive(Debug, Clone, Default)]
struct FakeLearn(Rc<RefCell<Held>>);

impl FakeLearn {
    /// Sets `param`'s state as learn's other surfaces would, with no
    /// controller, and moves the changes.
    fn set(&self, param: ParamId, state: LearnState) {
        self.put(param, state, None);
    }

    /// Makes the controller named `controller` drive `param`, as a mapping
    /// made elsewhere would, and moves the changes.
    fn map(&self, param: ParamId, controller: &str) {
        self.put(param, LearnState::Learned, Some(controller));
    }

    fn put(&self, param: ParamId, state: LearnState, controller: Option<&str>) {
        let mut held = self.0.borrow_mut();
        held.learn.insert(param, reading(state, controller));
        held.changes += 1;
    }
}

fn reading(state: LearnState, controller: Option<&str>) -> LearnReading {
    LearnReading {
        state,
        controller: controller.map(str::to_owned),
    }
}

impl Learning for FakeLearn {
    fn changes(&mut self) -> u64 {
        self.0.borrow().changes
    }

    fn read(&self, param: ParamId) -> Option<LearnReading> {
        let held = self.0.borrow();
        (!held.busy).then(|| held.learn.get(&param).cloned().unwrap_or_default())
    }

    fn learn(&mut self, param: ParamId) {
        self.set(param, LearnState::Armed);
    }

    fn forget(&mut self, param: ParamId) {
        self.set(param, LearnState::Off);
    }

    fn cancel(&mut self, param: ParamId) {
        let controller = self.read(param).and_then(|learn| learn.controller);
        let state = match controller {
            Some(_) => LearnState::Learned,
            None => LearnState::Off,
        };
        self.put(param, state, controller.as_deref());
    }
}

/// A plugin's side of one listening page, with the fake learn and the menu
/// requests that its page made.
struct Plugin {
    set: Arc<ParamSet>,
    learn: FakeLearn,
    menus: Rc<RefCell<Vec<MenuCall>>>,
    native: Dispatcher<Vec<String>>,
}

impl Plugin {
    fn new() -> Self {
        let set = ParamSet::from_decls([
            ParamDecl::new(
                "gain",
                "Gain",
                Kind::continuous(-60.0, 12.0, 0.1, None),
                0.0,
            ),
            ParamDecl::new("mix", "Mix", Kind::continuous(0.0, 1.0, 0.0, None), 1.0),
        ])
        .expect("valid declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let learn = FakeLearn::default();
        let menus: Rc<RefCell<Vec<MenuCall>>> = Rc::default();
        let into = Rc::clone(&menus);
        let native = Dispatcher::new(ui, BoundValues::new(), Vec::new())
            .with_learning(learn.clone())
            .with_menus(move |call| into.borrow_mut().push(call));
        Plugin {
            set,
            learn,
            menus,
            native,
        }
    }

    /// A plugin whose page listens, its snapshot taken.
    fn listening() -> Self {
        let mut plugin = Self::new();
        plugin.page_sends(ready());
        assert!(matches!(
            plugin.page_got()[..],
            [NativeMessage::Snapshot { .. }]
        ));
        plugin
    }

    fn id(&self, key: &str) -> ParamId {
        self.set.id(key).expect("declared")
    }

    fn page_sends(&mut self, message: Value) {
        self.native.receive(&message.to_string());
    }

    fn page_got(&mut self) -> Vec<NativeMessage> {
        std::mem::take(self.native.outbox_mut())
            .iter()
            .map(|text| serde_json::from_str(text).expect("a native message of this protocol"))
            .collect()
    }

    /// The learn state of each parameter state that the page got since the
    /// last call.
    fn learn_got(&mut self) -> Vec<(String, LearnState)> {
        self.readings_got()
            .into_iter()
            .map(|(param, learn)| (param, learn.state))
            .collect()
    }

    /// The learn state and the controller of each parameter state that the
    /// page got since the last call.
    fn readings_got(&mut self) -> Vec<(String, LearnReading)> {
        self.page_got()
            .into_iter()
            .map(|message| match message {
                NativeMessage::Param { state } => {
                    let learn = reading(state.learn, state.controller.as_deref());
                    (state.param, learn)
                }
                other => panic!("a parameter's state, got {other:?}"),
            })
            .collect()
    }

    /// Takes the menu requests that the page made since the last call.
    fn menus_got(&self) -> Vec<MenuCall> {
        std::mem::take(&mut *self.menus.borrow_mut())
    }
}

fn ready() -> Value {
    json!({ "type": "ready", "protocol": PROTOCOL_VERSION })
}

fn item(id: &str, text: &str) -> MenuItem {
    MenuItem::Item {
        id: id.to_owned(),
        text: text.to_owned(),
        enabled: true,
        checked: false,
    }
}

#[test]
fn a_snapshot_carries_each_parameter_s_learn_state() {
    let mut plugin = Plugin::new();
    plugin.learn.set(plugin.id("mix"), LearnState::Learned);
    plugin.page_sends(ready());
    let [NativeMessage::Snapshot { params, .. }] = &plugin.page_got()[..] else {
        panic!("a snapshot");
    };
    let learned: Vec<(&str, LearnState)> = params
        .iter()
        .map(|state| (state.param.as_str(), state.learn))
        .collect();
    assert_eq!(
        learned,
        [("gain", LearnState::Off), ("mix", LearnState::Learned)]
    );
}

#[test]
fn a_snapshot_names_the_controller_of_each_parameter_that_has_one() {
    let mut plugin = Plugin::new();
    plugin.learn.map(plugin.id("mix"), "CC 20");
    plugin.page_sends(ready());
    let [NativeMessage::Snapshot { params, .. }] = &plugin.page_got()[..] else {
        panic!("a snapshot");
    };
    let controllers: Vec<Option<&str>> = params
        .iter()
        .map(|state| state.controller.as_deref())
        .collect();
    assert_eq!(
        controllers,
        [None, Some("CC 20")],
        "the gain's and the mix's"
    );
}

#[test]
fn a_parameter_moved_to_another_controller_reaches_the_page_though_it_stays_learned() {
    let mut plugin = Plugin::listening();
    let gain = plugin.id("gain");
    for controller in ["CC 20", "CC 21"] {
        plugin.learn.map(gain, controller);
        plugin.native.tick();
        let learned = reading(LearnState::Learned, Some(controller));
        assert_eq!(plugin.readings_got(), [("gain".to_owned(), learned)]);
        plugin.native.tick();
        assert_eq!(plugin.page_got(), [], "posted once");
    }
}

#[test]
fn a_controller_s_name_stays_while_learn_waits_for_another_and_goes_once_it_is_forgotten() {
    let mut plugin = Plugin::listening();
    let gain = plugin.id("gain");
    plugin.learn.map(gain, "CC 20");
    plugin.native.tick();
    plugin.page_got();
    plugin.learn.put(gain, LearnState::Armed, Some("CC 20"));
    plugin.native.tick();
    let armed = reading(LearnState::Armed, Some("CC 20"));
    assert_eq!(plugin.readings_got(), [("gain".to_owned(), armed)]);
    plugin.page_sends(json!({ "type": "forget", "param": "gain" }));
    let off = reading(LearnState::Off, None);
    assert_eq!(plugin.readings_got(), [("gain".to_owned(), off)]);
}

#[test]
fn a_state_posted_for_another_reason_still_names_the_controller() {
    let mut plugin = Plugin::listening();
    plugin.learn.map(plugin.id("gain"), "CC 20");
    plugin.native.tick();
    plugin.page_got();
    let learned = reading(LearnState::Learned, Some("CC 20"));
    plugin.page_sends(json!({ "type": "set", "param": "gain", "normalized": 0.5 }));
    let expected = [("gain".to_owned(), learned)];
    assert_eq!(plugin.readings_got(), expected);
    // While learn can't be read, the state keeps the name that the page has.
    plugin.learn.0.borrow_mut().busy = true;
    plugin.page_sends(json!({ "type": "set", "param": "gain", "normalized": 0.25 }));
    assert_eq!(plugin.readings_got(), expected);
}

#[test]
fn a_learn_cancelled_from_the_page_is_answered_with_the_controller_that_it_keeps() {
    let mut plugin = Plugin::listening();
    let gain = plugin.id("gain");
    plugin.learn.put(gain, LearnState::Armed, Some("CC 20"));
    plugin.native.tick();
    plugin.page_got();
    plugin.page_sends(json!({ "type": "cancelLearn", "param": "gain" }));
    let learned = reading(LearnState::Learned, Some("CC 20"));
    assert_eq!(plugin.readings_got(), [("gain".to_owned(), learned)]);
    plugin.native.tick();
    assert_eq!(plugin.page_got(), []);
}

#[test]
fn a_learn_or_a_forget_from_the_page_reaches_learn_and_is_answered_with_the_state() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(json!({ "type": "learn", "param": "gain" }));
    assert_eq!(plugin.learn_got(), [("gain".to_owned(), LearnState::Armed)]);
    plugin.page_sends(json!({ "type": "forget", "param": "gain" }));
    assert_eq!(plugin.learn_got(), [("gain".to_owned(), LearnState::Off)]);
    // The answers are the states, so the tick has nothing more to post.
    plugin.native.tick();
    assert_eq!(plugin.page_got(), []);
}

#[test]
fn a_learn_state_that_changes_elsewhere_reaches_the_page_at_the_next_tick() {
    let mut plugin = Plugin::listening();
    plugin.learn.set(plugin.id("mix"), LearnState::Learned);
    plugin.native.tick();
    assert_eq!(
        plugin.learn_got(),
        [("mix".to_owned(), LearnState::Learned)]
    );
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [], "posted once");
}

#[test]
fn a_learn_armed_from_the_page_and_ended_elsewhere_reaches_the_page_as_off() {
    let mut plugin = Plugin::listening();
    let gain = plugin.id("gain");
    plugin.page_sends(json!({ "type": "learn", "param": "gain" }));
    assert_eq!(plugin.learn_got(), [("gain".to_owned(), LearnState::Armed)]);
    plugin.learn.set(gain, LearnState::Off);
    plugin.native.tick();
    assert_eq!(plugin.learn_got(), [("gain".to_owned(), LearnState::Off)]);
}

#[test]
fn a_learn_state_that_can_t_be_read_keeps_the_one_the_page_has() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(json!({ "type": "learn", "param": "gain" }));
    assert_eq!(plugin.learn_got(), [("gain".to_owned(), LearnState::Armed)]);
    plugin.learn.0.borrow_mut().busy = true;
    plugin.page_sends(json!({ "type": "set", "param": "gain", "normalized": 0.5 }));
    assert_eq!(plugin.learn_got(), [("gain".to_owned(), LearnState::Armed)]);
    plugin.learn.set(plugin.id("gain"), LearnState::Learned);
    plugin.native.tick();
    assert_eq!(
        plugin.learn_got(),
        [],
        "nothing posted while learn can't be read"
    );
    plugin.learn.0.borrow_mut().busy = false;
    plugin.native.tick();
    assert_eq!(
        plugin.learn_got(),
        [("gain".to_owned(), LearnState::Learned)],
        "read again at the next tick, though learn's count didn't move"
    );
}

#[test]
fn a_snapshot_taken_while_learn_can_t_be_read_gets_the_state_at_the_next_tick() {
    let mut plugin = Plugin::new();
    plugin.learn.set(plugin.id("mix"), LearnState::Learned);
    plugin.learn.0.borrow_mut().busy = true;
    plugin.page_sends(ready());
    let [NativeMessage::Snapshot { params, .. }] = &plugin.page_got()[..] else {
        panic!("a snapshot");
    };
    assert_eq!(params[1].learn, LearnState::Off, "the state the page had");
    plugin.learn.0.borrow_mut().busy = false;
    plugin.native.tick();
    assert_eq!(
        plugin.learn_got(),
        [("mix".to_owned(), LearnState::Learned)]
    );
}

#[test]
fn a_learn_state_is_read_again_only_when_learn_says_that_one_moved() {
    let mut plugin = Plugin::listening();
    let mix = plugin.id("mix");
    plugin
        .learn
        .0
        .borrow_mut()
        .learn
        .insert(mix, reading(LearnState::Armed, None));
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [], "its changes didn't move");
    plugin.learn.0.borrow_mut().changes += 1;
    plugin.native.tick();
    assert_eq!(plugin.learn_got(), [("mix".to_owned(), LearnState::Armed)]);
}

#[test]
fn a_menu_hands_on_its_point_and_the_page_s_items_and_a_choice_reaches_the_page_at_the_tick() {
    let mut plugin = Plugin::listening();
    let items = [item("copy", "Copy value"), MenuItem::Separator {}];
    plugin.page_sends(json!({
        "type": "menu", "param": "gain", "x": 40.5, "y": 12.25, "items": items,
    }));
    let gain = plugin.id("gain");
    let choice = match plugin.menus_got().pop() {
        Some(MenuCall::Open {
            param,
            x,
            y,
            items: got,
            choice,
        }) => {
            assert_eq!((param, x, y), (gain, 40.5, 12.25));
            assert_eq!(got, items);
            choice
        }
        other => panic!("a menu to open, got {other:?}"),
    };
    // The user chose the page's item.
    choice.send("copy".to_owned());
    assert_eq!(plugin.page_got(), [], "posted at the tick");
    plugin.native.tick();
    assert_eq!(
        plugin.page_got(),
        [NativeMessage::MenuChosen {
            param: "gain".to_owned(),
            item: "copy".to_owned(),
        }]
    );
}

#[test]
fn a_choice_for_a_page_that_has_reloaded_is_dropped() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(json!({ "type": "menu", "param": "gain", "x": 1.5, "y": 2.5 }));
    let Some(MenuCall::Open { choice, .. }) = plugin.menus_got().pop() else {
        panic!("a menu to open");
    };
    plugin.page_sends(ready());
    plugin.page_got();
    choice.send("copy".to_owned());
    plugin.native.tick();
    assert_eq!(plugin.page_got(), []);
}

#[test]
fn a_list_is_answered_with_its_items_and_a_list_dropped_unsent_with_none() {
    let mut plugin = Plugin::listening();
    let gain = plugin.id("gain");
    plugin.page_sends(json!({ "type": "listMenu", "param": "gain" }));
    let Some(MenuCall::List { param, list }) = plugin.menus_got().pop() else {
        panic!("a menu to list");
    };
    assert_eq!(param, gain);
    list.send(vec![item("learn", "Learn MIDI controller")]);
    plugin.page_sends(json!({ "type": "listMenu", "param": "mix" }));
    drop(plugin.menus_got());
    plugin.native.tick();
    assert_eq!(
        plugin.page_got(),
        [
            NativeMessage::MenuItems {
                param: "gain".to_owned(),
                items: vec![item("learn", "Learn MIDI controller")],
            },
            NativeMessage::MenuItems {
                param: "mix".to_owned(),
                items: vec![],
            },
        ]
    );
}

#[test]
fn a_choose_hands_the_item_on() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(json!({ "type": "choose", "param": "mix", "item": "host:3" }));
    let mix = plugin.id("mix");
    match &plugin.menus_got()[..] {
        [MenuCall::Choose { param, item }] => assert_eq!((*param, item.as_str()), (mix, "host:3")),
        other => panic!("a choice to run, got {other:?}"),
    }
    assert_eq!(plugin.page_got(), []);
}

#[test]
fn a_learn_or_a_menu_for_a_parameter_that_isn_t_listed_is_counted_and_a_list_of_it_is_empty() {
    let mut plugin = Plugin::listening();
    for message in [
        json!({ "type": "learn", "param": "drive" }),
        json!({ "type": "forget", "param": "drive" }),
        json!({ "type": "cancelLearn", "param": "drive" }),
        json!({ "type": "menu", "param": "drive", "x": 0.5, "y": 0.5 }),
        json!({ "type": "listMenu", "param": "drive" }),
        json!({ "type": "choose", "param": "drive", "item": "learn" }),
    ] {
        plugin.page_sends(message);
    }
    assert_eq!(plugin.menus_got().len(), 0);
    plugin.native.tick();
    // The page's list is answered, so it never waits for good.
    assert_eq!(
        plugin.page_got(),
        [NativeMessage::MenuItems {
            param: "drive".to_owned(),
            items: Vec::new(),
        }]
    );
    assert_eq!(
        plugin.native.refusals(),
        Refusals {
            unknown_params: 6,
            ..Refusals::default()
        }
    );
}
