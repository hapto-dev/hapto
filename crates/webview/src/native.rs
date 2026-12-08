//! The parts of the editor that don't use wry, so that their tests run on
//! every system. They are the page's native side, [`Native`], the hand-back
//! message, [`HAND_BACK`], and [`script`], which wraps a message for the
//! page's transport.

use std::cell::RefCell;

use hapto_bridge::{Answer, BoundValues, Call, Channels, Dispatcher, Outbox};
use hapto_host::EditorParts;
use hapto_host::ipc::Reply;
use serde_json::Value as Json;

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
/// arguments name.
struct PageReply {
    /// The call's answer, until the result is sent.
    answer: Option<Answer>,
    channels: Channels,
}

impl Reply for PageReply {
    fn result(&mut self, result: Result<Json, String>) {
        if let Some(answer) = self.answer.take() {
            answer.send(result);
        }
    }

    fn message(&mut self, channel: u32, message: Json) -> bool {
        self.channels.message(channel, message)
    }

    fn end(&mut self, channel: u32) {
        self.channels.end(channel);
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
pub(crate) struct Native<O> {
    dispatcher: RefCell<Dispatcher<O>>,
    parts: EditorParts,
}

impl<O: Outbox> Native<O> {
    /// Creates the native side over the plugin's parameters and `values`,
    /// posting to `outbox`, whose page calls the plugin's commands through
    /// `parts`.
    pub(crate) fn new(parts: EditorParts, values: BoundValues, outbox: O) -> Self {
        let caller = parts.clone();
        let dispatcher =
            Dispatcher::new(parts.ui().clone(), values, outbox).with_calls(move |call: Call| {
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

    /// Tells the page what the tick changed, and what its calls returned.
    pub(crate) fn tick(&self) {
        self.dispatcher.borrow_mut().tick();
    }

    /// Ends the page's session.
    pub(crate) fn end_session(&self) {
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

    use super::*;
    use crate::fixtures::{READY, engine_panel, meter, panel};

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

    #[test]
    fn a_page_call_runs_at_the_plugins_tick_and_the_next_native_tick_replies() {
        let (app, parts) = engine_panel();
        let posted = Posted::default();
        let native = Native::new(parts, BoundValues::new(), posted.clone());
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
        let native = Native::new(parts, BoundValues::new(), posted.clone());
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
    fn a_page_call_waits_in_the_editors_parts_and_nothing_answers_it_until_it_runs() {
        let (_parts, editor_parts, _bypass) = panel();
        let posted = Posted::default();
        let native = Native::new(editor_parts, BoundValues::new(), posted.clone());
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
}
