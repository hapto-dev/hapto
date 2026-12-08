//! The native side of the protocol: one page's conversation with the plugin,
//! driven by the messages the page sends and by the plugin's tick.
//!
//! A [`Dispatcher`] holds what the page shows: one [`Watch`] per listed
//! parameter, the gestures the page opened, and the change count of each
//! bound value it last posted. Each `ready` starts a page session: it closes
//! the gestures the last one left open, seeds every watch and every count
//! again, and answers with a snapshot read from them. From then on the tick
//! posts each change the watches and the counts see, whatever made it. Every
//! `set` and `gestureEnd` is answered from the parameter's watch, polled and
//! then read, never from the store: while another surface holds a gesture
//! open, the store may hold a host write every surface is holding back. A
//! value has no host whose writes are held back, so a `setValue` is
//! answered from the value itself. A page's `invoke` goes to the plugin's
//! side as a [`Call`], whose [`Answer`] the tick posts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hapto_params::{Gesture, ParamDecl, ParamId, UiParams, Value, Watch};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;

use crate::{
    CallResult, NativeMessage, Outbox, PROTOCOL_VERSION, PageMessage, ParamState, Position,
    ValueState,
};

/// A page's call of one of the plugin's commands, as a [`Dispatcher`] hands
/// it to the plugin's side ([`Dispatcher::with_calls`]): the command's name,
/// its arguments as the page sent them, and the [`Answer`] that takes its
/// result.
///
/// # Examples
///
/// The plugin's side keeps each call, as `hapto-webview` keeps it for the
/// plugin's tick, and answers it later:
///
/// ```
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// # use hapto_params::{Kind, ParamDecl, ParamSet};
/// use hapto_bridge::{BoundValues, Call, Dispatcher};
///
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
/// let kept: Rc<RefCell<Vec<Call>>> = Rc::default();
/// let into = Rc::clone(&kept);
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
///     .with_calls(move |call: Call| into.borrow_mut().push(call));
/// native.receive(r#"{"type":"ready","protocol":5}"#);
/// native.receive(r#"{"type":"invoke","call":1,"command":"rename","args":{"name":"Lead"}}"#);
///
/// let call = kept.borrow_mut().remove(0);
/// assert_eq!((call.command.as_str(), &call.args["name"]), ("rename", &serde_json::json!("Lead")));
/// call.answer.send(Ok(serde_json::Value::Null));
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug)]
pub struct Call {
    /// The command's name, as the page wrote it.
    pub command: String,
    /// Its arguments, as the page sent them, or `null` when it sent none.
    pub args: Json,
    /// What takes its result.
    pub answer: Answer,
    /// The channels that its arguments name, which take messages before
    /// the result and after it.
    pub channels: Channels,
}

/// What a call sent back, its result or a message through one of its
/// channels, until the dispatcher's tick posts it.
#[derive(Debug)]
struct Answered {
    /// The page session that made the call.
    session: u64,
    /// A [`NativeMessage::Reply`], [`NativeMessage::Channel`] or
    /// [`NativeMessage::ChannelEnd`].
    message: NativeMessage,
}

/// What the calls sent back, in order, until the dispatcher's tick posts it,
/// and the page session that listens, which every [`Answer`] and
/// [`Channels`] shares with the dispatcher.
#[derive(Debug, Default)]
struct Outgoing {
    /// The live page session's number, or `None` while no page listens.
    live: Option<u64>,
    answered: Vec<Answered>,
}

/// Takes the result of a page's [`Call`], at once or later, on the
/// dispatcher's thread.
///
/// The dispatcher's next [`tick`](Dispatcher::tick) posts it to the page that
/// made the call, after the changes that the tick posts, so the page shows
/// what the command changed by the time its call resolves. A result for a
/// page session that has ended is dropped, because the page that waited for
/// it is gone. An answer dropped unsent answers the call with an error, so
/// the page never waits for good.
///
/// # Examples
///
/// An error, which the page's call rejects with:
///
/// ```
/// # use hapto_params::{Kind, ParamDecl, ParamSet};
/// use hapto_bridge::{BoundValues, Call, Dispatcher, NativeMessage};
///
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
///     .with_calls(|call: Call| call.answer.send(Err("learn is armed already".into())));
/// native.receive(r#"{"type":"ready","protocol":5}"#);
/// native.receive(r#"{"type":"invoke","call":3,"command":"learn"}"#);
/// native.tick();
/// let posted = native.outbox_mut().last().expect("the reply");
/// let NativeMessage::Reply { call: 3, result } = serde_json::from_str(posted)? else {
///     return Err("a reply to call 3".into());
/// };
/// assert_eq!(result, hapto_bridge::CallResult::Err { message: "learn is armed already".into() });
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Answer {
    session: u64,
    call: u32,
    /// Where the dispatcher reads it, or `None` once it is sent. Once the
    /// dispatcher is gone, it takes nothing.
    outgoing: Option<Weak<RefCell<Outgoing>>>,
}

impl Answer {
    /// Answers the call with `result`: the command's value as JSON, or the
    /// text of what went wrong, which the page's call rejects with.
    pub fn send(mut self, result: Result<Json, String>) {
        self.put(result);
    }

    fn put(&mut self, result: Result<Json, String>) {
        let Some(outgoing) = self.outgoing.take().and_then(|weak| weak.upgrade()) else {
            return;
        };
        let result = match result {
            Ok(value) => CallResult::Ok { value },
            Err(message) => CallResult::Err { message },
        };
        outgoing.borrow_mut().answered.push(Answered {
            session: self.session,
            message: NativeMessage::Reply {
                call: self.call,
                result,
            },
        });
    }
}

/// The page's channels that one call's arguments name, through which the
/// plugin's side sends the page messages, before the call's result and after
/// it, as Tauri's `ipc::Channel` does.
///
/// The dispatcher's next [`tick`](Dispatcher::tick) posts each message, in
/// the order sent and in order with the call's result, to the page session
/// that made the call. Once that page is gone, because it reloaded or the
/// dispatcher was dropped, a message is dropped, and
/// [`message`](Self::message) says so, so the plugin's side can stop.
///
/// # Examples
///
/// A command's progress through the page's channel 7, before its result:
///
/// ```
/// # use hapto_params::{Kind, ParamDecl, ParamSet};
/// use hapto_bridge::{BoundValues, Call, Dispatcher, NativeMessage};
/// use serde_json::json;
///
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new()).with_calls(
///     |call: Call| {
///         call.channels.message(7, json!(50));
///         call.answer.send(Ok(json!("loaded")));
///         call.channels.end(7);
///     },
/// );
/// native.receive(r#"{"type":"ready","protocol":5}"#);
/// native.receive(r#"{"type":"invoke","call":1,"command":"load","args":{"progress":"__CHANNEL__:7"}}"#);
/// native.outbox_mut().clear();
/// native.tick();
/// let posted: Vec<NativeMessage> = native
///     .outbox_mut()
///     .iter()
///     .map(|text| serde_json::from_str(text))
///     .collect::<Result<_, _>>()?;
/// assert!(matches!(
///     &posted[..],
///     [
///         NativeMessage::Channel { channel: 7, .. },
///         NativeMessage::Reply { call: 1, .. },
///         NativeMessage::ChannelEnd { channel: 7 },
///     ]
/// ));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct Channels {
    session: u64,
    outgoing: Weak<RefCell<Outgoing>>,
}

impl Channels {
    /// Sends `message` through the page's channel `channel`, and returns
    /// whether the page that made the call still listens. Once it doesn't,
    /// the message is dropped.
    pub fn message(&self, channel: u32, message: Json) -> bool {
        self.post(NativeMessage::Channel { channel, message })
    }

    /// Ends the page's channel `channel`, which the page then frees.
    pub fn end(&self, channel: u32) {
        self.post(NativeMessage::ChannelEnd { channel });
    }

    /// Queues `message` for the page that made the call, and returns whether
    /// that page still listens.
    fn post(&self, message: NativeMessage) -> bool {
        let Some(outgoing) = self.outgoing.upgrade() else {
            return false;
        };
        let mut outgoing = outgoing.borrow_mut();
        if outgoing.live != Some(self.session) {
            return false;
        }
        outgoing.answered.push(Answered {
            session: self.session,
            message,
        });
        true
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.put(Err(
            "the plugin dropped the call without answering it".to_owned()
        ));
    }
}

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Answer")
            .field("call", &self.call)
            .field("sent", &self.outgoing.is_none())
            .finish()
    }
}

/// What a dispatcher hands each page's call to.
type Calls = Box<dyn FnMut(Call)>;

/// A bound value as the registry keeps it, whatever its type: read and
/// written as JSON.
trait Bound {
    /// Its change count: one atomic load, no lock.
    fn changes(&self) -> u64;

    /// Its change count and its value as JSON, read under one lock.
    fn read(&self) -> (u64, Json);

    /// Stores `value` as the user's write, or returns why it does not decode
    /// to the value's type, storing nothing.
    fn write(&self, value: Json) -> Result<(), serde_json::Error>;
}

impl<T> Bound for Value<T>
where
    T: Clone + Serialize + DeserializeOwned,
{
    fn changes(&self) -> u64 {
        Value::changes(self)
    }

    fn read(&self) -> (u64, Json) {
        let reading = Value::read(self);
        let json = serde_json::to_value(&reading.value);
        debug_assert!(
            json.is_ok(),
            "serde cannot write a bound value as JSON: {json:?}"
        );
        (reading.changes, json.unwrap_or(Json::Null))
    }

    fn write(&self, value: Json) -> Result<(), serde_json::Error> {
        self.set(T::deserialize(value)?);
        Ok(())
    }
}

/// The plugin's values a page shows and writes by key: state that is not a
/// parameter, such as a name, a path or a view setting.
///
/// Each is a [`Value`] the plugin keeps, so the page shows it as it is,
/// whatever changed it: a load, undo, the plugin's own write. A write from
/// the page is the user's, through [`Value::set`], so undo records it where
/// the plugin enrolled the value, as it does any plain value's: the writes
/// between two ticks are one step, the latest winning. A value crosses as
/// the JSON serde writes for its type, and a write from the page is stored
/// when it decodes to that type, and only then. The page binds one with
/// `useValue(key)`.
///
/// The type must be one serde can write as JSON: a map keyed by tuples is
/// not, and a debug build panics with the reason when it reads the value, so
/// the page gets no snapshot, where a release build sends null. A page's
/// numbers are doubles, so a whole number past 2^53 changes when the page
/// writes the value back; such a number crosses as a string.
///
/// A plugin that must refuse or change what the page writes keeps a command
/// for it (`hapto_host::commands`): a bound value stores every write that
/// decodes.
///
/// # Examples
///
/// The page renames the plugin, then the plugin renames itself, and the
/// next tick tells the page.
///
/// ```
/// use hapto_bridge::{BoundValues, Dispatcher};
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let ui = set.take_ui().expect("the first UI handle");
/// let label = Value::new(String::from("Untitled"), &set);
/// let values = BoundValues::new().value("label", &label);
/// let mut native = Dispatcher::new(ui, values, Vec::<String>::new());
///
/// native.receive(r#"{"type":"ready","protocol":5}"#);
/// native.receive(r#"{"type":"setValue","key":"label","value":"Lead"}"#);
/// assert_eq!(label.get(), "Lead");
///
/// label.set(String::from("Pad"));
/// native.tick();
/// assert_eq!(
///     native.outbox_mut().last().map(String::as_str),
///     Some(r#"{"type":"value","state":{"key":"label","value":"Pad"}}"#),
/// );
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Default)]
pub struct BoundValues {
    /// In the order they were bound, which the snapshot keeps.
    bound: Vec<(String, Box<dyn Bound>)>,
    by_key: HashMap<String, usize>,
}

impl BoundValues {
    /// Creates a registry with no value.
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds `value` under `key`: the page shows and writes it with
    /// `useValue(key)`. [`BoundValues`] shows one.
    ///
    /// # Panics
    ///
    /// When `key` was bound already: give each value its own key.
    pub fn value<T>(mut self, key: &str, value: &Value<T>) -> Self
    where
        T: Clone + Serialize + DeserializeOwned + 'static,
    {
        assert!(
            !self.by_key.contains_key(key),
            "the value {key:?} is bound twice: give each value its own key"
        );
        self.by_key.insert(key.to_owned(), self.bound.len());
        self.bound.push((key.to_owned(), Box::new(value.clone())));
        self
    }

    /// Returns the keys of the values, in the order they were bound.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.bound.iter().map(|(key, _)| key.as_str())
    }
}

impl std::fmt::Debug for BoundValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys: Vec<&str> = self.keys().collect();
        f.debug_struct("BoundValues").field("keys", &keys).finish()
    }
}

/// What a [`Dispatcher`] refused since it was made: messages it dropped
/// unanswered, and value writes it did not store.
///
/// A page built from the plugin's own declarations and values moves none of
/// them, so a count that moved is a page out of step with its plugin, or a
/// bug.
///
/// # Examples
///
/// ```
/// # use hapto_params::{Kind, ParamDecl, ParamSet};
/// use hapto_bridge::{BoundValues, Dispatcher, Refusals};
///
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new());
/// native.receive("not a message");
/// native.receive(r#"{"type":"set","param":"volume","normalized":0.5}"#);
/// native.receive(r#"{"type":"setValue","key":"label","value":"Lead"}"#);
/// let refused = Refusals { malformed: 1, unknown_params: 1, unknown_values: 1, ..Refusals::default() };
/// assert_eq!(native.refusals(), refused);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Refusals {
    /// Messages that did not decode ([`PageMessage::decode`]), dropped
    /// unanswered.
    pub malformed: u64,
    /// Gestures and writes that name a key the plugin does not list, dropped
    /// unanswered: no parameter has a state to answer with.
    pub unknown_params: u64,
    /// Value writes that name a key the plugin does not bind, dropped
    /// unanswered: no value has a state to answer with.
    pub unknown_values: u64,
    /// Value writes whose value does not decode to the bound value's type,
    /// each storing nothing and answered with the value the plugin holds.
    pub mistyped_values: u64,
}

/// One listed parameter as the page sees it.
#[derive(Debug)]
struct Listed {
    id: ParamId,
    watch: Watch,
    /// The gestures the page opened on it in this session, one per begin,
    /// so a page's two controls on one parameter each close their own.
    gestures: Vec<Gesture>,
}

/// One bound value as the page sees it.
struct Shown {
    key: String,
    value: Box<dyn Bound>,
    /// The change count of the state last posted to the page.
    posted: u64,
}

/// The native side of one page: it answers what the page sends, and tells it
/// of every change to the plugin's listed parameters and bound values.
///
/// It is driven by two calls on the UI thread: [`receive`](Self::receive)
/// for each message the page sent, and [`tick`](Self::tick) once per main
/// thread tick. It knows nothing of how text travels; what it posts goes to
/// its [`Outbox`] in order. The rules it keeps:
///
/// - **`ready`.** Answered with a snapshot of every listed parameter, in
///   declaration order, and every bound value, in the order bound, when the
///   page speaks [`PROTOCOL_VERSION`], and with a `reject` otherwise. Either
///   way it ends the page session before it: the gestures that session left
///   open close, once. A snapshot starts the next.
/// - **Writes.** `gestureBegin`, `set` and `gestureEnd` reach the parameter
///   through [`UiParams`], as a user's: one undo step per drag, and the host
///   hears one gesture however many controls drag one parameter. A `set`
///   outside a drag is a gesture of its own. Every `set` and `gestureEnd` is
///   answered with the parameter's state, changed or not.
/// - **Steps, resets and entries.** A `step`, `reset` or `enter` writes as a
///   `set` does and is answered as a `set` is. The parameter's own step,
///   default and units decide the value, so the page needs none of them. An
///   `enter` whose text does not read as a value writes nothing.
/// - **Values.** A `setValue` stores the value of its key from [`BoundValues`]
///   as the user's write, through [`Value::set`], when it decodes to the
///   value's type, and is answered with the value's state, stored or not.
/// - **Calls.** An `invoke` goes to the plugin's side as a [`Call`]
///   ([`with_calls`](Self::with_calls)), and the tick after its [`Answer`]
///   arrives posts the result, after the tick's changes. A result for a page
///   session that has ended is dropped, so a page never sees an answer to
///   another page's call. Until [`with_calls`](Self::with_calls) says where
///   they go, the dispatcher answers each call with an error, as a plugin
///   with no commands would.
/// - **Changes.** While a session is live, each tick posts the state of each
///   listed parameter and each bound value that moved since the last post,
///   whatever moved it: the host, undo, a load, learn, the plugin's own write
///   or another surface. Nothing moved costs one check per parameter and per
///   value, and no allocation.
/// - **Refusals.** A message that does not decode, and a write that names a
///   key the plugin does not list or bind, are dropped unanswered; a value
///   write that does not decode stores nothing and is answered. Each is
///   counted in [`refusals`](Self::refusals). Nothing the page sends makes it
///   panic.
///
/// [`end_session`](Self::end_session), or dropping it, ends the page
/// session, closing the gestures still open, as an editor does when it
/// closes.
///
/// # Examples
///
/// A page drags the gain; the host's automation then moves it, and the next
/// tick tells the page.
///
/// ```
/// use hapto_bridge::{BoundValues, Dispatcher, NativeMessage};
/// use hapto_params::{Kind, ParamDecl, ParamSet};
///
/// let set = ParamSet::from_decls([
///     ParamDecl::new("gain", "Gain", Kind::continuous(-60.0, 12.0, 0.1, None), 0.0)
///         .with_unit("dB"),
/// ])?;
/// let ui = set.take_ui().expect("the first UI handle");
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new());
/// let mut answers = |native: &mut Dispatcher<Vec<String>>| {
///     std::mem::take(native.outbox_mut())
///         .iter()
///         .map(|text| serde_json::from_str::<NativeMessage>(text))
///         .collect::<Result<Vec<_>, _>>()
/// };
///
/// native.receive(r#"{"type":"ready","protocol":5}"#);
/// assert!(matches!(answers(&mut native)?[..], [NativeMessage::Snapshot { .. }]));
///
/// // A drag: its set is answered with the snapped value, as text in its unit.
/// native.receive(r#"{"type":"gestureBegin","param":"gain"}"#);
/// native.receive(r#"{"type":"set","param":"gain","normalized":0.75}"#);
/// native.receive(r#"{"type":"gestureEnd","param":"gain"}"#);
/// let gain = set.id("gain").expect("declared");
/// assert_eq!(set.value(gain), -6.0);
/// let [NativeMessage::Param { state }, NativeMessage::Param { .. }] = &answers(&mut native)?[..]
/// else {
///     return Err("an answer to the set and one to the end".into());
/// };
/// assert_eq!(state.text, "-6 dB");
///
/// // Automation moves the gain: the next tick tells the page, once.
/// set.audio().host_write(gain, 1.0);
/// native.tick();
/// native.tick();
/// assert_eq!(answers(&mut native)?.len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Dispatcher<O> {
    ui: UiParams,
    calls: Calls,
    /// The calls' results and their channels' messages, until the tick
    /// posts them, and the live page session, which the calls share.
    outgoing: Rc<RefCell<Outgoing>>,
    outbox: O,
    params: Box<[Listed]>,
    /// In the order they were bound.
    values: Box<[Shown]>,
    /// Each bound value's index in `values`, by key.
    value_keys: HashMap<String, usize>,
    /// The page session's number, which each `ready` moves on, so a result
    /// knows the session it belongs to.
    session: u64,
    refusals: Refusals,
}

impl<O: Outbox> Dispatcher<O> {
    /// Creates the native side of a page over the plugin's listed
    /// parameters, as `ui` reaches them, and over `values`, with `outbox` to
    /// post to. It posts nothing until the page's first `ready`. Until
    /// [`with_calls`](Self::with_calls) says where they go, it answers each of
    /// the page's calls with an error.
    ///
    /// `ui` is a clone of the plugin's own handle (`EditorParts::ui` in
    /// `hapto-host`), so the page's drags are a user's: undo records them, and
    /// they share gestures with every other surface.
    ///
    /// Thread: UI, the thread `ui` lives on. [`Dispatcher`] shows one.
    pub fn new(ui: UiParams, values: BoundValues, outbox: O) -> Self {
        let params = ui
            .set()
            .ids()
            .map(|id| Listed {
                id,
                watch: ui.watch(id),
                gestures: Vec::new(),
            })
            .collect();
        let BoundValues { bound, by_key } = values;
        let values = bound
            .into_iter()
            .map(|(key, value)| Shown {
                posted: value.changes(),
                key,
                value,
            })
            .collect();
        Dispatcher {
            ui,
            calls: Box::new(|call: Call| {
                let message = format!("the plugin has no command {:?}", call.command);
                call.answer.send(Err(message));
            }),
            outgoing: Rc::default(),
            outbox,
            params,
            values,
            value_keys: by_key,
            session: 0,
            refusals: Refusals::default(),
        }
    }

    /// Hands each of the page's calls to `calls`, as a [`Call`] whose
    /// [`Answer`] takes its result, now or later. `hapto-webview` hands them
    /// to the plugin, whose tick runs them.
    ///
    /// # Examples
    ///
    /// A call answered at once, and posted by the next tick:
    ///
    /// ```
    /// # use hapto_params::{Kind, ParamDecl, ParamSet};
    /// use hapto_bridge::{BoundValues, Call, Dispatcher};
    ///
    /// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
    /// # let ui = set.take_ui().expect("the first UI handle");
    /// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
    ///     .with_calls(|call: Call| call.answer.send(Ok(serde_json::json!("1.0.0"))));
    /// native.receive(r#"{"type":"ready","protocol":5}"#);
    /// native.receive(r#"{"type":"invoke","call":1,"command":"version"}"#);
    /// native.tick();
    /// assert_eq!(
    ///     native.outbox_mut().last().map(String::as_str),
    ///     Some(r#"{"type":"reply","call":1,"result":{"status":"ok","value":"1.0.0"}}"#),
    /// );
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn with_calls(mut self, calls: impl FnMut(Call) + 'static) -> Self {
        self.calls = Box::new(calls);
        self
    }

    /// Handles one message the page sent, as the rules on [`Dispatcher`]
    /// say, posting whatever answers it.
    ///
    /// Thread: UI. [`Dispatcher`] shows each kind of message.
    pub fn receive(&mut self, text: &str) {
        let Ok(message) = PageMessage::decode(text) else {
            self.refusals.malformed += 1;
            return;
        };
        match message {
            PageMessage::Ready { protocol } => self.ready(protocol),
            PageMessage::GestureBegin { param } => {
                if let Some(index) = self.listed(&param) {
                    let gesture = self.ui.begin(self.params[index].id);
                    self.params[index].gestures.push(gesture);
                }
            }
            PageMessage::Set { param, normalized } => {
                self.write(&param, |decl, _| Some(decl.host_value(normalized.get())));
            }
            PageMessage::GestureEnd { param } => {
                if let Some(index) = self.listed(&param) {
                    // Dropping the token closes it; the last one closes the
                    // gesture for the host.
                    drop(self.params[index].gestures.pop());
                    self.answer(index);
                }
            }
            PageMessage::Step { param, steps } => {
                self.write(&param, |decl, value| Some(decl.kind.step_by(value, steps)));
            }
            PageMessage::Reset { param } => {
                self.write(&param, |decl, _| Some(decl.default_value()));
            }
            PageMessage::Enter { param, text } => {
                self.write(&param, |decl, value| decl.parse_real(&text, value));
            }
            PageMessage::Invoke {
                call,
                command,
                args,
            } => self.invoke(call, command, args),
            PageMessage::SetValue { key, value } => self.set_value(&key, value),
        }
    }

    /// Posts the state of each listed parameter and each bound value that
    /// moved since it was last posted, then the result of each call answered
    /// since, while a page session is live. Call it once per tick, after the
    /// plugin's own idle work, so the page hears what that tick changed.
    ///
    /// Thread: UI. [`Dispatcher`] shows one.
    pub fn tick(&mut self) {
        // Taking an empty list allocates nothing, and frees nothing.
        let answered = std::mem::take(&mut self.outgoing.borrow_mut().answered);
        if !self.live() {
            return;
        }
        for index in 0..self.params.len() {
            if self.params[index].watch.poll().is_some() {
                self.post_state(index);
            }
        }
        for index in 0..self.values.len() {
            let shown = &self.values[index];
            if shown.value.changes() != shown.posted {
                self.post_value(index);
            }
        }
        for Answered { session, message } in answered {
            if session == self.session {
                self.post(&message);
            }
        }
    }

    /// Posts an event to the page: something that happened and has no
    /// current value to hold. Nothing is posted while no page session is
    /// live, since no page is listening.
    ///
    /// Thread: UI.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_params::{Kind, ParamDecl, ParamSet};
    /// use hapto_bridge::{BoundValues, Dispatcher};
    ///
    /// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
    /// # let ui = set.take_ui().expect("the first UI handle");
    /// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new());
    /// native.event("learned", serde_json::json!({ "controller": 74 }));
    /// assert!(native.outbox_mut().is_empty(), "no page yet");
    ///
    /// native.receive(r#"{"type":"ready","protocol":5}"#);
    /// native.event("learned", serde_json::json!({ "controller": 74 }));
    /// assert_eq!(
    ///     native.outbox_mut().last().map(String::as_str),
    ///     Some(r#"{"type":"event","name":"learned","payload":{"controller":74}}"#),
    /// );
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn event(&mut self, name: &str, payload: Json) {
        if self.live() {
            self.post(&NativeMessage::Event {
                name: name.to_owned(),
                payload,
            });
        }
    }

    /// Ends the page session: the gestures the page left open close, once,
    /// and nothing is posted until the page's next `ready`.
    ///
    /// A shell calls it when its page goes away and the dispatcher stays, as
    /// an editor's does when its window closes and may open again: the
    /// calls and the values stay with the dispatcher. Dropping the
    /// dispatcher does the same.
    ///
    /// Thread: UI.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_params::{Kind, ParamDecl, ParamSet};
    /// use hapto_bridge::{BoundValues, Dispatcher};
    ///
    /// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
    /// # let gain = set.id("gain").expect("declared");
    /// # let ui = set.take_ui().expect("the first UI handle");
    /// let mut native = Dispatcher::new(ui.clone(), BoundValues::new(), Vec::<String>::new());
    /// native.receive(r#"{"type":"ready","protocol":5}"#);
    /// native.receive(r#"{"type":"gestureBegin","param":"gain"}"#);
    /// assert!(ui.is_open(gain));
    ///
    /// // The editor closes mid-drag: the drag ends for the host.
    /// native.end_session();
    /// assert!(!ui.is_open(gain));
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn end_session(&mut self) {
        for listed in &mut self.params {
            listed.gestures.clear();
        }
        self.set_live(false);
    }

    /// Returns what it refused since it was made. [`Refusals`] shows them.
    pub fn refusals(&self) -> Refusals {
        self.refusals
    }

    /// Returns the outbox it posts to, as a test reads back what the page
    /// was sent. [`Dispatcher`] shows one.
    pub fn outbox_mut(&mut self) -> &mut O {
        &mut self.outbox
    }

    /// Whether a snapshot answered the last `ready`, so a page session is
    /// live and the tick tells it of changes.
    fn live(&self) -> bool {
        self.outgoing.borrow().live.is_some()
    }

    /// Sets whether the page session is live, which the calls' channels read
    /// too.
    fn set_live(&mut self, live: bool) {
        self.outgoing.borrow_mut().live = live.then_some(self.session);
    }

    /// Ends the page session before it, then answers: a snapshot that starts
    /// the next, or a reject.
    fn ready(&mut self, protocol: u32) {
        for listed in &mut self.params {
            listed.gestures.clear();
        }
        self.session += 1;
        if protocol != PROTOCOL_VERSION {
            self.set_live(false);
            self.post(&NativeMessage::Reject {
                protocol: PROTOCOL_VERSION,
                message: format!(
                    "this plugin speaks protocol {PROTOCOL_VERSION} and the page {protocol}"
                ),
            });
            return;
        }
        // Seeded after the gestures closed, so each starts from the store.
        for listed in &mut self.params {
            listed.watch = self.ui.watch(listed.id);
        }
        self.set_live(true);
        let params = (0..self.params.len())
            .map(|index| self.state(index))
            .collect();
        let values = (0..self.values.len())
            .map(|index| self.value_state(index))
            .collect();
        self.post(&NativeMessage::Snapshot {
            protocol: PROTOCOL_VERSION,
            params,
            values,
        });
    }

    /// The index of the listed parameter `key` names, or `None`, counted, for
    /// a key the plugin does not list.
    fn listed(&mut self, key: &str) -> Option<usize> {
        let index = self.ui.set().id(key).map(ParamId::index);
        if index.is_none() {
            self.refusals.unknown_params += 1;
        }
        index
    }

    /// Writes the value that `to` returns for the listed parameter that `key`
    /// names, and answers with the parameter's state, changed or not. `to`
    /// gets the parameter's declaration and the value that a write compares
    /// with: the value an open gesture shows, or the store's. The write goes
    /// inside the page's open gesture on the parameter, or is a gesture of its
    /// own. When `to` returns `None`, nothing is written.
    fn write(&mut self, key: &str, to: impl FnOnce(&ParamDecl, f32) -> Option<f32>) {
        let Some(index) = self.listed(key) else {
            return;
        };
        let listed = &self.params[index];
        let now = self
            .ui
            .shown(listed.id)
            .unwrap_or_else(|| self.ui.value(listed.id));
        if let Some(value) = to(self.decl(listed.id), now) {
            match listed.gestures.last() {
                Some(gesture) => {
                    gesture.write(value);
                }
                None => {
                    self.ui.write(listed.id, value);
                }
            }
        }
        self.answer(index);
    }

    /// Answers a write with the state the parameter's watch shows once
    /// polled, changed or not.
    fn answer(&mut self, index: usize) {
        self.params[index].watch.poll();
        self.post_state(index);
    }

    /// Stores what the page wrote to the value `key` names, when it decodes,
    /// and answers with the value's state; a key nothing was bound under is
    /// dropped unanswered. Both refusals are counted.
    fn set_value(&mut self, key: &str, value: Json) {
        let Some(&index) = self.value_keys.get(key) else {
            self.refusals.unknown_values += 1;
            return;
        };
        if self.values[index].value.write(value).is_err() {
            self.refusals.mistyped_values += 1;
        }
        self.post_value(index);
    }

    /// Hands the page's call `call` of `command` to the plugin's side.
    fn invoke(&mut self, call: u32, command: String, args: Json) {
        let outgoing = Rc::downgrade(&self.outgoing);
        let channels = Channels {
            session: self.session,
            outgoing: Weak::clone(&outgoing),
        };
        let answer = Answer {
            session: self.session,
            call,
            outgoing: Some(outgoing),
        };
        (self.calls)(Call {
            command,
            args,
            answer,
            channels,
        });
    }

    fn post_state(&mut self, index: usize) {
        let state = self.state(index);
        self.post(&NativeMessage::Param { state });
    }

    fn post_value(&mut self, index: usize) {
        let state = self.value_state(index);
        self.post(&NativeMessage::Value { state });
    }

    /// What the page shows for a bound value: the value now, whose change
    /// count is then the one posted.
    fn value_state(&mut self, index: usize) -> ValueState {
        let shown = &mut self.values[index];
        let (changes, value) = shown.value.read();
        shown.posted = changes;
        ValueState {
            key: shown.key.clone(),
            value,
        }
    }

    /// What the page shows for a listed parameter: its watch's value.
    fn state(&self, index: usize) -> ParamState {
        let listed = &self.params[index];
        let decl = self.decl(listed.id);
        let value = listed.watch.value();
        ParamState {
            param: decl.key.to_owned(),
            normalized: Position::clamped(decl.kind.normalize(value)),
            text: text(decl, value),
        }
    }

    fn decl(&self, id: ParamId) -> &ParamDecl {
        self.ui.set().decl(id)
    }

    fn post(&mut self, message: &NativeMessage) {
        self.outbox.post(&message.encode());
    }
}

/// A value as the page shows it: as the host formats it, then the unit.
fn text(decl: &ParamDecl, value: f32) -> String {
    let mut text = decl.format_real(value);
    if !decl.unit.is_empty() {
        text.push(' ');
        text.push_str(decl.unit);
    }
    text
}

impl<O> std::fmt::Debug for Dispatcher<O> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher")
            .field("live", &self.outgoing.borrow().live)
            .field("refusals", &self.refusals)
            .finish_non_exhaustive()
    }
}
