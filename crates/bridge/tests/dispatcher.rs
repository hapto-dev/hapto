//! The native side of the protocol, driven as a page drives it: each rule the
//! `Dispatcher` keeps, with a buffer standing in for the page and the host's
//! event drain and an undo history showing what the plugin's other sides see.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::Arc;

use hapto_bridge::{
    Answer, BoundValues, Call, CallResult, Dispatcher, NativeMessage, PROTOCOL_VERSION, ParamState,
    Refusals, ValueState,
};
use hapto_params::{
    HostEvent, HostEventDrain, Kind, LiveValue, LiveWriter, Origin, ParamDecl, ParamId, ParamSet,
    UiParams, host_id, text,
};
use hapto_undo::{Bound, History};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};

const MODES: [&str; 3] = ["Clean", "Warm", "Hot"];

/// A plugin's side of one page: its parameters and two plain values, the
/// handle its page writes through, the host's drain, an undo history of both
/// parameters and the label, and the native side under test.
struct Plugin {
    set: Arc<ParamSet>,
    ui: UiParams,
    host: HostEventDrain,
    history: History,
    /// Bound for the page second, and enrolled in undo.
    label: hapto_params::Value<String>,
    /// Bound for the page first, and not enrolled.
    zoom: hapto_params::Value<f64>,
    native: Dispatcher<Vec<String>>,
}

impl Plugin {
    /// A plugin whose page's calls go nowhere, so each is answered with an
    /// error.
    fn new() -> Self {
        Self::with(None)
    }

    /// A plugin whose page's calls go to `calls`, when it is given.
    fn with(calls: Option<Box<dyn FnMut(Call)>>) -> Self {
        let set = ParamSet::from_decls([
            ParamDecl::new(
                "gain",
                "Gain",
                Kind::continuous(-60.0, 12.0, 0.1, None),
                0.0,
            )
            .with_unit("dB"),
            ParamDecl::new("mode", "Mode", Kind::Choice(&MODES), 0.0),
        ])
        .expect("valid declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let host = set.take_host_event_drain().expect("the first drain");
        let history = History::new(&ui, Bound::default()).expect("the first history");
        for id in set.ids() {
            history.enroll_param(id).expect("a listed parameter");
        }
        let label = hapto_params::Value::new(String::from("Untitled"), &set);
        history.enroll(&label, "Rename").expect("a new value");
        let zoom = hapto_params::Value::new(1.0, &set);
        let values = BoundValues::new()
            .value("zoom", &zoom)
            .value("label", &label);
        let mut native = Dispatcher::new(ui.clone(), values, Vec::new());
        if let Some(calls) = calls {
            native = native.with_calls(calls);
        }
        Plugin {
            set,
            ui,
            host,
            history,
            label,
            zoom,
            native,
        }
    }

    fn gain(&self) -> ParamId {
        self.set.id("gain").expect("declared")
    }

    /// Hands the native side what the page sent.
    fn page_sends(&mut self, message: Value) {
        self.native.receive(&message.to_string());
    }

    /// What the page was sent since the last call.
    fn page_got(&mut self) -> Vec<NativeMessage> {
        std::mem::take(self.native.outbox_mut())
            .iter()
            .map(|text| serde_json::from_str(text).expect("a native message of this protocol"))
            .collect()
    }

    /// A page that is listening: its `ready` answered, and the answer taken.
    fn listening() -> Self {
        let mut plugin = Self::new();
        plugin.page_sends(ready(PROTOCOL_VERSION));
        assert!(matches!(
            plugin.page_got()[..],
            [NativeMessage::Snapshot { .. }]
        ));
        plugin
    }

    /// What the host was told since the last call.
    fn host_heard(&mut self) -> Vec<HostEvent> {
        let mut heard = Vec::new();
        self.host.drain(|event| heard.push(event));
        heard
    }
}

fn ready(protocol: u32) -> Value {
    json!({ "type": "ready", "protocol": protocol })
}

fn begin(param: &str) -> Value {
    json!({ "type": "gestureBegin", "param": param })
}

fn set(param: &str, normalized: f64) -> Value {
    json!({ "type": "set", "param": param, "normalized": normalized })
}

fn end(param: &str) -> Value {
    json!({ "type": "gestureEnd", "param": param })
}

fn step(param: &str, steps: i32) -> Value {
    json!({ "type": "step", "param": param, "steps": steps })
}

fn reset(param: &str) -> Value {
    json!({ "type": "reset", "param": param })
}

fn enter(param: &str, text: &str) -> Value {
    json!({ "type": "enter", "param": param, "text": text })
}

fn invoke(call: u32, command: &str, args: Value) -> Value {
    json!({ "type": "invoke", "call": call, "command": command, "args": args })
}

fn set_value(key: &str, value: Value) -> Value {
    json!({ "type": "setValue", "key": key, "value": value })
}

/// The state of the value `key` the page was sent.
fn value(key: &str, value: Value) -> NativeMessage {
    NativeMessage::Value {
        state: ValueState {
            key: key.to_owned(),
            value: raw(&value),
        },
    }
}

/// The JSON text that serde writes for `value`, as a call's result or a
/// channel's message carries it.
fn raw(value: &impl Serialize) -> Box<RawValue> {
    to_raw_value(value).expect("JSON")
}

/// The state of `param` the page was sent, as `normalized` and `text`.
fn param(param: &str, normalized: f64, text: &str) -> NativeMessage {
    let state: ParamState = serde_json::from_value(json!({
        "param": param, "normalized": normalized, "text": text, "learn": "unavailable",
    }))
    .expect("a parameter state");
    NativeMessage::Param { state }
}

/// The text of the one parameter state the page was sent since the last
/// call.
fn answered_text(plugin: &mut Plugin) -> String {
    match &plugin.page_got()[..] {
        [NativeMessage::Param { state }] => state.text.clone(),
        other => panic!("one parameter state, got {other:?}"),
    }
}

fn begins_and_ends(heard: &[HostEvent]) -> (usize, usize) {
    let begins = heard
        .iter()
        .filter(|event| matches!(event, HostEvent::Begin(_)))
        .count();
    let ends = heard
        .iter()
        .filter(|event| matches!(event, HostEvent::End(_)))
        .count();
    (begins, ends)
}

#[test]
fn a_ready_of_this_version_is_answered_with_every_parameter_and_value_in_order() {
    let mut plugin = Plugin::new();
    plugin.ui.write(plugin.gain(), -12.0);
    plugin.label.set(String::from("Lead"));
    plugin.page_sends(ready(PROTOCOL_VERSION));
    let expected: NativeMessage = serde_json::from_value(json!({
        "type": "snapshot",
        "protocol": PROTOCOL_VERSION,
        "params": [
            { "param": "gain", "normalized": 48.0 / 72.0, "text": "-12 dB", "learn": "unavailable" },
            { "param": "mode", "normalized": 0.0, "text": "Clean", "learn": "unavailable" },
        ],
        // In the order they were bound, not by key.
        "values": [
            { "key": "zoom", "value": 1.0 },
            { "key": "label", "value": "Lead" },
        ],
    }))
    .expect("a snapshot");
    assert_eq!(plugin.page_got(), [expected]);
}

#[test]
fn a_ready_of_another_version_is_rejected_with_this_sides_version() {
    for protocol in [PROTOCOL_VERSION - 1, PROTOCOL_VERSION + 1, u32::MAX] {
        let mut plugin = Plugin::new();
        plugin.page_sends(ready(protocol));
        let [
            NativeMessage::Reject {
                protocol: native,
                message,
            },
        ] = &plugin.page_got()[..]
        else {
            panic!("a reject for protocol {protocol}");
        };
        assert_eq!(*native, PROTOCOL_VERSION);
        assert!(message.contains(&protocol.to_string()), "{message}");
        // A rejected page is not listening: no change is posted to it.
        plugin.set.audio().host_write(plugin.gain(), 1.0);
        plugin.native.tick();
        assert!(plugin.page_got().is_empty());
    }
}

#[test]
fn a_reject_ends_the_session_before_it_too() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(ready(PROTOCOL_VERSION + 1));
    assert!(!plugin.ui.is_open(plugin.gain()));
    let (begins, ends) = begins_and_ends(&plugin.host_heard());
    assert_eq!((begins, ends), (1, 1));
}

#[test]
fn every_set_and_gesture_end_is_answered_changed_or_not() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(set("gain", 0.75));
    plugin.page_sends(set("gain", 0.75));
    plugin.page_sends(end("gain")); // with no gesture open
    let answer = param("gain", 0.75, "-6 dB");
    assert_eq!(plugin.page_got(), [answer.clone(), answer.clone(), answer]);
}

#[test]
fn a_set_is_snapped_and_answered_with_the_snapped_value() {
    let mut plugin = Plugin::listening();
    // 0.4 of the mode's three choices rounds to the second, at 0.5.
    plugin.page_sends(set("mode", 0.4));
    assert_eq!(plugin.page_got(), [param("mode", 0.5, "Warm")]);
    let mode = plugin.set.id("mode").expect("declared");
    assert_eq!(plugin.set.value(mode), 1.0);
}

#[test]
fn a_step_moves_by_the_parameters_own_step_and_is_answered() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(step("gain", 1));
    assert_eq!(answered_text(&mut plugin), "0.1 dB");
    plugin.page_sends(step("gain", -10));
    assert_eq!(answered_text(&mut plugin), "-0.9 dB");
    // A choice moves by one label, and stops at the last.
    plugin.page_sends(step("mode", 1));
    assert_eq!(answered_text(&mut plugin), "Warm");
    plugin.page_sends(step("mode", 5));
    assert_eq!(answered_text(&mut plugin), "Hot");
    plugin.page_sends(step("mode", 1));
    assert_eq!(answered_text(&mut plugin), "Hot", "answered, unchanged");
}

#[test]
fn a_step_outside_a_drag_is_one_host_gesture_and_one_undo_step() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(step("gain", 1));
    assert_eq!(begins_and_ends(&plugin.host_heard()), (1, 1));
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
}

#[test]
fn a_step_a_reset_and_an_entry_inside_a_drag_join_it() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    plugin.page_sends(step("gain", 1));
    plugin.page_sends(reset("gain"));
    plugin.page_sends(enter("gain", "-3 dB"));
    plugin.page_sends(end("gain"));
    assert_eq!(begins_and_ends(&plugin.host_heard()), (1, 1));
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
    assert_eq!(plugin.set.value(plugin.gain()), -3.0);
}

#[test]
fn a_step_or_an_entry_inside_a_drag_starts_from_the_value_the_drag_shows() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    // Automation reaches the store, which the drag doesn't show.
    plugin.set.audio().host_write(plugin.gain(), 1.0);
    plugin.page_got();
    plugin.page_sends(step("gain", 1));
    assert_eq!(answered_text(&mut plugin), "-5.9 dB");

    let mode = plugin.set.id("mode").expect("declared");
    plugin.page_sends(begin("mode"));
    plugin.page_sends(set("mode", 0.5));
    plugin.set.audio().host_write(mode, 1.0);
    plugin.page_got();
    // An unknown label keeps the value that the drag shows.
    plugin.page_sends(enter("mode", "Lukewarm"));
    assert_eq!(answered_text(&mut plugin), "Warm");
}

#[test]
fn a_reset_returns_to_the_default() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(set("gain", 0.75));
    plugin.page_sends(reset("gain"));
    assert_eq!(plugin.page_got()[1], param("gain", 60.0 / 72.0, "0 dB"));
    assert_eq!(plugin.set.value(plugin.gain()), 0.0);
}

#[test]
fn an_entry_is_read_in_the_parameters_units_and_unreadable_text_changes_nothing() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(enter("gain", "-12.5 dB"));
    assert_eq!(answered_text(&mut plugin), "-12.5 dB");
    plugin.page_sends(enter("gain", "-6.04"));
    assert_eq!(
        answered_text(&mut plugin),
        "-6 dB",
        "snapped, the unit optional"
    );
    plugin.page_sends(enter("mode", "hot"));
    assert_eq!(answered_text(&mut plugin), "Hot");

    plugin.host_heard();
    plugin.page_sends(enter("gain", "loud"));
    assert_eq!(answered_text(&mut plugin), "-6 dB", "answered, unchanged");
    assert!(plugin.host_heard().is_empty());
    assert_eq!(plugin.native.refusals(), Refusals::default());
}

/// A gain's text, with its bottom as -inf.
fn gain_text(db: f32) -> String {
    text::decibels(db, -60.0)
}

#[test]
fn a_declaration_s_format_is_the_page_s_text_and_its_parse_reads_an_entry() {
    let set = ParamSet::from_decls([
        ParamDecl::new(
            "freq",
            "Frequency",
            Kind::continuous(20.0, 20_000.0, 1.0, None),
            1_000.0,
        )
        .with_format(text::hertz)
        .with_parse(text::parse_hertz),
        ParamDecl::new(
            "gain",
            "Gain",
            Kind::continuous(-60.0, 12.0, 0.1, None),
            0.0,
        )
        .with_unit("dB")
        .with_format(gain_text)
        .with_parse(text::parse_decibels),
    ])
    .expect("valid declarations");
    let ui = set.take_ui().expect("the first UI handle");
    let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::new());
    let texts = |native: &mut Dispatcher<Vec<String>>, sent: Value| {
        native.receive(&sent.to_string());
        std::mem::take(native.outbox_mut())
            .iter()
            .map(|text| serde_json::from_str(text).expect("a native message"))
            .flat_map(|message| match message {
                NativeMessage::Snapshot { params, .. } => params,
                NativeMessage::Param { state } => vec![state],
                other => panic!("a parameter's state, got {other:?}"),
            })
            .map(|state| state.text)
            .collect::<Vec<_>>()
    };

    // The format's text, with the unit after it where the declaration has
    // one.
    assert_eq!(
        texts(&mut native, ready(PROTOCOL_VERSION)),
        ["1.00 kHz", "0.0 dB"]
    );
    let freq = set.id("freq").expect("declared");
    let gain = set.id("gain").expect("declared");
    assert_eq!(texts(&mut native, enter("freq", "12k")), ["12.00 kHz"]);
    assert_eq!(set.value(freq), 12_000.0);
    // The parse reads "-inf", without the unit, as the range's bottom.
    assert_eq!(texts(&mut native, enter("gain", "-inf dB")), ["-inf dB"]);
    assert_eq!(set.value(gain), -60.0);
    // Text that the parse doesn't read changes nothing, and is answered.
    assert_eq!(texts(&mut native, enter("freq", "fast")), ["12.00 kHz"]);
    assert_eq!(set.value(freq), 12_000.0);
    // A parsed value between steps snaps, and one past the end clamps.
    assert_eq!(texts(&mut native, enter("freq", "440.4 Hz")), ["440 Hz"]);
    assert_eq!(texts(&mut native, enter("freq", "50k")), ["20.00 kHz"]);
}

#[test]
fn a_set_outside_a_drag_is_one_host_gesture_and_one_undo_step() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(set("gain", 0.75));
    let heard = plugin.host_heard();
    let gain = plugin.gain();
    assert_eq!(
        heard,
        [
            HostEvent::Begin(gain),
            HostEvent::Value {
                id: gain,
                normalized: 0.75
            },
            HostEvent::End(gain),
        ]
    );
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
    // A set that changes nothing opens no gesture and records nothing.
    plugin.page_sends(set("gain", 0.75));
    assert!(plugin.host_heard().is_empty());
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
}

#[test]
fn a_drag_is_one_host_gesture_and_one_undo_step_however_many_sets() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    for normalized in [0.6, 0.7, 0.75] {
        plugin.page_sends(set("gain", normalized));
    }
    assert!(plugin.ui.is_open(plugin.gain()), "open until the end");
    plugin.page_sends(end("gain"));
    let (begins, ends) = begins_and_ends(&plugin.host_heard());
    assert_eq!((begins, ends), (1, 1));
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
    assert_eq!(plugin.set.value(plugin.gain()), -6.0);
    // The undo replays to before the drag, and the next tick tells the page.
    assert_eq!(plugin.history.undo(), Ok(true));
    plugin.page_got();
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [param("gain", 60.0 / 72.0, "0 dB")]);
}

#[test]
fn two_gestures_on_one_parameter_reach_the_host_as_one() {
    let mut plugin = Plugin::listening();
    // Two controls on the page drag the gain at once.
    plugin.page_sends(begin("gain"));
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    plugin.page_sends(end("gain"));
    assert!(
        plugin.ui.is_open(plugin.gain()),
        "the second control's drag"
    );
    plugin.page_sends(end("gain"));
    assert!(!plugin.ui.is_open(plugin.gain()));
    let (begins, ends) = begins_and_ends(&plugin.host_heard());
    assert_eq!((begins, ends), (1, 1));
    // Each end is answered.
    let answers = plugin.page_got();
    assert_eq!(answers.len(), 3, "{answers:?}");
}

#[test]
fn a_repeated_ready_mid_drag_closes_the_drag_once_and_answers_again() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    plugin.page_got();
    // A reload: the new page announces itself mid-drag.
    plugin.page_sends(ready(PROTOCOL_VERSION));
    assert!(!plugin.ui.is_open(plugin.gain()));
    let got = plugin.page_got();
    let [NativeMessage::Snapshot { params, .. }] = &got[..] else {
        panic!("a snapshot, got {got:?}");
    };
    assert_eq!(params[0].text, "-6 dB", "the drag's value stands");
    // The old page's end comes late: it is answered, and closes nothing more.
    plugin.page_sends(end("gain"));
    assert_eq!(plugin.page_got(), [param("gain", 0.75, "-6 dB")]);
    let (begins, ends) = begins_and_ends(&plugin.host_heard());
    assert_eq!((begins, ends), (1, 1));
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1, "the drag is one step");
}

#[test]
fn a_load_that_lands_mid_drag_reaches_the_page_at_the_drags_end() {
    let mut plugin = Plugin::listening();
    let gain = plugin.gain();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    plugin.page_got();
    // The host loads a project while the page drags.
    plugin.set.program().load().restore(gain, 3.0);
    assert_eq!(plugin.set.value(gain), 3.0);
    // The page keeps the drag: the tick holds the load back.
    plugin.native.tick();
    assert!(plugin.page_got().is_empty());
    // A set during the drag writes over the load, as a user's would.
    plugin.page_sends(set("gain", 0.5));
    assert_eq!(plugin.page_got(), [param("gain", 0.5, "-24 dB")]);
    assert_eq!(plugin.set.value(gain), -24.0);
    plugin.set.program().load().restore(gain, 3.0);
    // The end is answered with the store: the load's value.
    plugin.page_sends(end("gain"));
    assert_eq!(plugin.page_got(), [param("gain", 63.0 / 72.0, "3 dB")]);
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "posted once");
}

#[test]
fn a_change_by_the_host_by_undo_and_by_a_load_reaches_the_page_at_the_next_tick() {
    let mut plugin = Plugin::listening();
    let gain = plugin.gain();
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "nothing moved");

    plugin.set.audio().host_write(gain, 0.75);
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [param("gain", 0.75, "-6 dB")]);

    plugin.ui.write(gain, -12.0); // another surface, recorded by undo
    plugin.history.tick();
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [param("gain", 48.0 / 72.0, "-12 dB")]);
    assert_eq!(plugin.history.undo(), Ok(true));
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [param("gain", 0.75, "-6 dB")]);

    plugin.set.program().load().restore(gain, 3.0);
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [param("gain", 63.0 / 72.0, "3 dB")]);

    // Many writes between two ticks reach the page as the latest, once.
    for normalized in [0.1, 0.2, 0.3] {
        plugin.set.audio().host_write(gain, normalized);
    }
    plugin.native.tick();
    assert_eq!(plugin.page_got().len(), 1);
}

#[test]
fn nothing_is_posted_before_the_first_ready() {
    let mut plugin = Plugin::new();
    plugin.set.audio().host_write(plugin.gain(), 1.0);
    plugin.label.set(String::from("Lead"));
    plugin.native.tick();
    assert!(plugin.page_got().is_empty());
}

#[test]
fn a_load_an_undo_and_the_plugins_own_write_of_a_value_reach_the_page_at_the_next_tick_once() {
    let mut plugin = Plugin::listening();
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "nothing moved");

    // The plugin renames itself, as its own code or another surface would.
    plugin.label.set(String::from("Lead"));
    plugin.history.tick();
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [value("label", json!("Lead"))]);
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "posted once");

    assert_eq!(plugin.history.undo(), Ok(true));
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [value("label", json!("Untitled"))]);

    // A load writes the value as a restore.
    plugin
        .label
        .set_from(String::from("Loaded"), Origin::Restore);
    plugin.native.tick();
    assert_eq!(plugin.page_got(), [value("label", json!("Loaded"))]);

    // Many writes between two ticks reach the page as the latest, once, and
    // each value as its own message.
    for zoom in [1.5, 2.0, 3.0] {
        plugin.zoom.set(zoom);
    }
    plugin.label.set(String::from("Pad"));
    plugin.native.tick();
    assert_eq!(
        plugin.page_got(),
        [value("zoom", json!(3.0)), value("label", json!("Pad"))]
    );
}

#[test]
fn a_value_refreshed_at_each_tick_is_posted_only_as_it_changes() {
    let mut plugin = Plugin::listening();
    for zoom in [1.0, 2.0, 2.0, 2.0, 1.0] {
        plugin.zoom.set_if_changed(zoom);
        plugin.native.tick();
    }
    let posted = [value("zoom", json!(2.0)), value("zoom", json!(1.0))];
    assert_eq!(plugin.page_got(), posted);
}

#[test]
fn a_set_value_is_the_users_write_one_undo_step_and_is_answered() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(set_value("label", json!("Lead")));
    assert_eq!(plugin.label.read().origin, Origin::User);
    assert_eq!(plugin.page_got(), [value("label", json!("Lead"))]);
    // The answer showed it: the tick does not post it again.
    plugin.native.tick();
    assert!(plugin.page_got().is_empty());
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
    assert_eq!(plugin.history.undo(), Ok(true));
    assert_eq!(plugin.label.get(), "Untitled");
    // A value no undo enrolled is stored and answered the same way.
    plugin.page_sends(set_value("zoom", json!(2)));
    assert_eq!(plugin.zoom.get(), 2.0);
    assert_eq!(plugin.page_got(), [value("zoom", json!(2.0))]);
    assert_eq!(plugin.native.refusals(), Refusals::default());
}

#[test]
fn a_set_value_of_the_wrong_type_stores_nothing_is_counted_and_answered_with_the_value_held() {
    let mut plugin = Plugin::listening();
    plugin.label.set(String::from("Lead"));
    plugin.native.tick();
    plugin.page_got();
    let changes = plugin.label.changes();
    // A page sends an absent value as null, which no string decodes from.
    plugin.page_sends(json!({ "type": "setValue", "key": "label" }));
    plugin.page_sends(set_value("label", json!(42)));
    plugin.page_sends(set_value("zoom", json!("big")));
    assert_eq!(plugin.label.changes(), changes, "nothing stored");
    assert_eq!(plugin.label.get(), "Lead");
    assert_eq!(
        plugin.page_got(),
        [
            value("label", json!("Lead")),
            value("label", json!("Lead")),
            value("zoom", json!(1.0)),
        ]
    );
    assert_eq!(
        plugin.native.refusals(),
        Refusals {
            mistyped_values: 3,
            ..Refusals::default()
        }
    );
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1, "the plugin's own rename alone");
}

/// A listening page of one live value, `level`, which the processor writes.
struct Metered {
    set: Arc<ParamSet>,
    level: LiveValue<f32>,
    writer: LiveWriter<f32>,
    native: Dispatcher<Vec<String>>,
}

impl Metered {
    fn listening() -> Self {
        let set = ParamSet::from_decls([]).expect("no declarations");
        let ui = set.take_ui().expect("the first UI handle");
        let level = LiveValue::new(0.0, &set);
        let values = BoundValues::new().live_value("level", &level);
        let mut native = Dispatcher::new(ui, values, Vec::new());
        native.receive(&ready(PROTOCOL_VERSION).to_string());
        native.outbox_mut().clear();
        Metered {
            writer: level.writer(),
            set,
            level,
            native,
        }
    }

    /// One tick of the plugin, as its engine and then its editor run it.
    fn tick(&mut self) {
        self.set.tick_live(true);
        self.native.tick();
    }

    /// What the page was sent since the last call.
    fn page_got(&mut self) -> Vec<NativeMessage> {
        std::mem::take(self.native.outbox_mut())
            .iter()
            .map(|text| serde_json::from_str(text).expect("a native message of this protocol"))
            .collect()
    }
}

#[test]
fn a_live_value_reaches_the_page_at_the_tick_and_once_however_often_it_is_written() {
    let mut plugin = Metered::listening();
    for block in 0..100_u8 {
        plugin.writer.write_max(f32::from(block) / 100.0);
    }
    plugin.tick();
    plugin.tick();
    let [NativeMessage::Value { state }] = &plugin.page_got()[..] else {
        panic!("one message");
    };
    assert_eq!(state.key, "level");
    assert_eq!(state.value.get(), "0.99");
}

#[test]
fn a_live_value_that_hasnt_changed_or_is_a_nan_at_every_tick_posts_nothing() {
    let mut plugin = Metered::listening();
    plugin.writer.write(0.5);
    plugin.tick();
    assert_eq!(plugin.page_got(), [value("level", json!(0.5))]);
    for _ in 0..3 {
        plugin.writer.write(0.5);
        plugin.tick();
    }
    assert!(plugin.page_got().is_empty());
    for _ in 0..3 {
        plugin.writer.write(f32::NAN);
        plugin.tick();
    }
    assert_eq!(plugin.page_got(), [value("level", json!(0.0))]);
}

#[test]
fn a_snapshot_holds_a_live_value_as_the_last_tick_took_it() {
    let mut plugin = Metered::listening();
    plugin.native.end_session();
    plugin.writer.write(0.5);
    plugin.tick();
    assert!(plugin.page_got().is_empty(), "no page is listening");
    plugin.native.receive(&ready(PROTOCOL_VERSION).to_string());
    let got = plugin.page_got();
    let [NativeMessage::Snapshot { values, .. }] = &got[..] else {
        panic!("a snapshot, got {got:?}");
    };
    assert_eq!(values[0].value.get(), "0.5");
}

#[test]
fn an_f32_reaches_the_page_as_its_own_shortest_text() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let level = hapto_params::Value::new(-23.4_f32, &set);
    let peaks = LiveValue::new([0.0_f32; 2], &set);
    let values = BoundValues::new()
        .value("level", &level)
        .live_value("peaks", &peaks);
    let ui = set.take_ui().expect("the first UI handle");
    let mut native = Dispatcher::new(ui, values, Vec::new());
    native.receive(&ready(PROTOCOL_VERSION).to_string());
    let snapshot = std::mem::take(native.outbox_mut());
    assert!(
        snapshot[0].ends_with(
            r#""values":[{"key":"level","value":-23.4},{"key":"peaks","value":[0.0,0.0]}]}"#
        ),
        "{snapshot:?}"
    );

    // Through a `serde_json::Value`, these would reach the page as
    // 0.10000000149011612, -6.019999980926514 and 0.33000001311302185.
    let mut writer = peaks.writer();
    level.set(0.1);
    writer.write([-6.02, 0.33]);
    set.tick_live(true);
    native.tick();
    assert_eq!(
        std::mem::take(native.outbox_mut()),
        [
            r#"{"type":"value","state":{"key":"level","value":0.1}}"#,
            r#"{"type":"value","state":{"key":"peaks","value":[-6.02,0.33]}}"#,
        ]
    );
}

#[test]
fn an_f64_reaches_the_page_with_its_full_precision() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let zoom = hapto_params::Value::new(0.1_f64 + 0.2, &set);
    let values = BoundValues::new().value("zoom", &zoom);
    let ui = set.take_ui().expect("the first UI handle");
    let mut native = Dispatcher::new(ui, values, Vec::new());
    native.receive(&ready(PROTOCOL_VERSION).to_string());
    let snapshot = std::mem::take(native.outbox_mut());
    assert!(
        snapshot[0].ends_with(r#""values":[{"key":"zoom","value":0.30000000000000004}]}"#),
        "{snapshot:?}"
    );
    for (value, text) in [
        (f64::from(-23.4_f32), "-23.399999618530273"),
        (std::f64::consts::PI, "3.141592653589793"),
        (1.0 / 3.0, "0.3333333333333333"),
    ] {
        zoom.set(value);
        native.tick();
        assert_eq!(
            std::mem::take(native.outbox_mut()),
            [format!(
                r#"{{"type":"value","state":{{"key":"zoom","value":{text}}}}}"#
            )]
        );
    }
}

/// The text of the snapshot that a page gets of `values`, which are bound
/// over `set`.
fn snapshot_of(set: &Arc<ParamSet>, values: BoundValues) -> String {
    let ui = set.take_ui().expect("the first UI handle");
    let mut native = Dispatcher::new(ui, values, Vec::new());
    native.receive(&ready(PROTOCOL_VERSION).to_string());
    native.outbox_mut().remove(0)
}

#[test]
fn a_value_that_serde_cannot_write_panics_in_debug_and_is_null_in_release() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    // JSON has no key that is a pair of numbers.
    let pairs = hapto_params::Value::new(BTreeMap::from([((1_u8, 2_u8), 3_u8)]), &set);
    let values = BoundValues::new().value("pairs", &pairs);
    // Nothing that the closure uses is read again after a panic.
    let snapshot = std::panic::catch_unwind(AssertUnwindSafe(|| snapshot_of(&set, values)));
    if cfg!(debug_assertions) {
        let panic = snapshot.expect_err("a debug build panics");
        let message = panic.downcast_ref::<String>().expect("a formatted message");
        assert!(
            message.contains("serde cannot write a bound value as JSON")
                && message.contains("key must be a string"),
            "{message}"
        );
    } else {
        let snapshot = snapshot.expect("a release build sends null");
        assert!(
            snapshot.ends_with(r#""values":[{"key":"pairs","value":null}]}"#),
            "{snapshot}"
        );
    }
}

#[test]
fn a_non_finite_float_reaches_the_page_as_null() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let single = hapto_params::Value::new([f32::NAN, f32::INFINITY, f32::NEG_INFINITY], &set);
    let double = hapto_params::Value::new([f64::NAN, f64::INFINITY, f64::NEG_INFINITY], &set);
    let values = BoundValues::new()
        .value("single", &single)
        .value("double", &double);
    let snapshot = snapshot_of(&set, values);
    assert!(
        snapshot.ends_with(
            r#""values":[{"key":"single","value":[null,null,null]},{"key":"double","value":[null,null,null]}]}"#
        ),
        "{snapshot}"
    );
}

/// A struct whose fields are not in alphabetical order.
#[derive(Clone, Serialize, Deserialize)]
struct Mix {
    wet: f32,
    dry: f32,
    balance: f32,
}

#[test]
fn a_structs_fields_come_in_declaration_order_and_a_btree_maps_keys_sorted() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let mix = Mix {
        wet: 0.5,
        dry: 1.0,
        balance: -0.25,
    };
    let mix = hapto_params::Value::new(mix, &set);
    let sends = [("reverb", 2_u8), ("delay", 1), ("chorus", 3)];
    let sends =
        hapto_params::Value::new(BTreeMap::from(sends.map(|(k, v)| (k.to_owned(), v))), &set);
    let values = BoundValues::new().value("mix", &mix).value("sends", &sends);
    let snapshot = snapshot_of(&set, values);
    assert!(
        snapshot.ends_with(
            r#""values":[{"key":"mix","value":{"wet":0.5,"dry":1.0,"balance":-0.25}},{"key":"sends","value":{"chorus":3,"delay":1,"reverb":2}}]}"#
        ),
        "{snapshot}"
    );
}

/// A dispatcher whose page listens, with `level` bound as a plain value. Each
/// call sends the `f32` `-23.4` through the page's channel 5 and returns it.
fn listening_to(set: &Arc<ParamSet>, level: &hapto_params::Value<f32>) -> Dispatcher<Vec<String>> {
    let ui = set.take_ui().expect("the first UI handle");
    let values = BoundValues::new().value("level", level);
    let mut native = Dispatcher::new(ui, values, Vec::new()).with_calls(|call: Call| {
        // As `hapto-host` writes a command's result and a channel's message.
        let level = to_raw_value(&-23.4_f32).expect("JSON");
        assert!(call.channels.message(5, level.clone()));
        call.answer.send(Ok(level));
    });
    native.receive(&ready(PROTOCOL_VERSION).to_string());
    native
}

#[test]
fn an_f32_reaches_the_page_as_the_same_text_from_a_value_a_reply_a_channel_and_an_event() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let level = hapto_params::Value::new(-23.4_f32, &set);
    let mut native = listening_to(&set, &level);
    let args = json!({ "levels": "__CHANNEL__:5" });
    native.receive(&invoke(1, "level", args).to_string());
    native.tick();
    native.event("level", -23.4_f32);
    let posted = std::mem::take(native.outbox_mut());
    assert!(
        posted[0].ends_with(r#""values":[{"key":"level","value":-23.4}]}"#),
        "{posted:?}"
    );
    assert_eq!(
        posted[1..],
        [
            r#"{"type":"channel","channel":5,"message":-23.4}"#,
            r#"{"type":"reply","call":1,"result":{"status":"ok","value":-23.4}}"#,
            r#"{"type":"event","name":"level","payload":-23.4}"#,
        ]
    );
}

#[test]
fn an_events_non_finite_float_reaches_the_page_as_null() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let level = hapto_params::Value::new(0.0_f32, &set);
    let mut native = listening_to(&set, &level);
    native.outbox_mut().clear();
    native.event("single", [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]);
    native.event("double", [f64::NAN, f64::INFINITY, f64::NEG_INFINITY]);
    assert_eq!(
        std::mem::take(native.outbox_mut()),
        [
            r#"{"type":"event","name":"single","payload":[null,null,null]}"#,
            r#"{"type":"event","name":"double","payload":[null,null,null]}"#,
        ]
    );
}

#[test]
fn an_event_that_serde_cannot_write_panics_in_debug_and_is_null_in_release() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let level = hapto_params::Value::new(0.0_f32, &set);
    let mut native = listening_to(&set, &level);
    native.outbox_mut().clear();
    // JSON has no key that is a pair of numbers.
    let pairs = BTreeMap::from([((1_u8, 2_u8), 3_u8)]);
    // Nothing that the closure uses is read again after a panic.
    let sent = std::panic::catch_unwind(AssertUnwindSafe(|| native.event("pairs", &pairs)));
    if cfg!(debug_assertions) {
        let panic = sent.expect_err("a debug build panics");
        let message = panic.downcast_ref::<String>().expect("a formatted message");
        assert!(
            message.contains("serde cannot write an event's payload as JSON")
                && message.contains("key must be a string"),
            "{message}"
        );
    } else {
        sent.expect("a release build sends null");
        assert_eq!(
            std::mem::take(native.outbox_mut()),
            [r#"{"type":"event","name":"pairs","payload":null}"#]
        );
    }
}

#[test]
fn a_set_value_of_a_live_value_stores_nothing_is_counted_and_answered_with_the_value_held() {
    let mut plugin = Metered::listening();
    plugin.writer.write(0.5);
    plugin.tick();
    plugin.page_got();
    plugin
        .native
        .receive(&set_value("level", json!(1.0)).to_string());
    assert_eq!(plugin.level.get(), 0.5);
    assert_eq!(plugin.page_got(), [value("level", json!(0.5))]);
    assert_eq!(
        plugin.native.refusals(),
        Refusals {
            read_only_values: 1,
            ..Refusals::default()
        }
    );
}

#[test]
#[should_panic(expected = "is bound twice")]
fn a_live_value_bound_under_another_s_key_panics() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let label = hapto_params::Value::new(String::new(), &set);
    let level = LiveValue::new(0.0_f32, &set);
    let _ = BoundValues::new()
        .value("label", &label)
        .live_value("label", &level);
}

#[test]
fn a_set_value_naming_a_key_the_plugin_does_not_bind_is_dropped_and_counted() {
    let mut plugin = Plugin::listening();
    // A parameter's key is not a value's.
    plugin.page_sends(set_value("gain", json!(0.5)));
    plugin.page_sends(set_value("title", json!("Lead")));
    assert!(plugin.page_got().is_empty());
    assert_eq!(plugin.set.value(plugin.gain()), 0.0);
    assert_eq!(
        plugin.native.refusals(),
        Refusals {
            unknown_values: 2,
            ..Refusals::default()
        }
    );
}

#[test]
fn a_second_ready_answers_with_the_values_as_they_are_then() {
    let mut plugin = Plugin::listening();
    plugin.label.set(String::from("Lead"));
    // A reload before the tick: the snapshot shows the rename.
    plugin.page_sends(ready(PROTOCOL_VERSION));
    let got = plugin.page_got();
    let [NativeMessage::Snapshot { values, .. }] = &got[..] else {
        panic!("a snapshot, got {got:?}");
    };
    assert_eq!(values[1].value.get(), r#""Lead""#);
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "the snapshot showed it");
    // A session ended and started again shows the values as they are then.
    plugin.native.end_session();
    plugin.label.set(String::from("Pad"));
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "no page is listening");
    plugin.page_sends(ready(PROTOCOL_VERSION));
    let got = plugin.page_got();
    let [NativeMessage::Snapshot { values, .. }] = &got[..] else {
        panic!("a snapshot, got {got:?}");
    };
    assert_eq!(values[1].value.get(), r#""Pad""#);
}

#[test]
#[should_panic(expected = "is bound twice")]
fn a_value_bound_twice_panics() {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let label = hapto_params::Value::new(String::new(), &set);
    let _ = BoundValues::new()
        .value("label", &label)
        .value("label", &label);
}

#[test]
fn a_write_naming_a_key_the_plugin_does_not_list_is_dropped_and_counted() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("volume"));
    plugin.page_sends(set("volume", 0.5));
    plugin.page_sends(end("volume"));
    plugin.page_sends(step("volume", 1));
    plugin.page_sends(reset("volume"));
    plugin.page_sends(enter("volume", "-6 dB"));
    assert!(plugin.page_got().is_empty());
    assert!(plugin.host_heard().is_empty());
    assert_eq!(
        plugin.native.refusals(),
        Refusals {
            unknown_params: 6,
            ..Refusals::default()
        }
    );
}

#[test]
fn dropping_it_closes_the_gestures_the_page_left_open() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    assert!(plugin.ui.is_open(plugin.gain()));
    let native = std::mem::replace(
        &mut plugin.native,
        Dispatcher::new(plugin.ui.clone(), BoundValues::new(), Vec::new()),
    );
    drop(native); // the editor closed mid-drag
    assert!(!plugin.ui.is_open(plugin.gain()));
    let (begins, ends) = begins_and_ends(&plugin.host_heard());
    assert_eq!((begins, ends), (1, 1));
    plugin.history.tick();
    assert_eq!(plugin.history.len(), 1);
}

#[test]
fn an_ended_session_closes_its_gestures_and_posts_nothing_until_a_ready() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(begin("gain"));
    plugin.page_sends(set("gain", 0.75));
    plugin.page_got();
    // The editor closes, and may open again with the same dispatcher.
    plugin.native.end_session();
    assert!(!plugin.ui.is_open(plugin.gain()));
    let (begins, ends) = begins_and_ends(&plugin.host_heard());
    assert_eq!((begins, ends), (1, 1));
    plugin.set.audio().host_write(plugin.gain(), 1.0);
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "no page is listening");
    // The page of the next open starts a session of its own.
    plugin.page_sends(ready(PROTOCOL_VERSION));
    let got = plugin.page_got();
    let [NativeMessage::Snapshot { params, .. }] = &got[..] else {
        panic!("a snapshot, got {got:?}");
    };
    assert_eq!(params[0].text, "12 dB");
    plugin.native.tick();
    assert!(plugin.page_got().is_empty(), "the snapshot showed it");
}

/// The calls the fixture's messages make, each answered at once: `rename`
/// with whether it renamed to "Lead", `undo` with nothing, and any other with
/// an error.
fn calls() -> Option<Box<dyn FnMut(Call)>> {
    Some(Box::new(|call: Call| {
        let result = match call.command.as_str() {
            "rename" => Ok(raw(&json!({ "renamed": call.args["to"] == "Lead" }))),
            "undo" => Ok(raw(&Value::Null)),
            other => Err(format!("no command {other}")),
        };
        call.answer.send(result);
    }))
}

/// The page's calls that a test answers when it likes, as a plugin's tick
/// would.
type Kept = Rc<RefCell<Vec<Call>>>;

/// A plugin whose page's calls wait in `kept`.
fn keeping() -> (Plugin, Kept) {
    let kept = Kept::default();
    let into = Rc::clone(&kept);
    let plugin = Plugin::with(Some(Box::new(move |call: Call| {
        into.borrow_mut().push(call);
    })));
    (plugin, kept)
}

/// Takes the first call kept, with its answer.
fn first(kept: &Kept) -> (String, Value, Answer) {
    let Call {
        command,
        args,
        answer,
        ..
    } = kept.borrow_mut().remove(0);
    (command, args, answer)
}

fn replies(got: &[NativeMessage]) -> Vec<(u32, CallResult)> {
    got.iter()
        .filter_map(|message| match message {
            NativeMessage::Reply { call, result } => Some((*call, result.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_call_goes_to_the_plugins_side_and_its_answer_is_posted_at_the_next_tick() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_got();
    plugin.page_sends(invoke(7, "rename", json!({ "to": "Lead" })));
    plugin.page_sends(json!({ "type": "invoke", "call": 8, "command": "undo" }));
    let (command, args, answer) = first(&kept);
    assert_eq!(
        (command.as_str(), args),
        ("rename", json!({ "to": "Lead" }))
    );
    answer.send(Ok(raw(&json!({ "renamed": true }))));
    let (command, args, answer) = first(&kept);
    assert_eq!(
        (command.as_str(), args),
        ("undo", Value::Null),
        "none reads as null"
    );
    answer.send(Err("nothing to undo".to_owned()));
    assert!(plugin.page_got().is_empty(), "nothing before the tick");
    plugin.native.tick();
    assert_eq!(
        replies(&plugin.page_got()),
        [
            (
                7,
                CallResult::Ok {
                    value: raw(&json!({ "renamed": true }))
                }
            ),
            (
                8,
                CallResult::Err {
                    message: "nothing to undo".to_owned(),
                    reason: None,
                }
            ),
        ]
    );
    assert_eq!(plugin.native.refusals(), Refusals::default());
}

#[test]
fn an_answer_comes_after_the_changes_that_its_tick_posts() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_got();
    plugin.page_sends(invoke(1, "rename", json!({ "to": "Lead" })));
    let (_, _, answer) = first(&kept);
    // The command renames the plugin, then answers, as a tick runs it.
    plugin.label.set(String::from("Lead"));
    answer.send(Ok(raw(&Value::Null)));
    plugin.native.tick();
    let got = plugin.page_got();
    assert!(
        matches!(
            &got[..],
            [
                NativeMessage::Value { .. },
                NativeMessage::Reply { call: 1, .. }
            ]
        ),
        "the change, then the reply: {got:?}"
    );
}

#[test]
fn an_answer_for_a_page_session_that_ended_is_dropped() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_sends(invoke(1, "rename", json!({ "to": "Lead" })));
    // The page reloads before the plugin's tick answers its call, and the
    // next page counts its calls from the start too.
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_sends(invoke(1, "undo", Value::Null));
    plugin.page_got();
    let (_, _, earlier) = first(&kept);
    let (_, _, later) = first(&kept);
    earlier.send(Ok(raw(&json!("the earlier page's"))));
    later.send(Ok(raw(&json!("this page's"))));
    plugin.native.tick();
    assert_eq!(
        replies(&plugin.page_got()),
        [(
            1,
            CallResult::Ok {
                value: raw(&json!("this page's"))
            }
        )]
    );
    // And none reaches a page after the session ends.
    plugin.page_sends(invoke(2, "undo", Value::Null));
    let (_, _, answer) = first(&kept);
    plugin.native.end_session();
    answer.send(Ok(raw(&Value::Null)));
    plugin.native.tick();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_got();
    plugin.native.tick();
    assert!(plugin.page_got().is_empty());
}

#[test]
fn a_calls_channel_messages_go_in_order_with_its_reply_and_after_it() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_got();
    plugin.page_sends(invoke(1, "load", json!({ "progress": "__CHANNEL__:4" })));
    let Call {
        answer, channels, ..
    } = kept.borrow_mut().remove(0);
    assert!(
        channels.message(4, raw(&json!("decoding"))),
        "the page listens"
    );
    answer.send(Ok(raw(&json!("loaded"))));
    assert!(plugin.page_got().is_empty(), "nothing before the tick");
    plugin.native.tick();
    assert!(channels.message(4, raw(&json!("still watching"))));
    channels.end(4);
    plugin.native.tick();
    assert_eq!(
        plugin.page_got(),
        [
            NativeMessage::Channel {
                channel: 4,
                message: raw(&json!("decoding"))
            },
            NativeMessage::Reply {
                call: 1,
                result: CallResult::Ok {
                    value: raw(&json!("loaded"))
                }
            },
            NativeMessage::Channel {
                channel: 4,
                message: raw(&json!("still watching"))
            },
            NativeMessage::ChannelEnd { channel: 4 },
        ]
    );
}

#[test]
fn a_channel_message_for_a_page_session_that_ended_is_dropped_and_says_so() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_sends(invoke(1, "load", json!({ "progress": "__CHANNEL__:1" })));
    let Call {
        answer, channels, ..
    } = kept.borrow_mut().remove(0);
    answer.send(Ok(raw(&Value::Null)));
    // The page reloads, and the next page opens a channel of the same id.
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_got();
    assert!(!channels.message(1, raw(&json!("the earlier page's"))));
    channels.end(1);
    plugin.native.tick();
    assert!(plugin.page_got().is_empty());
}

#[test]
fn a_channel_of_a_page_session_that_was_ended_takes_nothing() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_sends(invoke(1, "meter", json!({ "levels": "__CHANNEL__:2" })));
    plugin.page_got();
    let Call {
        answer, channels, ..
    } = kept.borrow_mut().remove(0);
    answer.send(Ok(raw(&Value::Null)));
    // The host closes the editor, which ends the page session and keeps the
    // dispatcher for the next open.
    plugin.native.end_session();
    assert!(!channels.message(2, raw(&json!(0.5))), "the page is gone");
    plugin.native.tick();
    assert!(plugin.page_got().is_empty());
}

#[test]
fn a_channel_of_a_dispatcher_that_was_dropped_takes_nothing() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_sends(invoke(1, "meter", json!({ "levels": "__CHANNEL__:2" })));
    let Call {
        answer, channels, ..
    } = kept.borrow_mut().remove(0);
    // The host releases the editor's view, which drops its dispatcher.
    drop(plugin);
    assert!(
        !channels.message(2, raw(&json!(0.5))),
        "nothing queues for it"
    );
    answer.send(Ok(raw(&Value::Null)));
}

#[test]
fn an_answer_dropped_unsent_answers_with_an_error() {
    let (mut plugin, kept) = keeping();
    plugin.page_sends(ready(PROTOCOL_VERSION));
    plugin.page_got();
    plugin.page_sends(invoke(3, "undo", Value::Null));
    drop(first(&kept));
    plugin.native.tick();
    let [
        (
            3,
            CallResult::Err {
                message,
                reason: None,
            },
        ),
    ] = &replies(&plugin.page_got())[..]
    else {
        panic!("an error for call 3");
    };
    assert!(message.contains("without answering"), "{message}");
}

#[test]
fn with_no_calls_each_call_is_answered_with_an_error() {
    let mut plugin = Plugin::listening();
    plugin.page_sends(invoke(1, "teleport", Value::Null));
    plugin.native.tick();
    let [
        (
            1,
            CallResult::Err {
                message,
                reason: None,
            },
        ),
    ] = &replies(&plugin.page_got())[..]
    else {
        panic!("an error for call 1");
    };
    assert_eq!(message, r#"the plugin has no command "teleport""#);
}

/// The messages both sides' tests share.
fn fixture() -> Value {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/messages.json");
    let text = std::fs::read_to_string(path).expect("the shared fixture");
    serde_json::from_str(&text).expect("the fixture is JSON")
}

fn entries<'a>(fixture: &'a Value, list: &str) -> &'a [Value] {
    let entries = fixture[list]
        .as_array()
        .unwrap_or_else(|| panic!("fixture list {list}"));
    assert!(!entries.is_empty(), "fixture list {list} is empty");
    entries
}

#[test]
fn the_fixtures_page_messages_are_answered_as_the_rules_say() {
    let fixture = fixture();
    let mut plugin = Plugin::with(calls());
    let mut answered = Vec::new();
    for entry in entries(&fixture, "page") {
        plugin.page_sends(entry["message"].clone());
        // A call is answered at the tick.
        plugin.native.tick();
        let got = plugin.page_got();
        let name = entry["name"].as_str().expect("a name");
        answered.push((name.to_owned(), got));
    }
    let kinds: Vec<(&str, Vec<&str>)> = answered
        .iter()
        .map(|(name, got)| {
            let kinds = got
                .iter()
                .map(|message| match message {
                    NativeMessage::Snapshot { .. } => "snapshot",
                    NativeMessage::Reject { .. } => "reject",
                    NativeMessage::Param { .. } => "param",
                    NativeMessage::Value { .. } => "value",
                    NativeMessage::Remap { .. } => "remap",
                    NativeMessage::Reply { .. } => "reply",
                    NativeMessage::Channel { .. } => "channel",
                    NativeMessage::ChannelEnd { .. } => "channelEnd",
                    NativeMessage::Event { .. } => "event",
                    NativeMessage::MenuChosen { .. } => "menuChosen",
                    NativeMessage::MenuItems { .. } => "menuItems",
                    NativeMessage::Presets { .. } => "presets",
                })
                .collect();
            (name.as_str(), kinds)
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("ready", vec!["snapshot"]),
            ("gesture begin", vec![]),
            ("set", vec!["param"]),
            ("gesture end", vec!["param"]),
            ("step up", vec!["param"]),
            ("step down", vec!["param"]),
            ("reset", vec!["param"]),
            ("enter", vec!["param"]),
            ("invoke with arguments", vec!["reply"]),
            ("invoke with null arguments", vec!["reply"]),
            ("set value", vec!["value"]),
            // A plugin without learn answers with the state, still off.
            ("learn", vec!["param"]),
            ("forget", vec!["param"]),
            ("cancel learn", vec!["param"]),
            // With no menus given, a menu opens nothing and a list holds
            // no items.
            ("menu with the page's items", vec![]),
            ("menu with no items of the page's", vec![]),
            ("list menu", vec!["menuItems"]),
            ("choose", vec![]),
            // The plugin has no remaps.
            ("learn remap", vec![]),
            ("forget remap", vec![]),
            ("cancel learn on a remap", vec![]),
            ("reverse remap", vec![]),
            // The plugin has no presets, so each request is refused.
            ("load a factory preset", vec!["reply"]),
            ("load a user preset", vec!["reply"]),
            ("save a preset", vec!["reply"]),
            ("rename a preset", vec!["reply"]),
            ("delete a preset", vec!["reply"]),
        ]
    );
    let refused = Refusals {
        unknown_remaps: 4,
        ..Refusals::default()
    };
    assert_eq!(plugin.native.refusals(), refused);
    // The fixture's writes reached the gain, the last an entry of -6 dB, and
    // its value write reached the label.
    let gain = plugin.gain();
    assert_eq!(plugin.set.host_id(gain), host_id("gain"));
    assert_eq!(plugin.set.value(gain), -6.0);
    assert_eq!(plugin.label.get(), "Lead");
}

#[test]
fn what_the_native_side_refuses_is_dropped_unanswered_and_counted() {
    let fixture = fixture();
    let refused = entries(&fixture, "refusedByNative");
    let mut plugin = Plugin::listening();
    for entry in refused {
        let text = entry["text"].as_str().expect("text");
        plugin.native.receive(text);
        assert!(plugin.page_got().is_empty(), "{}", entry["name"]);
    }
    assert!(plugin.host_heard().is_empty());
    assert_eq!(
        plugin.native.refusals(),
        Refusals {
            malformed: refused.len() as u64,
            ..Refusals::default()
        }
    );
}

#[test]
fn what_the_native_side_tolerates_is_handled() {
    let fixture = fixture();
    let mut plugin = Plugin::with(calls());
    for entry in entries(&fixture, "tolerated") {
        let text = entry["text"].as_str().expect("text");
        plugin.native.receive(text);
    }
    assert_eq!(plugin.native.refusals().malformed, 0);
}
