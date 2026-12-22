//! The parts of the editor that don't use wry, so that their tests run on
//! every system. They are the page's native side, [`Native`], the hand-back
//! message, [`HAND_BACK`], and [`script`], which wraps a message for the
//! page's transport.

use std::cell::RefCell;
use std::rc::Rc;

use hapto_bridge::{
    Answer, BoundValues, Call, Channels, Dispatcher, LearnReading, LearnState, Learning, MenuCall,
    Outbox, PresetAccess, PresetEntry, PresetFailure, PresetKind, PresetReason, PresetsState,
    RemapState,
};
use hapto_host::ipc::Reply;
use hapto_host::{EditorParts, PresetError, PresetLibrary, PresetRef};
use hapto_learn::{Control, Learn, Remap, Takes, TargetId};
use hapto_params::ParamId;
use serde_json::value::RawValue;

use crate::LearnTexts;
use crate::menus::{ParamMenus, SharedPopups};

/// The page's message that gives the keyboard back to the host: nothing in
/// the page needs keys. It is no protocol message, which is tagged by
/// `type`, so it never reaches the dispatcher.
pub(crate) const HAND_BACK: &str = r#"{"shell":"releaseKeys"}"#;

/// The script that hands `message` to the page's transport, which listens
/// as `window.__hapto`: the message as a JavaScript string, which JSON's
/// string syntax is.
pub(crate) fn script(message: &str) -> String {
    let text = serde_json::Value::String(message.to_owned()).to_string();
    format!("window.__hapto?.receive({text})")
}

/// A page's call of one of the plugin's commands, answered through the
/// dispatcher: its result, and the messages of the channels that its
/// arguments name. Each reaches the page as the JSON text that the plugin's
/// side wrote, which it passes on as it is.
struct PageReply {
    /// The call's answer, until the result is sent.
    answer: Option<Answer>,
    channels: Channels,
}

impl Reply for PageReply {
    fn result(&mut self, result: Result<Box<RawValue>, String>) {
        if let Some(answer) = self.answer.take() {
            answer.send(result);
        }
    }

    fn message(&mut self, channel: u32, message: Box<RawValue>) -> bool {
        self.channels.message(channel, message)
    }

    fn end(&mut self, channel: u32) {
        self.channels.end(channel);
    }
}

/// The plugin's MIDI learn, reached through the editor's parts, for the
/// dispatcher and the parameters' menus.
#[derive(Clone)]
pub(crate) struct ParamLearn(EditorParts);

impl ParamLearn {
    /// Returns `param`'s learn, or `None` while it can't be read, as while
    /// the plugin holds it.
    pub(crate) fn read(&self, param: ParamId) -> Option<LearnReading> {
        if !self.0.has_learn() {
            return Some(LearnReading {
                state: LearnState::Unavailable,
                controller: None,
            });
        }
        self.0.with_learn(|learn| {
            let mapping = learn.mapping(param);
            let state = if !learn.is_target(param) {
                LearnState::Unavailable
            } else if armed(learn) == Some(TargetId::Param(param)) {
                LearnState::Armed
            } else if mapping.is_some() {
                LearnState::Learned
            } else {
                LearnState::Off
            };
            let controller = mapping.map(|mapping| mapping.source.to_string());
            LearnReading { state, controller }
        })
    }

    /// Arms learn on `param` for a controller, as a control's Learn does.
    pub(crate) fn learn(&self, param: ParamId) {
        self.0.with_learn(|learn| {
            // Learn refuses a parameter that it can't drive, which then
            // stays as it was.
            let _ = learn.arm(param, Takes::CONTROLLER);
        });
    }

    /// Forgets `param`'s mapping, so no controller drives it after.
    pub(crate) fn forget(&self, param: ParamId) {
        self.0.with_learn(|learn| {
            learn.unmap(param);
        });
    }

    /// Stops learn waiting for a controller on `target`, if it does.
    fn cancel(&self, target: TargetId) {
        self.0.with_learn(|learn| {
            if armed(learn) == Some(target) {
                learn.cancel();
            }
        });
    }

    /// Runs what Learn in `param`'s menu does: it arms learn on `param`, or
    /// stops learn waiting on it, as when the user chooses Learn while it's
    /// checked.
    pub(crate) fn learn_or_cancel(&self, param: ParamId) {
        match self.read(param) {
            Some(reading) if reading.state == LearnState::Armed => self.cancel(param.into()),
            _ => self.learn(param),
        }
    }

    /// Returns each remap's state, or `None` while learn can't be read, as
    /// while the plugin holds it.
    fn remaps(&self) -> Option<Vec<RemapState>> {
        let remaps = self.0.remaps().iter();
        if !self.0.has_learn() {
            // With learn off, its own controller plays each remap.
            let own = |remap: &Remap| RemapState {
                remap: remap.key().to_owned(),
                learn: LearnState::Unavailable,
                controller: Some(Control::Cc(remap.controller()).to_string()),
                reversed: false,
            };
            return Some(remaps.map(own).collect());
        }
        self.0
            .with_learn(|learn| remaps.map(|&remap| remap_state(learn, remap)).collect())
    }

    /// Returns the remap whose key is `key`.
    fn remap(&self, key: &str) -> Option<Remap> {
        let mut remaps = self.0.remaps().iter();
        remaps.find(|remap| remap.key() == key).copied()
    }

    /// Runs `message` on learn, and on the remap whose key is `key`.
    fn on_remap(&self, key: &str, message: impl FnOnce(&mut Learn, Remap)) {
        if let Some(remap) = self.remap(key) {
            self.0.with_learn(|learn| message(learn, remap));
        }
    }

    /// Returns learn's revision and its armed target, or `None` while learn
    /// is off or can't be read.
    fn seen(&self) -> Option<(u64, Option<TargetId>)> {
        self.0.with_learn(|learn| (learn.revision(), armed(learn)))
    }
}

/// Returns `remap`'s state in `learn`. It's learned while a controller other
/// than its own plays it, so one that's only reversed isn't.
fn remap_state(learn: &Learn, remap: Remap) -> RemapState {
    let mapping = learn.played_by(remap);
    let own = Control::Cc(remap.controller());
    RemapState {
        remap: remap.key().to_owned(),
        learn: if armed(learn) == Some(TargetId::Remap(remap)) {
            LearnState::Armed
        } else if mapping.is_some_and(|mapping| mapping.source.control != own) {
            LearnState::Learned
        } else {
            LearnState::Off
        },
        controller: mapping.map(|mapping| mapping.source.to_string()),
        reversed: mapping.is_some_and(|mapping| mapping.curve.is_inverted()),
    }
}

/// Returns the target that learn is armed on, if it is armed.
fn armed(learn: &Learn) -> Option<TargetId> {
    learn.armed().map(|(target, _)| target)
}

/// The dispatcher's view of the plugin's learn, which counts the changes to
/// it.
struct PartsLearning {
    learn: ParamLearn,
    /// Learn's revision and armed target when the changes were last read.
    seen: Option<(u64, Option<TargetId>)>,
    changes: u64,
}

impl Learning for PartsLearning {
    /// Returns a count that goes up when learn's revision changes, which
    /// every mapping change does, or when the armed target changes, which
    /// the revision doesn't count. While learn can't be read, the count
    /// stays as it was.
    fn changes(&mut self) -> u64 {
        if let Some(now) = self.learn.seen()
            && self.seen != Some(now)
        {
            self.seen = Some(now);
            self.changes = self.changes.wrapping_add(1);
        }
        self.changes
    }

    fn read(&self, param: ParamId) -> Option<LearnReading> {
        self.learn.read(param)
    }

    fn learn(&mut self, param: ParamId) {
        self.learn.learn(param);
    }

    fn forget(&mut self, param: ParamId) {
        self.learn.forget(param);
    }

    fn cancel(&mut self, param: ParamId) {
        self.learn.cancel(param.into());
    }

    fn remaps(&self) -> Option<Vec<RemapState>> {
        self.learn.remaps()
    }

    fn learn_remap(&mut self, remap: &str) {
        self.learn.on_remap(remap, |learn, remap| {
            // Learn takes every remap that the plugin names.
            let _ = learn.arm(remap, Takes::CONTROLLER);
        });
    }

    fn forget_remap(&mut self, remap: &str) {
        self.learn.on_remap(remap, Learn::reset);
    }

    fn cancel_remap(&mut self, remap: &str) {
        if let Some(remap) = self.learn.remap(remap) {
            self.learn.cancel(remap.into());
        }
    }

    fn reverse_remap(&mut self, remap: &str, reversed: bool) {
        self.learn.on_remap(remap, |learn, remap| {
            // Refused only when learn is full, which leaves it as it was.
            let _ = learn.set_reversed(remap, reversed);
        });
    }
}

/// The dispatcher's view of the plugin's presets, through the editor's parts.
///
/// A request runs at once, inside the page's message, because a preset's
/// load runs none of the plugin's code but its migration, which runs on
/// whatever thread a load arrives on.
struct PartsPresets(PresetLibrary);

/// Returns why `error` happened, for the page, with the text of it and of
/// each of its sources, joined by `: `, which the page's promise rejects
/// with.
fn failure(error: &PresetError) -> PresetFailure {
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    let reason = match error {
        PresetError::NoPresets => PresetReason::NoPresets,
        PresetError::NotFound(_) => PresetReason::NotFound,
        PresetError::BadName(_) => PresetReason::BadName,
        PresetError::Taken(_) => PresetReason::Taken,
        PresetError::NoFolder => PresetReason::NoFolder,
        PresetError::Io(_) => PresetReason::Io,
        // A load, and the check's own errors, which a request never meets.
        _ => PresetReason::Load,
    };
    PresetFailure { reason, message }
}

/// Returns the bridge's reference to `preset`.
fn page_ref(preset: &PresetRef) -> hapto_bridge::PresetRef {
    let kind = if preset.is_user() {
        PresetKind::User
    } else {
        PresetKind::Factory
    };
    hapto_bridge::PresetRef {
        kind,
        name: preset.name().to_owned(),
    }
}

impl PresetAccess for PartsPresets {
    fn changes(&mut self) -> u64 {
        self.0.changes()
    }

    fn state(&mut self) -> Option<PresetsState> {
        let presets = self.0.presets();
        if presets.is_none() {
            return None;
        }
        let factory = presets.factory().iter().map(|preset| PresetEntry {
            kind: PresetKind::Factory,
            name: preset.name().to_owned(),
            category: preset.category().map(str::to_owned),
        });
        let user = self.0.user().into_iter().map(|name| PresetEntry {
            kind: PresetKind::User,
            name,
            category: None,
        });
        let current = self.0.current();
        Some(PresetsState {
            presets: factory.chain(user).collect(),
            current: current.as_ref().map(|current| page_ref(&current.preset)),
            modified: current.is_some_and(|current| current.modified),
        })
    }

    fn refresh(&mut self) {
        // A folder that can't be read lists no user's presets, which the
        // state then shows.
        let _ = self.0.refresh();
    }

    fn load(&mut self, preset: &hapto_bridge::PresetRef) -> Result<(), PresetFailure> {
        let preset = match preset.kind {
            PresetKind::Factory => PresetRef::Factory(preset.name.clone()),
            PresetKind::User => PresetRef::User(preset.name.clone()),
        };
        self.0.load(&preset).map_err(|error| failure(&error))
    }

    fn save(&mut self, name: &str) -> Result<(), PresetFailure> {
        self.0.save(name).map_err(|error| failure(&error))
    }

    fn rename(&mut self, name: &str, to: &str) -> Result<(), PresetFailure> {
        self.0.rename(name, to).map_err(|error| failure(&error))
    }

    fn delete(&mut self, name: &str) -> Result<(), PresetFailure> {
        self.0.delete(name).map_err(|error| failure(&error))
    }
}

/// The page's native side, which the editor and its WebView's IPC handler
/// share: the dispatcher, whose page calls the plugin's commands through the
/// editor's parts.
///
/// No message runs the plugin's code, because a call waits in the parts for
/// the plugin's tick, so no message arrives while the dispatcher handles
/// another.
/// A command may still run a message loop of its own, such as a file
/// dialog's, at that tick, and the page's messages then arrive inside it.
/// A parameter's menu waits for the editor's tick too, because the host's
/// menu and the system's run a message loop of their own while they are up.
pub(crate) struct Native<O> {
    dispatcher: RefCell<Dispatcher<O>>,
    parts: EditorParts,
    /// The page's requests about menus since the last tick.
    menu_calls: Rc<RefCell<Vec<MenuCall>>>,
    menus: ParamMenus,
}

impl<O: Outbox> Native<O> {
    /// Creates the native side over the plugin's parameters and `values`,
    /// posting to `outbox`, whose page calls the plugin's commands and
    /// reaches learn through `parts`, and pops each parameter's menu up in
    /// `popups`, with Learn and Forget labelled with `texts` where the plugin
    /// set them.
    pub(crate) fn new(
        parts: EditorParts,
        values: BoundValues,
        outbox: O,
        popups: SharedPopups,
        texts: Option<LearnTexts>,
    ) -> Self {
        let caller = parts.clone();
        let learn = ParamLearn(parts.clone());
        let learning = PartsLearning {
            learn: learn.clone(),
            seen: None,
            changes: 0,
        };
        let menu_calls = Rc::new(RefCell::new(Vec::new()));
        let queued = Rc::clone(&menu_calls);
        let dispatcher = Dispatcher::new(parts.ui().clone(), values, outbox)
            .with_learning(learning)
            .with_presets(PartsPresets(parts.presets().clone()))
            .with_menus(move |call| queued.borrow_mut().push(call))
            .with_calls(move |call: Call| {
                let Call {
                    command,
                    args,
                    answer,
                    channels,
                } = call;
                let reply = PageReply {
                    answer: Some(answer),
                    channels,
                };
                caller.call(&command, args, reply);
            });
        Native {
            dispatcher: RefCell::new(dispatcher),
            parts,
            menu_calls,
            menus: ParamMenus::new(learn, texts, popups),
        }
    }

    /// Hands `message` to the dispatcher.
    pub(crate) fn deliver(&self, message: &str) {
        self.dispatcher.borrow_mut().receive(message);
    }

    /// Whether one of the plugin's commands is running, so a dialog's
    /// message loop may be what delivers the page's messages.
    pub(crate) fn in_command(&self) -> bool {
        self.parts.in_command()
    }

    /// Answers the page's requests about menus, then tells the page what the
    /// tick changed, and what its calls returned. A menu pops up while the
    /// dispatcher isn't borrowed, so the page's messages that arrive while
    /// it is up reach the dispatcher. Only the newest of the menus asked
    /// for since the last tick pops up, because each one is modal, and a
    /// newer menu takes an older one's place.
    pub(crate) fn tick(&self) {
        let calls = self.menu_calls.take();
        let opens = |call: &MenuCall| matches!(call, MenuCall::Open { .. });
        let newest = calls.iter().rposition(opens);
        for (place, call) in calls.into_iter().enumerate() {
            if opens(&call) && Some(place) != newest {
                continue;
            }
            self.menus.answer(call);
        }
        self.dispatcher.borrow_mut().tick();
    }

    /// Ends the page's session, and drops its requests about menus.
    pub(crate) fn end_session(&self) {
        self.menu_calls.borrow_mut().clear();
        self.dispatcher.borrow_mut().end_session();
    }

    /// The messages that the dispatcher has refused so far.
    #[cfg(all(test, hapto_webview))]
    pub(crate) fn refusals(&self) -> hapto_bridge::Refusals {
        self.dispatcher.borrow().refusals()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use hapto_bridge::BoundValues;
    use hapto_host::{Chosen, ContextMenu, Driver, HostMenus, Menu, MenuItem, Menus, Parts};
    use hapto_learn::{Control, Mapping, Source};
    use hapto_testkit::sync::wait_until;
    use serde_json::Value as Json;

    use super::*;
    use crate::fixtures::{
        READING, READING_TEXT, READY, SOFT, SUSTAIN, engine_panel, listener, meter, panel, piano,
    };
    use crate::menus::{NoPopups, Popups};

    #[test]
    fn the_hand_back_is_the_fixtures_text() {
        let fixture = include_str!("../tests/fixtures/shell.json");
        assert_eq!(HAND_BACK, fixture.trim_end());
    }

    #[test]
    fn a_message_reaches_the_transport_as_a_javascript_string() {
        assert_eq!(
            script(r#"{"text":"say \"hi\""}"#),
            r#"window.__hapto?.receive("{\"text\":\"say \\\"hi\\\"\"}")"#
        );
    }

    /// An outbox whose posts a test reads through a clone.
    #[derive(Clone, Default)]
    struct Posted(Rc<RefCell<Vec<String>>>);

    impl Outbox for Posted {
        fn post(&mut self, message: &str) {
            self.0.borrow_mut().push(message.to_owned());
        }
    }

    /// Returns the native side over `parts`, which posts to `outbox` and pops
    /// its menus up in `popups`, with Hapto's usual texts.
    fn native<O: Outbox>(parts: EditorParts, outbox: O, popups: SharedPopups) -> Native<O> {
        Native::new(parts, BoundValues::new(), outbox, popups, None)
    }

    /// Returns the learn state of the one parameter state in `posted` since
    /// the last call, and takes the posts.
    fn learn_posted(posted: &Posted) -> Vec<String> {
        field_posted(posted, "learn")
    }

    /// Returns the controller's name in the one parameter state in `posted`
    /// since the last call, or an empty one where the state has none, and
    /// takes the posts.
    fn controller_posted(posted: &Posted) -> Vec<String> {
        field_posted(posted, "controller")
    }

    fn field_posted(posted: &Posted, field: &str) -> Vec<String> {
        posted
            .0
            .borrow_mut()
            .drain(..)
            .map(|text| {
                let message: Json = serde_json::from_str(&text).expect("JSON");
                message["state"][field]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    /// Maps `control` to `param` on the second channel of the first group, as
    /// learn does when a device sends it there.
    fn map(parts: &Parts, param: ParamId, control: Control) {
        let source = Source {
            control,
            group: Some(0),
            channel: Some(1),
        };
        parts
            .learn()
            .map(param, Mapping::new(source))
            .expect("mapped");
    }

    /// Returns the native side of the listener's page, ready, with what it
    /// posts.
    fn learn_page() -> (Parts, ParamId, Native<Posted>, Posted) {
        let (parts, editor_parts, bypass) = listener();
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        posted.0.borrow_mut().clear();
        (parts, bypass, native, posted)
    }

    #[test]
    fn a_page_s_learn_and_forget_reach_the_plugin_s_learn_and_its_state_comes_back() {
        let (parts, bypass, native, posted) = learn_page();
        native.deliver(r#"{"type":"learn","param":"bypass"}"#);
        assert_eq!(learn_posted(&posted), ["armed"]);
        assert!(
            parts.learn().armed().is_some(),
            "learn waits for a controller"
        );
        // A mapping made elsewhere, such as by a load, reaches the page at
        // the next tick.
        parts.learn().cancel();
        map(&parts, bypass, Control::Cc(7));
        native.tick();
        assert_eq!(learn_posted(&posted), ["learned"]);
        native.deliver(r#"{"type":"forget","param":"bypass"}"#);
        assert_eq!(learn_posted(&posted), ["off"]);
        assert!(parts.learn().mapping(bypass).is_none());
    }

    #[test]
    fn a_learned_parameter_armed_again_is_armed() {
        let (parts, bypass, native, posted) = learn_page();
        map(&parts, bypass, Control::Cc(7));
        native.tick();
        assert_eq!(learn_posted(&posted), ["learned"]);
        native.deliver(r#"{"type":"learn","param":"bypass"}"#);
        assert_eq!(learn_posted(&posted), ["armed"], "armed wins over learned");
    }

    #[test]
    fn a_controller_s_name_reaches_the_page_as_it_is_mapped_replaced_and_forgotten() {
        let (parts, bypass, native, posted) = learn_page();
        map(&parts, bypass, Control::Cc(7));
        native.tick();
        assert_eq!(controller_posted(&posted), ["CC 7 on channel 2"]);
        // The learn state stays learned, and the name alone changes.
        map(&parts, bypass, Control::Nrpn(300));
        native.tick();
        assert_eq!(controller_posted(&posted), ["NRPN 300 on channel 2"]);
        native.tick();
        assert!(posted.0.borrow().is_empty(), "posted once");
        // The controller still drives the bypass while learn waits.
        native.deliver(r#"{"type":"learn","param":"bypass"}"#);
        assert_eq!(controller_posted(&posted), ["NRPN 300 on channel 2"]);
        native.deliver(r#"{"type":"forget","param":"bypass"}"#);
        assert_eq!(controller_posted(&posted), [""]);
    }

    #[test]
    fn a_loaded_project_s_controllers_reach_the_page() {
        let (parts, bypass, native, posted) = learn_page();
        let driver = Driver::of(&parts);
        map(&parts, bypass, Control::Cc(7));
        driver.tick();
        let project = parts.saved().save();
        map(&parts, bypass, Control::Cc(20));
        driver.tick();
        native.tick();
        assert_eq!(controller_posted(&posted), ["CC 20 on channel 2"]);
        // The project's controller takes the other's place, and the bypass
        // stays learned.
        parts.saved().load(&project).expect("loaded");
        driver.tick();
        native.tick();
        assert_eq!(controller_posted(&posted), ["CC 7 on channel 2"]);
    }

    #[test]
    fn learn_s_count_of_changes_moves_once_for_each_change() {
        let (parts, editor_parts, bypass) = listener();
        let mut learning = PartsLearning {
            learn: ParamLearn(editor_parts),
            seen: None,
            changes: 0,
        };
        let first = learning.changes();
        assert_eq!(learning.changes(), first, "nothing changed");
        map(&parts, bypass, Control::Cc(7));
        let mapped = learning.changes();
        assert_ne!(mapped, first);
        assert_eq!(learning.changes(), mapped, "nothing changed since");
    }

    /// Returns the native side of the piano's page, ready, with what it posts.
    fn piano_page() -> (Parts, ParamId, Native<Posted>, Posted) {
        let (mut parts, editor_parts, bypass) = piano();
        parts.midi_learn(hapto_learn::Config::default());
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        posted.0.borrow_mut().clear();
        (parts, bypass, native, posted)
    }

    /// What [`states_posted`] returns when the page got nothing.
    const NONE: [&str; 0] = [];

    /// Returns each state in `posted` since the last call, as its remap or
    /// parameter, its learn, its controller and whether it's reversed, and
    /// takes the posts.
    fn states_posted(posted: &Posted) -> Vec<String> {
        let texts = std::mem::take(&mut *posted.0.borrow_mut());
        let state = |text: &String| {
            let message: Json = serde_json::from_str(text).expect("JSON");
            let field = |name: &str| message["state"][name].as_str().unwrap_or("-").to_owned();
            let name = match message["type"].as_str() {
                Some("remap") => field("remap"),
                _ => field("param"),
            };
            let reversed = message["state"]["reversed"] == true;
            let [learn, controller] = ["learn", "controller"].map(field);
            format!(
                "{name} {learn} {controller}{}",
                if reversed { " reversed" } else { "" }
            )
        };
        texts.iter().map(state).collect()
    }

    #[test]
    fn a_page_teaches_reverses_and_forgets_a_remap() {
        let (parts, _, native, posted) = piano_page();
        native.deliver(r#"{"type":"learnRemap","remap":"sustain"}"#);
        assert_eq!(states_posted(&posted), ["sustain armed CC 64"]);
        assert_eq!(
            parts.learn().armed().map(|(target, _)| target),
            Some(SUSTAIN.into())
        );
        native.tick();
        assert_eq!(states_posted(&posted), NONE, "the soft pedal isn't armed");
        // Reversed while it's armed and its own controller plays it, it isn't
        // a learned one.
        native.deliver(r#"{"type":"reverseRemap","remap":"sustain","reversed":true}"#);
        assert_eq!(states_posted(&posted), ["sustain armed CC 64 reversed"]);
        parts.learn().cancel();
        native.tick();
        assert_eq!(states_posted(&posted), ["sustain off CC 64 reversed"]);

        let foot = Source {
            control: Control::Cc(4),
            group: Some(0),
            channel: Some(1),
        };
        parts
            .learn()
            .map(SUSTAIN, Mapping::new(foot))
            .expect("mapped");
        native.tick();
        assert_eq!(
            states_posted(&posted),
            ["sustain learned CC 4 on channel 2"]
        );
        native.deliver(r#"{"type":"forgetRemap","remap":"sustain"}"#);
        assert_eq!(states_posted(&posted), ["sustain off CC 64"]);
        assert!(parts.learn().is_empty());
        native.tick();
        assert_eq!(states_posted(&posted), NONE);
    }

    #[test]
    fn a_learn_that_ends_with_no_mapping_reaches_the_page() {
        let (parts, _, native, posted) = piano_page();
        native.deliver(r#"{"type":"learnRemap","remap":"sustain"}"#);
        native.tick();
        assert_eq!(states_posted(&posted), ["sustain armed CC 64"]);
        parts.learn().cancel();
        native.tick();
        assert_eq!(states_posted(&posted), ["sustain off CC 64"]);
    }

    #[test]
    fn a_page_s_cancel_stops_learn_waiting_on_its_own_target_alone() {
        let (parts, bypass, native, posted) = piano_page();
        let four = Mapping::new(Source::any(Control::Cc(4)));
        let five = Mapping::new(Source::any(Control::Cc(5)));
        parts.learn().map(bypass, four).expect("mapped");
        parts.learn().map(SUSTAIN, five).expect("mapped");
        native.tick();
        posted.0.borrow_mut().clear();

        native.deliver(r#"{"type":"learn","param":"bypass"}"#);
        native.deliver(r#"{"type":"cancelLearnRemap","remap":"sustain"}"#);
        assert_eq!(
            states_posted(&posted),
            ["bypass armed CC 4", "sustain learned CC 5"]
        );
        assert!(parts.learn().armed().is_some());
        native.deliver(r#"{"type":"cancelLearn","param":"bypass"}"#);
        assert_eq!(states_posted(&posted), ["bypass learned CC 4"]);
        assert!(parts.learn().armed().is_none());

        native.deliver(r#"{"type":"learnRemap","remap":"sustain"}"#);
        native.deliver(r#"{"type":"cancelLearn","param":"bypass"}"#);
        native.deliver(r#"{"type":"cancelLearnRemap","remap":"soft"}"#);
        assert_eq!(
            states_posted(&posted),
            [
                "sustain armed CC 5",
                "bypass learned CC 4",
                "soft off CC 67"
            ]
        );
        assert!(parts.learn().armed().is_some());
        native.deliver(r#"{"type":"cancelLearnRemap","remap":"sustain"}"#);
        assert_eq!(states_posted(&posted), ["sustain learned CC 5"]);
        assert!(parts.learn().armed().is_none());
    }

    #[test]
    fn a_page_keeps_its_remaps_while_the_plugin_holds_learn() {
        let (parts, _, native, posted) = piano_page();
        {
            let _learn = parts.learn();
            // The answer to the write can't read learn, so the tick tries to.
            native.deliver(r#"{"type":"set","param":"bypass","normalized":1}"#);
            native.tick();
        }
        native.tick();
        native.tick();
        let posts = states_posted(&posted);
        assert!(
            posts.iter().all(|post| post.starts_with("bypass")),
            "{posts:?}"
        );
        native.deliver(r#"{"type":"learnRemap","remap":"soft"}"#);
        assert_eq!(states_posted(&posted), ["soft armed CC 67"]);
    }

    #[test]
    fn a_controller_that_goes_from_one_target_to_another_reaches_the_page_for_both() {
        let (parts, bypass, native, posted) = piano_page();
        let four = Mapping::new(Source::any(Control::Cc(4)));
        parts.learn().map(bypass, four).expect("mapped");
        native.tick();
        assert_eq!(states_posted(&posted), ["bypass learned CC 4"]);
        parts.learn().map(SUSTAIN, four).expect("mapped");
        native.tick();
        assert_eq!(
            states_posted(&posted),
            ["bypass off -", "sustain learned CC 4"]
        );
        // The soft pedal is taught the sustain pedal's own controller, and
        // then the bypass takes the controller that plays the sustain pedal,
        // so nothing plays it.
        let own = Mapping::new(Source::any(Control::Cc(SUSTAIN.controller())));
        parts.learn().map(SOFT, own).expect("mapped");
        parts.learn().map(bypass, four).expect("mapped");
        native.tick();
        assert_eq!(
            states_posted(&posted),
            ["bypass learned CC 4", "sustain off -", "soft learned CC 64"]
        );
        // The sustain pedal takes its own back.
        native.deliver(r#"{"type":"forgetRemap","remap":"sustain"}"#);
        native.tick();
        assert_eq!(
            states_posted(&posted),
            ["sustain off CC 64", "soft off CC 67"]
        );
    }

    #[test]
    fn a_plugin_with_learn_off_shows_each_remap_on_its_own_controller_and_teaches_none() {
        let (_parts, editor_parts, _) = piano();
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        let snapshot: Json = serde_json::from_str(&posted.0.borrow()[0]).expect("JSON");
        let sustain = &snapshot["remaps"][0];
        assert_eq!(sustain["learn"], "unavailable");
        assert_eq!(sustain["controller"], "CC 64");
        posted.0.borrow_mut().clear();
        for message in [
            r#"{"type":"learnRemap","remap":"soft"}"#,
            r#"{"type":"reverseRemap","remap":"soft","reversed":true}"#,
            r#"{"type":"forgetRemap","remap":"soft"}"#,
        ] {
            native.deliver(message);
            assert_eq!(states_posted(&posted), ["soft unavailable CC 67"]);
        }
    }

    #[test]
    fn a_page_s_learn_does_nothing_for_a_plugin_with_learn_off() {
        let (_parts, editor_parts, _) = panel();
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        let snapshot: Json = serde_json::from_str(&posted.0.borrow()[0]).expect("JSON");
        assert_eq!(snapshot["params"][0]["learn"], "unavailable");
        posted.0.borrow_mut().clear();
        native.deliver(r#"{"type":"learn","param":"bypass"}"#);
        assert_eq!(learn_posted(&posted), ["unavailable"]);
    }

    #[test]
    fn a_page_s_message_while_the_plugin_holds_learn_is_answered_and_learn_is_read_after() {
        let (parts, _, native, posted) = learn_page();
        native.deliver(r#"{"type":"learn","param":"bypass"}"#);
        assert_eq!(learn_posted(&posted), ["armed"]);
        {
            let mut learn = parts.learn();
            native.deliver(r#"{"type":"set","param":"bypass","normalized":1}"#);
            assert_eq!(learn_posted(&posted), ["armed"], "the state the page had");
            native.tick();
            learn.cancel();
        }
        native.tick();
        assert_eq!(learn_posted(&posted), ["off"]);
    }

    /// What a test's menu saw, and what it does when it pops up.
    #[derive(Default)]
    struct MenuLog {
        /// Where each menu popped up, with the editor's items.
        shown: Vec<(f64, f64, Vec<MenuItem>)>,
        /// The menu's own items that ran.
        ran: Vec<String>,
        /// The item that the next menu chooses.
        choose: Option<&'static str>,
        /// What happens while the next menu is up, such as a message that
        /// the page posts then.
        during: Option<Box<dyn Fn()>>,
    }

    /// A test's menu for one parameter: the system's, which has no items of
    /// its own, or a host's, whose one item is Edit Automation.
    struct FakeMenu {
        log: Rc<RefCell<MenuLog>>,
        host: bool,
    }

    impl Menu for FakeMenu {
        fn items(&self) -> Vec<MenuItem> {
            let automation = MenuItem::Item {
                id: "host:0".to_owned(),
                text: "Edit Automation".to_owned(),
                enabled: true,
                checked: false,
            };
            self.host.then_some(automation).into_iter().collect()
        }

        fn choose(&self, id: &str) -> bool {
            let ours = self.host && id == "host:0";
            if ours {
                self.log.borrow_mut().ran.push(id.to_owned());
            }
            ours
        }

        fn popup(self: Box<Self>, x: f64, y: f64, items: &[MenuItem], mut chosen: Chosen) {
            let during = self.log.borrow_mut().during.take();
            if let Some(during) = during {
                during();
            }
            let choose = {
                let mut log = self.log.borrow_mut();
                log.shown.push((x, y, items.to_vec()));
                log.choose.take()
            };
            if let Some(id) = choose {
                chosen(id);
            }
        }
    }

    /// A test host's menus, which have a menu for each parameter only if the
    /// host `offers` one.
    struct FakeHost {
        log: Rc<RefCell<MenuLog>>,
        offers: bool,
    }

    impl Menus for FakeHost {
        fn menu(&self, _param: ParamId) -> Option<ContextMenu> {
            let log = Rc::clone(&self.log);
            self.offers
                .then(|| ContextMenu::new(FakeMenu { log, host: true }))
        }
    }

    /// Where a test's menus pop up: in the host's menus, once the test gives
    /// them, and in the system's menu elsewhere.
    #[derive(Default)]
    struct Choosing {
        system: Rc<RefCell<MenuLog>>,
        host: RefCell<Option<HostMenus>>,
    }

    impl Choosing {
        /// Makes the system's next menu choose the item `id`.
        fn choose(&self, id: &'static str) {
            self.system.borrow_mut().choose = Some(id);
        }

        /// Returns where each of the system's menus popped up, with the
        /// editor's items.
        fn shown(&self) -> Vec<(f64, f64, Vec<MenuItem>)> {
            self.system.borrow().shown.clone()
        }

        /// Gives the popups a host's menus, which have a menu for each
        /// parameter only if the host `offers` one, and returns what they
        /// saw.
        fn host_menus(&self, offers: bool) -> Rc<RefCell<MenuLog>> {
            let log = Rc::default();
            let host = FakeHost {
                log: Rc::clone(&log),
                offers,
            };
            *self.host.borrow_mut() = Some(HostMenus::new(host));
            log
        }
    }

    impl Popups for Choosing {
        fn menu(&self, param: ParamId) -> Option<ContextMenu> {
            let host = self
                .host
                .borrow()
                .as_ref()
                .and_then(|host| host.menu(param));
            let log = Rc::clone(&self.system);
            Some(host.unwrap_or_else(|| ContextMenu::new(FakeMenu { log, host: false })))
        }
    }

    /// The page's item Reset, as the native side names it.
    fn page_reset() -> MenuItem {
        MenuItem::Item {
            id: "page:reset".to_owned(),
            text: "Reset".to_owned(),
            enabled: true,
            checked: false,
        }
    }

    /// Returns the native side of the listener's page, ready, with what it
    /// posts and where its menus pop up.
    fn menu_page() -> (Parts, ParamId, Native<Posted>, Posted, Rc<Choosing>) {
        let (parts, editor_parts, bypass) = listener();
        let posted = Posted::default();
        let popups = Rc::new(Choosing::default());
        let native = native(
            editor_parts,
            posted.clone(),
            Rc::clone(&popups) as SharedPopups,
        );
        native.deliver(READY);
        posted.0.borrow_mut().clear();
        (parts, bypass, native, posted, popups)
    }

    /// Returns Hapto's Learn and Forget for a parameter whose learn is
    /// `state`.
    fn learn_items(state: &str) -> [MenuItem; 2] {
        [
            MenuItem::Item {
                id: "hapto:learn".to_owned(),
                text: "Learn MIDI controller".to_owned(),
                enabled: true,
                checked: state == "armed",
            },
            MenuItem::Item {
                id: "hapto:forget".to_owned(),
                text: "Forget MIDI controller".to_owned(),
                enabled: state != "off",
                checked: false,
            },
        ]
    }

    const MENU: &str = r#"{"type":"menu","param":"bypass","x":12.5,"y":40.25,"items":[{"kind":"item","id":"reset","text":"Reset"}]}"#;

    #[test]
    fn a_parameter_s_menu_pops_up_at_the_tick_and_a_chosen_item_of_the_page_s_goes_back_to_it() {
        let (_parts, _, native, posted, popups) = menu_page();
        popups.choose("page:reset");
        native.deliver(MENU);
        assert!(
            popups.shown().is_empty(),
            "the menu waits for the tick, outside the dispatcher's borrow"
        );
        native.tick();
        let [learn, forget] = learn_items("off");
        let reset = page_reset();
        assert_eq!(
            popups.shown(),
            [(12.5, 40.25, vec![learn, forget, MenuItem::Separator, reset])]
        );
        assert_eq!(
            *posted.0.borrow(),
            [r#"{"type":"menuChosen","param":"bypass","item":"reset"}"#]
        );
    }

    #[test]
    fn learn_and_forget_in_a_parameter_s_menu_reach_the_plugin_s_learn() {
        let (parts, bypass, native, posted, popups) = menu_page();
        popups.choose("hapto:learn");
        native.deliver(MENU);
        native.tick();
        assert!(
            parts.learn().armed().is_some(),
            "learn waits for a controller"
        );
        assert_eq!(learn_posted(&posted), ["armed"]);
        native.deliver(MENU);
        native.tick();
        let [learn, forget] = learn_items("armed");
        assert_eq!(
            popups.shown()[1].2[..2],
            [learn, forget],
            "Learn checked while it waits, and Forget enabled"
        );
        // Chosen while it's checked, Learn stops the wait.
        for state in ["off", "armed"] {
            popups.choose("hapto:learn");
            native.deliver(MENU);
            native.tick();
            assert_eq!(learn_posted(&posted), [state]);
        }
        popups.choose("hapto:forget");
        native.deliver(MENU);
        native.tick();
        assert!(parts.learn().armed().is_none());
        assert!(parts.learn().mapping(bypass).is_none());
        assert_eq!(learn_posted(&posted), ["off"]);
    }

    /// Returns the labels of the items in the bypass's menu, for a page that
    /// draws its own.
    fn menu_texts(native: &Native<Posted>, posted: &Posted) -> Vec<Json> {
        native.deliver(r#"{"type":"listMenu","param":"bypass"}"#);
        native.tick();
        let answer = posted.0.borrow_mut().pop().expect("the menu's items");
        let answer: Json = serde_json::from_str(&answer).expect("JSON");
        let items = answer["items"].as_array().expect("items");
        items.iter().map(|item| item["text"].clone()).collect()
    }

    #[test]
    fn forget_names_the_controller_that_it_forgets() {
        let (parts, bypass, native, posted) = learn_page();
        let labels = menu_texts(&native, &posted);
        assert_eq!(labels, ["Learn MIDI controller", "Forget MIDI controller"]);
        map(&parts, bypass, Control::Cc(20));
        let labels = menu_texts(&native, &posted);
        assert_eq!(
            labels,
            ["Learn MIDI controller", "Forget CC 20 on channel 2"]
        );
    }

    #[test]
    fn the_texts_that_the_page_sets_label_learn_and_forget_and_never_name_the_controller() {
        let (parts, editor_parts, bypass) = listener();
        let posted = Posted::default();
        let texts = LearnTexts {
            learn: "Apprendre".to_owned(),
            forget: "Oublier".to_owned(),
        };
        let native = Native::new(
            editor_parts,
            BoundValues::new(),
            posted.clone(),
            Rc::new(NoPopups),
            Some(texts),
        );
        native.deliver(READY);
        assert_eq!(menu_texts(&native, &posted), ["Apprendre", "Oublier"]);
        map(&parts, bypass, Control::Cc(20));
        assert_eq!(menu_texts(&native, &posted), ["Apprendre", "Oublier"]);
    }

    #[test]
    fn a_page_that_draws_its_own_menu_lists_learn_and_forget_and_runs_them() {
        let (parts, _, native, posted, popups) = menu_page();
        native.deliver(r#"{"type":"listMenu","param":"bypass"}"#);
        native.tick();
        assert_eq!(
            *posted.0.borrow(),
            [concat!(
                r#"{"type":"menuItems","param":"bypass","items":["#,
                r#"{"kind":"item","id":"hapto:learn","text":"Learn MIDI controller","enabled":true,"checked":false},"#,
                r#"{"kind":"item","id":"hapto:forget","text":"Forget MIDI controller","enabled":false,"checked":false}]}"#
            )]
        );
        posted.0.borrow_mut().clear();
        native.deliver(r#"{"type":"choose","param":"bypass","item":"hapto:learn"}"#);
        native.tick();
        assert!(parts.learn().armed().is_some());
        assert_eq!(learn_posted(&posted), ["armed"]);
        assert!(popups.shown().is_empty(), "no menu popped up");
    }

    #[test]
    fn a_plugin_with_learn_off_shows_only_the_page_s_items() {
        let (_parts, editor_parts, _) = panel();
        let popups = Rc::new(Choosing::default());
        let native = native(
            editor_parts,
            Posted::default(),
            Rc::clone(&popups) as SharedPopups,
        );
        native.deliver(READY);
        native.deliver(MENU);
        native.tick();
        native.deliver(r#"{"type":"menu","param":"bypass","x":0.5,"y":0.5,"items":[]}"#);
        native.tick();
        let reset = page_reset();
        assert_eq!(
            popups.shown(),
            [(12.5, 40.25, vec![reset])],
            "and an empty menu doesn't pop up"
        );
    }

    #[test]
    fn a_menu_asked_for_while_the_plugin_holds_learn_has_only_the_page_s_items() {
        let (parts, _, native, _posted, popups) = menu_page();
        native.deliver(MENU);
        {
            let _learn = parts.learn();
            native.tick();
        }
        assert_eq!(popups.shown(), [(12.5, 40.25, vec![page_reset()])]);
    }

    #[test]
    fn a_parameter_declared_without_learn_has_no_learn_or_forget_in_its_menu() {
        let (parts, _, native, posted, popups) = menu_page();
        native.deliver(
            r#"{"type":"menu","param":"mode","x":1,"y":2,"items":[{"kind":"item","id":"reset","text":"Reset"}]}"#,
        );
        native.tick();
        let reset = page_reset();
        assert_eq!(popups.shown(), [(1.0, 2.0, vec![reset])]);
        // Learn sent for it anyway arms nothing.
        native.deliver(r#"{"type":"learn","param":"mode"}"#);
        assert!(parts.learn().armed().is_none());
        assert_eq!(learn_posted(&posted), ["unavailable"]);
    }

    #[test]
    fn a_page_s_message_while_a_menu_is_up_reaches_the_dispatcher() {
        let (parts, _, native, posted, popups) = menu_page();
        let native = Rc::new(native);
        let inside = Rc::downgrade(&native);
        popups.system.borrow_mut().during = Some(Box::new(move || {
            if let Some(native) = inside.upgrade() {
                native.deliver(r#"{"type":"learn","param":"bypass"}"#);
            }
        }));
        native.deliver(MENU);
        native.tick();
        assert!(
            parts.learn().armed().is_some(),
            "the Learn sent while the menu was up"
        );
        assert_eq!(learn_posted(&posted), ["armed"]);
    }

    #[test]
    fn a_host_s_menu_pops_up_with_learn_forget_and_the_page_s_items_and_takes_the_choice() {
        let (_parts, _, native, posted, popups) = menu_page();
        let log = popups.host_menus(true);
        log.borrow_mut().choose = Some("page:reset");
        native.deliver(MENU);
        native.tick();
        let [learn, forget] = learn_items("off");
        assert_eq!(
            log.borrow().shown,
            [(
                12.5,
                40.25,
                vec![learn, forget, MenuItem::Separator, page_reset()]
            )]
        );
        assert!(popups.shown().is_empty(), "the system's menu stays down");
        assert_eq!(
            *posted.0.borrow(),
            [r#"{"type":"menuChosen","param":"bypass","item":"reset"}"#]
        );
    }

    #[test]
    fn a_page_drawn_menu_lists_the_host_s_items_first_and_runs_each_side_s() {
        let (parts, _, native, posted, popups) = menu_page();
        let log = popups.host_menus(true);
        native.deliver(r#"{"type":"listMenu","param":"bypass"}"#);
        native.tick();
        assert_eq!(
            *posted.0.borrow(),
            [concat!(
                r#"{"type":"menuItems","param":"bypass","items":["#,
                r#"{"kind":"item","id":"host:0","text":"Edit Automation","enabled":true,"checked":false},"#,
                r#"{"kind":"separator"},"#,
                r#"{"kind":"item","id":"hapto:learn","text":"Learn MIDI controller","enabled":true,"checked":false},"#,
                r#"{"kind":"item","id":"hapto:forget","text":"Forget MIDI controller","enabled":false,"checked":false}]}"#
            )]
        );
        posted.0.borrow_mut().clear();
        native.deliver(r#"{"type":"choose","param":"bypass","item":"host:0"}"#);
        native.deliver(r#"{"type":"choose","param":"bypass","item":"hapto:learn"}"#);
        native.tick();
        assert_eq!(log.borrow().ran, ["host:0"], "the host ran its own item");
        assert!(parts.learn().armed().is_some(), "and Hapto ran Learn");
    }

    #[test]
    fn a_host_with_no_menu_for_the_parameter_and_no_items_of_ours_pops_nothing_up() {
        let (_parts, editor_parts, _) = panel();
        let popups = Rc::new(Choosing::default());
        let log = popups.host_menus(false);
        let native = native(
            editor_parts,
            Posted::default(),
            Rc::clone(&popups) as SharedPopups,
        );
        native.deliver(READY);
        native.deliver(r#"{"type":"menu","param":"bypass","x":0.5,"y":0.5,"items":[]}"#);
        native.tick();
        assert!(popups.shown().is_empty());
        assert!(log.borrow().shown.is_empty());
    }

    #[test]
    fn only_the_newest_of_the_menus_asked_for_in_one_tick_pops_up() {
        let (_parts, _, native, _posted, popups) = menu_page();
        native.deliver(MENU);
        native.deliver(r#"{"type":"menu","param":"bypass","x":1,"y":2,"items":[]}"#);
        native.tick();
        let points: Vec<(f64, f64)> = popups.shown().iter().map(|&(x, y, _)| (x, y)).collect();
        assert_eq!(points, [(1.0, 2.0)]);
    }

    #[test]
    fn a_menu_asked_for_before_the_session_ended_never_pops_up() {
        let (_parts, _, native, posted, popups) = menu_page();
        native.deliver(MENU);
        native.end_session();
        native.tick();
        assert!(popups.shown().is_empty());
        assert!(posted.0.borrow().is_empty());
    }

    #[test]
    fn a_page_call_runs_at_the_plugins_tick_and_the_next_native_tick_replies() {
        let (app, parts) = engine_panel();
        let posted = Posted::default();
        let native = native(parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        native.deliver(r#"{"type":"invoke","call":7,"command":"dialog"}"#);
        native.tick();
        assert_eq!(posted.0.borrow().len(), 1, "only the snapshot");
        app.tick();
        native.tick();
        assert_eq!(
            posted.0.borrow().last().map(String::as_str),
            Some(r#"{"type":"reply","call":7,"result":{"status":"ok","value":null}}"#)
        );
    }

    #[test]
    fn a_channels_messages_reach_the_page_and_close_once_its_dispatcher_is_gone() {
        let (app, parts) = engine_panel();
        let posted = Posted::default();
        let native = native(parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        native.deliver(
            r#"{"type":"invoke","call":4,"command":"meter","args":{"levels":"__CHANNEL__:9"}}"#,
        );
        app.tick();
        native.tick();
        assert_eq!(
            posted.0.borrow()[1..],
            [
                r#"{"type":"channel","channel":9,"message":0.25}"#,
                r#"{"type":"reply","call":4,"result":{"status":"ok","value":null}}"#,
            ],
            "the level, then the reply"
        );
        let levels = meter().expect("the command kept its channel");
        // The host releases the editor's view, which drops the page's
        // dispatcher.
        drop(native);
        assert_eq!(levels.send(0.5), Ok(()), "queued for the tick");
        assert!(!levels.is_closed());
        app.tick();
        assert!(levels.is_closed(), "the tick found the page gone");
        assert_eq!(levels.send(0.75), Ok(()), "dropped, as Tauri drops it");
    }

    #[test]
    fn each_path_reaches_the_page_as_the_text_that_serde_writes() {
        let (app, parts) = engine_panel();
        let level = hapto_params::Value::new(READING.level, parts.ui().set());
        let values = BoundValues::new().value("level", &level);
        let posted = Posted::default();
        let native = Native::new(parts, values, posted.clone(), Rc::new(NoPopups), None);
        native.deliver(READY);
        native.deliver(
            r#"{"type":"invoke","call":3,"command":"level","args":{"levels":"__CHANNEL__:2"}}"#,
        );
        app.tick();
        native.tick();
        // The async command runs on the runtime, and a later tick passes on
        // what it sent and returned.
        native.deliver(
            r#"{"type":"invoke","call":4,"command":"level_later","args":{"levels":"__CHANNEL__:5"}}"#,
        );
        wait_until("the async command's reply", || {
            app.tick();
            native.tick();
            let posted = posted.0.borrow();
            posted
                .last()
                .is_some_and(|last| last.contains(r#""call":4"#))
        });
        let event = native.dispatcher.borrow_mut().event("level", READING);
        event.expect("a reading writes");
        let posted = posted.0.borrow();
        assert!(
            posted[0].ends_with(r#""values":[{"key":"level","value":-23.4}]}"#),
            "{posted:?}"
        );
        // Through a `serde_json::Value`, the level would be
        // -23.399999618530273, the count 1.8446744073709552e19, and the
        // fields in alphabetical order.
        let reading = READING_TEXT;
        assert_eq!(
            posted[1..],
            [
                format!(r#"{{"type":"channel","channel":2,"message":{reading}}}"#),
                r#"{"type":"channelEnd","channel":2}"#.to_owned(),
                format!(
                    r#"{{"type":"reply","call":3,"result":{{"status":"ok","value":{reading}}}}}"#
                ),
                format!(r#"{{"type":"channel","channel":5,"message":{reading}}}"#),
                r#"{"type":"channelEnd","channel":5}"#.to_owned(),
                format!(
                    r#"{{"type":"reply","call":4,"result":{{"status":"ok","value":{reading}}}}}"#
                ),
                format!(r#"{{"type":"event","name":"level","payload":{reading}}}"#),
            ]
        );
    }

    #[test]
    fn a_page_call_waits_in_the_editors_parts_and_nothing_answers_it_until_it_runs() {
        let (_parts, editor_parts, _bypass) = panel();
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        native.deliver(r#"{"type":"invoke","call":7,"command":"ping"}"#);
        native.tick();
        assert_eq!(
            posted.0.borrow().len(),
            1,
            "only the snapshot: the call waits for the plugin's tick, which no engine runs here"
        );
        assert!(!native.in_command());
    }

    /// A plugin with two factory presets, which set its one parameter.
    struct Presetted;

    impl hapto_host::Plugin for Presetted {
        const INFO: hapto_host::PluginInfo = hapto_host::PluginInfo {
            id: "dev.example.presetted",
            ..<crate::fixtures::Panel as hapto_host::Plugin>::INFO
        };
        const PRESETS: hapto_host::Presets = hapto_host::Presets::new(&[
            hapto_host::Preset::new(
                "Off",
                r#"{"haptoStateVersion":1,"parameters":{"bypass":0}}"#,
            ),
            hapto_host::Preset::new("On", r#"{"haptoStateVersion":1,"parameters":{"bypass":1}}"#)
                .with_category("Lit"),
        ]);
        type Params = crate::fixtures::Bypass;
        type Processor = crate::fixtures::Through;

        fn new(_: crate::fixtures::Bypass, _: Parts) -> Self {
            Presetted
        }

        fn activate(&mut self, _: &hapto_host::ProcessSetup) -> crate::fixtures::Through {
            crate::fixtures::Through
        }
    }

    #[test]
    fn the_page_lists_loads_and_saves_the_plugin_s_presets() {
        let (_params, parts) = Parts::for_plugin::<Presetted>().expect("declared");
        let editor_parts = EditorParts::of(&parts);
        let driver = Driver::of(&parts);
        let folder =
            std::env::temp_dir().join(format!("hapto-webview-presets-{}", std::process::id()));
        parts.presets().set_folder(folder.clone());
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        let snapshot: Json = serde_json::from_str(&posted.0.borrow_mut().remove(0)).expect("JSON");
        let names: Vec<&str> = snapshot["presets"]["presets"]
            .as_array()
            .expect("the presets")
            .iter()
            .filter_map(|entry| entry["name"].as_str())
            .collect();
        assert_eq!(names, ["Off", "On"]);
        assert_eq!(snapshot["presets"]["presets"][1]["category"], "Lit");

        native.deliver(r#"{"type":"loadPreset","call":1,"preset":{"kind":"factory","name":"On"}}"#);
        native.deliver(r#"{"type":"savePreset","call":2,"name":"Mine"}"#);
        driver.tick();
        native.tick();
        let messages: Vec<Json> = posted
            .0
            .borrow_mut()
            .drain(..)
            .map(|text| serde_json::from_str(&text).expect("JSON"))
            .collect();
        let _ = std::fs::remove_dir_all(&folder);
        let kinds: Vec<&str> = messages
            .iter()
            .filter_map(|message| message["type"].as_str())
            .collect();
        assert_eq!(
            kinds,
            ["param", "presets", "reply", "reply"],
            "the load's write, the state, the replies"
        );
        let state = &messages[1]["state"];
        assert_eq!(state["presets"][2]["name"], "Mine");
        assert_eq!(
            state["current"],
            serde_json::json!({"kind": "user", "name": "Mine"})
        );
        assert_eq!(messages[2]["result"]["status"], "ok");
        assert_eq!(messages[3]["result"]["status"], "ok");
    }

    /// Each refusal reaches the page with its reason, and its message holds
    /// the whole chain of causes.
    #[test]
    fn a_refused_preset_request_tells_the_page_why() {
        let (_params, parts) = Parts::for_plugin::<Presetted>().expect("declared");
        let editor_parts = EditorParts::of(&parts);
        let driver = Driver::of(&parts);
        let folder =
            std::env::temp_dir().join(format!("hapto-webview-reasons-{}", std::process::id()));
        parts.presets().set_folder(folder.clone());
        std::fs::create_dir_all(&folder).expect("made");
        std::fs::write(folder.join("Broken.json"), "not JSON").expect("written");
        let posted = Posted::default();
        let native = native(editor_parts, posted.clone(), Rc::new(NoPopups));
        native.deliver(READY);
        native.deliver(r#"{"type":"savePreset","call":1,"name":"A"}"#);
        native.deliver(r#"{"type":"savePreset","call":2,"name":"B"}"#);
        native.deliver(r#"{"type":"renamePreset","call":3,"name":"B","to":"a"}"#);
        native.deliver(r#"{"type":"savePreset","call":4,"name":"a/b"}"#);
        native.deliver(r#"{"type":"deletePreset","call":5,"name":"Gone"}"#);
        native
            .deliver(r#"{"type":"loadPreset","call":6,"preset":{"kind":"user","name":"Broken"}}"#);
        driver.tick();
        native.tick();
        let _ = std::fs::remove_dir_all(&folder);
        let replies: Vec<Json> = posted
            .0
            .borrow_mut()
            .drain(..)
            .map(|text| serde_json::from_str::<Json>(&text).expect("JSON"))
            .filter(|message| message["type"] == "reply")
            .map(|message| message["result"].clone())
            .collect();
        let reasons: Vec<&str> = replies
            .iter()
            .map(|result| result["reason"].as_str().unwrap_or("none"))
            .collect();
        assert_eq!(
            reasons,
            ["none", "none", "taken", "badName", "notFound", "load"]
        );
        assert_eq!(
            replies[5]["message"],
            "the preset \"Broken\" didn't load: the saved block is not one JSON value"
        );
    }

    /// One handler of the page sets a value and saves a preset, as
    /// `useValue`'s write and `saveAs` do, before any tick.
    #[test]
    fn a_preset_saved_right_after_a_value_is_set_holds_the_value() {
        let (_params, mut parts) = Parts::for_plugin::<Presetted>().expect("declared");
        let label = parts.saved_value("label", String::new()).expect("free");
        let editor_parts = EditorParts::of(&parts);
        let driver = Driver::of(&parts);
        let folder =
            std::env::temp_dir().join(format!("hapto-webview-value-{}", std::process::id()));
        parts.presets().set_folder(folder.clone());
        let posted = Posted::default();
        let native = Native::new(
            editor_parts,
            BoundValues::new().value("label", &label),
            posted.clone(),
            Rc::new(NoPopups),
            None,
        );
        native.deliver(READY);
        driver.tick();
        native.tick();
        native.deliver(r#"{"type":"setValue","key":"label","value":"Drums"}"#);
        native.deliver(r#"{"type":"savePreset","call":1,"name":"Mine"}"#);
        driver.tick();
        native.tick();
        let file = std::fs::read_to_string(folder.join("Mine.json")).expect("saved");
        let _ = std::fs::remove_dir_all(&folder);
        let saved: Json = serde_json::from_str(&file).expect("JSON");
        assert_eq!(saved["extra"]["label"], "Drums");
        let current = parts.presets().current().expect("current");
        assert!(!current.modified, "the save's own value is no change");
    }
}
