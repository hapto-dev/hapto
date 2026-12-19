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
//! side as a [`Call`], whose [`Answer`] the tick posts. A preset request goes
//! to [`PresetAccess`] at once, and the tick posts its answer after the
//! presets' new state.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use hapto_params::{Gesture, LiveValue, ParamDecl, ParamId, UiParams, Value, Watch};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use serde_json::value::RawValue;

use crate::{
    CallResult, EncodeError, LearnState, MenuItem, NativeMessage, Outbox, PROTOCOL_VERSION,
    PageMessage, ParamState, Position, RemapState, ValueState,
};

mod presets;

use presets::NoPresets;
pub use presets::{PresetAccess, PresetFailure};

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
/// use serde_json::value::RawValue;
///
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
/// let kept: Rc<RefCell<Vec<Call>>> = Rc::default();
/// let into = Rc::clone(&kept);
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
///     .with_calls(move |call: Call| into.borrow_mut().push(call));
/// native.receive(r#"{"type":"ready","protocol":9}"#);
/// native.receive(r#"{"type":"invoke","call":1,"command":"rename","args":{"name":"Lead"}}"#);
///
/// let call = kept.borrow_mut().remove(0);
/// assert_eq!((call.command.as_str(), &call.args["name"]), ("rename", &serde_json::json!("Lead")));
/// call.answer.send(Ok(RawValue::NULL.to_owned()));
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
/// native.receive(r#"{"type":"ready","protocol":9}"#);
/// native.receive(r#"{"type":"invoke","call":3,"command":"learn"}"#);
/// native.tick();
/// let posted = native.outbox_mut().last().expect("the reply");
/// let NativeMessage::Reply { call: 3, result } = serde_json::from_str(posted)? else {
///     return Err("a reply to call 3".into());
/// };
/// let refused = "learn is armed already".into();
/// assert_eq!(result, hapto_bridge::CallResult::Err { message: refused, reason: None });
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
    /// Answers the call with `result`, which is the JSON text of the
    /// command's value or the text of what went wrong, which the page's call
    /// rejects with.
    ///
    /// The reply carries the JSON text to the page as it is, so the plugin's
    /// side writes it once, with `serde_json::value::to_raw_value`, from the
    /// value's own type. Text built by hand is passed on as it is too, so a
    /// number outside an `f64`'s range, such as `1e400`, reaches the page as
    /// `Infinity`. `to_raw_value` never writes one, because it writes a
    /// non-finite float as `null`.
    pub fn send(mut self, result: Result<Box<RawValue>, String>) {
        self.put(result);
    }

    fn put(&mut self, result: Result<Box<RawValue>, String>) {
        let Some(outgoing) = self.outgoing.take() else {
            return;
        };
        let result = match result {
            Ok(value) => CallResult::Ok { value },
            Err(message) => CallResult::Err {
                message,
                reason: None,
            },
        };
        let reply = NativeMessage::Reply {
            call: self.call,
            result,
        };
        queue(&outgoing, self.session, reply);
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
/// use serde_json::value::to_raw_value;
///
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
/// let (progress, loaded) = (to_raw_value(&50)?, to_raw_value("loaded")?);
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new()).with_calls(
///     move |call: Call| {
///         call.channels.message(7, progress.clone());
///         call.answer.send(Ok(loaded.clone()));
///         call.channels.end(7);
///     },
/// );
/// native.receive(r#"{"type":"ready","protocol":9}"#);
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
    /// Sends `message`, the JSON text of a value, through the page's channel
    /// `channel`, and returns whether the page that made the call still
    /// listens.
    ///
    /// Once that page doesn't listen, the message is dropped. The page gets
    /// the text as it is, as it gets a call's result, so a number outside an
    /// `f64`'s range reaches it as `Infinity`, as [`Answer::send`] says.
    pub fn message(&self, channel: u32, message: Box<RawValue>) -> bool {
        self.post(NativeMessage::Channel { channel, message })
    }

    /// Ends the page's channel `channel`, which the page then frees.
    pub fn end(&self, channel: u32) {
        self.post(NativeMessage::ChannelEnd { channel });
    }

    /// Queues `message` for the page that made the call, and returns whether
    /// that page still listens.
    fn post(&self, message: NativeMessage) -> bool {
        queue(&self.outgoing, self.session, message)
    }
}

/// Queues `message` in `outgoing` for the page session `session`, and
/// returns whether that session is still live. Once it isn't, or the
/// dispatcher is gone, the message is dropped.
fn queue(outgoing: &Weak<RefCell<Outgoing>>, session: u64, message: NativeMessage) -> bool {
    let Some(outgoing) = outgoing.upgrade() else {
        return false;
    };
    let mut outgoing = outgoing.borrow_mut();
    if outgoing.live != Some(session) {
        return false;
    }
    outgoing.answered.push(Answered { session, message });
    true
}

/// A parameter's learn state and the name of its controller, which
/// [`Learning::read`] returns.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{LearnReading, LearnState};
///
/// let reading = LearnReading {
///     state: LearnState::Learned,
///     controller: Some("CC 20 on channel 2".to_owned()),
/// };
/// // A parameter's learn starts off, with no controller.
/// assert_ne!(reading, LearnReading::default());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LearnReading {
    /// The parameter's learn state.
    pub state: LearnState,
    /// The name of the controller that drives the parameter, or `None` while
    /// none does.
    pub controller: Option<String>,
}

/// How a [`Dispatcher`] reaches the plugin's MIDI learn, which
/// `hapto-webview` gives it from the editor's parts
/// ([`Dispatcher::with_learning`]).
///
/// Thread: UI, as the dispatcher's.
///
/// # Examples
///
/// A learn that only keeps which parameter is armed, as a test's might:
///
/// ```
/// use std::cell::Cell;
/// use std::rc::Rc;
///
/// use hapto_bridge::{BoundValues, Dispatcher, LearnReading, LearnState, Learning};
/// use hapto_params::{Kind, ParamDecl, ParamId, ParamSet};
///
/// #[derive(Clone, Default)]
/// struct Armed(Rc<Cell<Option<ParamId>>>);
///
/// impl Learning for Armed {
///     fn changes(&mut self) -> u64 {
///         u64::from(self.0.get().is_some())
///     }
///
///     fn read(&self, param: ParamId) -> Option<LearnReading> {
///         let armed = self.0.get() == Some(param);
///         let state = if armed { LearnState::Armed } else { LearnState::Off };
///         Some(LearnReading { state, controller: None })
///     }
///
///     fn learn(&mut self, param: ParamId) {
///         self.0.set(Some(param));
///     }
///
///     fn forget(&mut self, param: ParamId) {
///         self.cancel(param);
///     }
///
///     fn cancel(&mut self, param: ParamId) {
///         if self.0.get() == Some(param) {
///             self.0.set(None);
///         }
///     }
/// }
///
/// let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// let ui = set.take_ui().expect("the first UI handle");
/// let armed = Armed::default();
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
///     .with_learning(armed.clone());
/// native.receive(r#"{"type":"ready","protocol":9}"#);
/// native.receive(r#"{"type":"learn","param":"gain"}"#);
/// assert!(armed.0.get().is_some());
/// let posted = native.outbox_mut().last().cloned().unwrap_or_default();
/// assert!(posted.contains(r#""learn":"armed""#), "{posted}");
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
pub trait Learning {
    /// Returns a count that goes up whenever a parameter's learn state or its
    /// controller, or a remap's state, may have changed, so a tick reads each
    /// of them again only then.
    fn changes(&mut self) -> u64;

    /// Returns `param`'s learn now, or `None` while learn can't be read, as
    /// while the plugin holds it. The page then keeps what it has, and the
    /// next tick reads it again.
    fn read(&self, param: ParamId) -> Option<LearnReading>;

    /// Arms learn on `param`, so the next controller that arrives drives it.
    /// Where learn can't drive `param`, it arms nothing.
    fn learn(&mut self, param: ParamId);

    /// Forgets the controller that drives `param`, if one does, and stops
    /// learn waiting for one on it.
    fn forget(&mut self, param: ParamId);

    /// Stops learn waiting for a controller on `param`, which keeps the one
    /// that drives it. It leaves learn that waits on anything else as it is.
    fn cancel(&mut self, param: ParamId);

    /// Returns each remap's state now, in the order that the plugin names
    /// them, or `None` while learn can't be read. Unless it's given, the
    /// plugin has no remaps, so the methods below are never called.
    fn remaps(&self) -> Option<Vec<RemapState>> {
        Some(Vec::new())
    }

    /// Arms learn on the remap `remap`, so the next controller that arrives
    /// plays it. With learn off, it arms nothing.
    fn learn_remap(&mut self, remap: &str) {
        let _ = remap;
    }

    /// Gives the remap `remap` its own controller back, not reversed, and
    /// stops learn waiting for one on it.
    fn forget_remap(&mut self, remap: &str) {
        let _ = remap;
    }

    /// Stops learn waiting for a controller on the remap `remap`, which keeps
    /// the one that plays it. It leaves learn that waits on anything else as
    /// it is.
    fn cancel_remap(&mut self, remap: &str) {
        let _ = remap;
    }

    /// Reverses the values of the controller that plays the remap `remap`, or
    /// stops reversing them.
    fn reverse_remap(&mut self, remap: &str, reversed: bool) {
        let _ = (remap, reversed);
    }
}

/// The [`Learning`] of a dispatcher that was given none, under which learn
/// can drive no parameter.
#[derive(Debug, Clone, Copy, Default)]
struct NoLearning;

impl Learning for NoLearning {
    fn changes(&mut self) -> u64 {
        0
    }

    fn read(&self, _param: ParamId) -> Option<LearnReading> {
        Some(LearnReading {
            state: LearnState::Unavailable,
            controller: None,
        })
    }

    fn learn(&mut self, _param: ParamId) {}

    fn forget(&mut self, _param: ParamId) {}

    fn cancel(&mut self, _param: ParamId) {}
}

/// A page's request about a parameter's menu, as a [`Dispatcher`] hands it
/// to the plugin's side ([`Dispatcher::with_menus`]), which `hapto-webview`
/// answers with the host's menu or the system's.
///
/// # Examples
///
/// A plugin's side that chooses the page's first item in every menu, as a
/// test's might:
///
/// ```
/// use hapto_bridge::{BoundValues, Dispatcher, MenuCall, MenuItem};
/// # use hapto_params::{Kind, ParamDecl, ParamSet};
/// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// # let ui = set.take_ui().expect("the first UI handle");
///
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
///     .with_menus(|call| match call {
///         MenuCall::Open { items, choice, .. } => {
///             if let Some(MenuItem::Item { id, .. }) = items.into_iter().next() {
///                 choice.send(id);
///             }
///         }
///         MenuCall::List { list, .. } => list.send(Vec::new()),
///         MenuCall::Choose { .. } => {}
///     });
/// native.receive(r#"{"type":"ready","protocol":9}"#);
/// native.receive(
///     r#"{"type":"menu","param":"gain","x":1.5,"y":2.5,"items":[{"kind":"item","id":"copy","text":"Copy"}]}"#,
/// );
/// native.tick();
/// assert_eq!(
///     native.outbox_mut().last().map(String::as_str),
///     Some(r#"{"type":"menuChosen","param":"gain","item":"copy"}"#),
/// );
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug)]
pub enum MenuCall {
    /// Open `param`'s menu at a point of the page, with the host's items
    /// where the host offers a menu, then Learn and Forget, then the page's
    /// own `items`, and run what the user chooses. A choice of one of `items`
    /// goes to `choice`, so the page runs it.
    Open {
        /// The parameter.
        param: ParamId,
        /// The point's distance from the page's left edge, in CSS pixels.
        x: f64,
        /// The point's distance from the page's top edge, in CSS pixels.
        y: f64,
        /// The page's own items.
        items: Vec<MenuItem>,
        /// What takes the page's item that the user chose.
        choice: MenuChoice,
    },
    /// List the items of `param`'s menu besides the page's own, for a page
    /// that draws its own menu.
    List {
        /// The parameter.
        param: ParamId,
        /// What takes the items.
        list: MenuList,
    },
    /// Run the item `item` of the ones that a [`List`](Self::List) gave.
    Choose {
        /// The parameter.
        param: ParamId,
        /// The item's `id`.
        item: String,
    },
}

/// Takes the page's own item that the user chose in a parameter's menu,
/// which the dispatcher's next [`tick`](Dispatcher::tick) posts to the page
/// as a [`NativeMessage::MenuChosen`], so the page runs it. A choice for a
/// page session that has ended is dropped, and nothing is posted when the
/// user chose none.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{MenuCall, MenuItem};
///
/// /// Chooses the page's first item, as a user who clicks it at once does.
/// fn choose_first(call: MenuCall) {
///     if let MenuCall::Open { items, choice, .. } = call {
///         if let Some(MenuItem::Item { id, .. }) = items.into_iter().next() {
///             choice.send(id);
///         }
///     }
/// }
/// ```
#[derive(Debug)]
pub struct MenuChoice {
    session: u64,
    param: String,
    outgoing: Weak<RefCell<Outgoing>>,
}

impl MenuChoice {
    /// Tells the page that the user chose its item `item`.
    pub fn send(self, item: String) {
        let param = self.param;
        queue(
            &self.outgoing,
            self.session,
            NativeMessage::MenuChosen { param, item },
        );
    }
}

/// Takes the items of a parameter's menu besides the page's own, which the
/// dispatcher's next [`tick`](Dispatcher::tick) posts to the page as a
/// [`NativeMessage::MenuItems`]. If it's dropped unsent, it posts an empty
/// list, so the page never waits forever.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{MenuCall, MenuItem};
///
/// /// Lists one item of the plugin's for every parameter's menu.
/// fn list(call: MenuCall) {
///     if let MenuCall::List { list, .. } = call {
///         list.send(vec![MenuItem::Item {
///             id: "copy".to_owned(),
///             text: "Copy value".to_owned(),
///             enabled: true,
///             checked: false,
///         }]);
///     }
/// }
/// ```
pub struct MenuList {
    session: u64,
    param: String,
    /// Where the dispatcher reads it, or `None` once it is sent.
    outgoing: Option<Weak<RefCell<Outgoing>>>,
}

impl MenuList {
    /// Answers with `items`, in the menu's order.
    pub fn send(mut self, items: Vec<MenuItem>) {
        self.put(items);
    }

    fn put(&mut self, items: Vec<MenuItem>) {
        if let Some(outgoing) = self.outgoing.take() {
            let param = std::mem::take(&mut self.param);
            queue(
                &outgoing,
                self.session,
                NativeMessage::MenuItems { param, items },
            );
        }
    }
}

impl Drop for MenuList {
    fn drop(&mut self) {
        self.put(Vec::new());
    }
}

impl std::fmt::Debug for MenuList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MenuList")
            .field("param", &self.param)
            .field("sent", &self.outgoing.is_none())
            .finish()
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

/// Why a bound value stored nothing of what the page wrote.
enum Unwritten {
    /// The processor writes the value, and the page only reads it.
    ReadOnly,
    /// It does not decode to the value's type.
    Mistyped,
}

/// A bound value as the registry keeps it, whatever its type. The dispatcher
/// reads it as JSON text and writes it from a `serde_json::Value`.
trait Bound {
    /// Its change count: one atomic load, no lock.
    fn changes(&self) -> u64;

    /// Its change count and its value's JSON text, which is at least as new
    /// as the count.
    fn read(&self) -> (u64, Box<RawValue>);

    /// Stores `value` as the user's write, or returns why it stored nothing.
    fn write(&self, value: Json) -> Result<(), Unwritten>;
}

/// Returns the JSON text that serde writes for `value`, which the message
/// carries to the page as it is.
fn json<T: Serialize>(value: &T) -> Box<RawValue> {
    // `to_raw_value` refuses invalid JSON that a broken `Serialize` impl wrote.
    let json = serde_json::value::to_raw_value(value);
    debug_assert!(
        json.is_ok(),
        "serde cannot write a bound value as JSON: {json:?}"
    );
    json.unwrap_or_else(|_| RawValue::NULL.to_owned())
}

impl<T> Bound for Value<T>
where
    T: Clone + Serialize + DeserializeOwned,
{
    fn changes(&self) -> u64 {
        Value::changes(self)
    }

    fn read(&self) -> (u64, Box<RawValue>) {
        let reading = Value::read(self);
        (reading.changes, json(&reading.value))
    }

    fn write(&self, value: Json) -> Result<(), Unwritten> {
        let value = T::deserialize(value).map_err(|_| Unwritten::Mistyped)?;
        self.set(value);
        Ok(())
    }
}

impl<T> Bound for LiveValue<T>
where
    T: Copy + PartialEq + Send + Serialize + 'static,
{
    fn changes(&self) -> u64 {
        LiveValue::changes(self)
    }

    fn read(&self) -> (u64, Box<RawValue>) {
        let changes = LiveValue::changes(self);
        (changes, json(&self.get()))
    }

    fn write(&self, _value: Json) -> Result<(), Unwritten> {
        Err(Unwritten::ReadOnly)
    }
}

/// The plugin's values a page shows and writes by key: state that is not a
/// parameter, such as a name, a path or a view setting.
///
/// Each is a [`Value`] the plugin keeps, so the page shows it as it is,
/// whatever changed it: a load, undo, the plugin's own write. A write from
/// the page is the user's, through [`Value::set`], so undo records it where
/// the plugin enrolled the value, as it does any plain value's: the writes
/// between two ticks are one step, the latest winning. A write from the page
/// is stored when it decodes to the value's type, and only then. The page
/// binds one with `useValue(key)`.
///
/// A value crosses as the JSON text that serde writes for its type, written
/// once. So an `f32` reaches the page as its own shortest text, such as
/// `-23.4`, a struct's fields come in the order that it declares them, and a
/// map's keys come in the order that it iterates them. A `HashMap`'s order
/// can change whenever the map is rebuilt, even between two ticks, so a page
/// that shows a map's entries in order needs a `BTreeMap`, an `IndexMap` or a
/// sort of its own. Keys that are whole numbers, such as `"10"`, are
/// unaffected, because JavaScript lists them first, in numeric order.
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
/// A [`LiveValue`], which the plugin's processor writes, is bound with
/// [`live_value`](Self::live_value). The page reads it as it reads the
/// others, and writes none.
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
/// native.receive(r#"{"type":"ready","protocol":9}"#);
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
    pub fn value<T>(self, key: &str, value: &Value<T>) -> Self
    where
        T: Clone + Serialize + DeserializeOwned + 'static,
    {
        self.bound(key, Box::new(value.clone()))
    }

    /// Binds `value`, which the plugin's processor writes, under `key`: the
    /// page shows it with `useValue(key)`. A page that writes it anyway
    /// stores nothing, and [`Refusals::read_only_values`] counts it.
    ///
    /// # Panics
    ///
    /// When `key` was bound already: give each value its own key.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_bridge::PROTOCOL_VERSION;
    /// use hapto_bridge::{BoundValues, Dispatcher};
    /// use hapto_params::{LiveValue, ParamSet};
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let ui = set.take_ui().expect("the first UI handle");
    /// let level = LiveValue::new(0.0_f32, &set);
    /// let values = BoundValues::new().live_value("level", &level);
    /// let mut native = Dispatcher::new(ui, values, Vec::<String>::new());
    /// # native.receive(&format!(r#"{{"type":"ready","protocol":{PROTOCOL_VERSION}}}"#));
    ///
    /// // The processor writes it, and the tick after sends it to the page.
    /// let mut writer = level.writer();
    /// writer.write_max(0.5);
    /// # set.tick_live(true);
    /// native.tick();
    /// assert_eq!(
    ///     native.outbox_mut().last().map(String::as_str),
    ///     Some(r#"{"type":"value","state":{"key":"level","value":0.5}}"#),
    /// );
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn live_value<T>(self, key: &str, value: &LiveValue<T>) -> Self
    where
        T: Copy + PartialEq + Send + Serialize + 'static,
    {
        self.bound(key, Box::new(value.clone()))
    }

    fn bound(mut self, key: &str, value: Box<dyn Bound>) -> Self {
        assert!(
            !self.by_key.contains_key(key),
            "the value {key:?} is bound twice: give each value its own key"
        );
        self.by_key.insert(key.to_owned(), self.bound.len());
        self.bound.push((key.to_owned(), value));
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
    /// Messages that name a remap the plugin does not have, dropped
    /// unanswered.
    pub unknown_remaps: u64,
    /// Value writes whose value does not decode to the bound value's type,
    /// each storing nothing and answered with the value the plugin holds.
    pub mistyped_values: u64,
    /// Value writes that name a value which the plugin's processor writes,
    /// each storing nothing and answered with the value the plugin holds.
    pub read_only_values: u64,
}

/// One listed parameter as the page sees it.
#[derive(Debug)]
struct Listed {
    id: ParamId,
    watch: Watch,
    /// Its learn as last posted.
    learn: LearnReading,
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
///   value's type, and is answered with the value's state, stored or not. One
///   that names a [`LiveValue`] stores nothing.
/// - **Calls.** An `invoke` goes to the plugin's side as a [`Call`]
///   ([`with_calls`](Self::with_calls)), and the tick after its [`Answer`]
///   arrives posts the result, after the tick's changes. A result for a page
///   session that has ended is dropped, so a page never sees an answer to
///   another page's call. Until [`with_calls`](Self::with_calls) says where
///   they go, the dispatcher answers each call with an error, as a plugin
///   with no commands would.
/// - **Learn.** A message about a parameter's learn or about a remap goes to
///   the [`Learning`], and is answered with the parameter's or the remap's
///   state, changed or not.
/// - **Changes.** While a session is live, each tick posts the state of each
///   listed parameter, bound value and remap that moved since the last post,
///   whatever moved it: the host, undo, a load, learn, the plugin's own write
///   or another surface. Nothing moved costs one check per parameter and per
///   value, and no allocation.
/// - **Refusals.** A message that does not decode, and a write that names a
///   key the plugin does not list or bind, are dropped unanswered; a value
///   write that does not decode, or that names a [`LiveValue`], stores
///   nothing and is answered. Each is counted in
///   [`refusals`](Self::refusals). Nothing the page sends makes it panic.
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
/// native.receive(r#"{"type":"ready","protocol":9}"#);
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
    /// Each remap's state as last posted, in the order that the plugin names
    /// them.
    remaps: Vec<RemapState>,
    /// In the order they were bound.
    values: Box<[Shown]>,
    /// Each bound value's index in `values`, by key.
    value_keys: HashMap<String, usize>,
    /// The page session's number, which each `ready` moves on, so a result
    /// knows the session it belongs to.
    session: u64,
    refusals: Refusals,
    learning: Box<dyn Learning>,
    /// What `learning` said its changes were when the parameters' learn and
    /// the remaps were last read.
    learned: u64,
    /// Whether learn couldn't be read since, so the next tick reads every
    /// parameter's again, and the remaps.
    unread: bool,
    menus: Box<dyn FnMut(MenuCall)>,
    presets: Box<dyn PresetAccess>,
    /// What `presets` said its changes were when their state was last
    /// posted.
    presets_seen: u64,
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
                learn: LearnReading::default(),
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
            remaps: Vec::new(),
            values,
            value_keys: by_key,
            session: 0,
            refusals: Refusals::default(),
            learning: Box::new(NoLearning),
            learned: 0,
            unread: false,
            menus: Box::new(|_| {}),
            presets: Box::new(NoPresets),
            presets_seen: 0,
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
    /// use serde_json::value::to_raw_value;
    ///
    /// # let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
    /// # let ui = set.take_ui().expect("the first UI handle");
    /// let version = to_raw_value("1.0.0")?;
    /// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
    ///     .with_calls(move |call: Call| call.answer.send(Ok(version.clone())));
    /// native.receive(r#"{"type":"ready","protocol":9}"#);
    /// native.receive(r#"{"type":"invoke","call":1,"command":"version"}"#);
    /// native.tick();
    /// assert_eq!(
    ///     native.outbox_mut().last().map(String::as_str),
    ///     Some(r#"{"type":"reply","call":1,"result":{"status":"ok","value":"1.0.0"}}"#),
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn with_calls(mut self, calls: impl FnMut(Call) + 'static) -> Self {
        self.calls = Box::new(calls);
        self
    }

    /// Reaches the plugin's MIDI learn through `learning`, so each
    /// parameter's state carries its learn, the page's `learn`, `forget` and
    /// `cancelLearn` reach it, and the page has the plugin's remaps. Until it
    /// is given, every parameter's learn is off, and there are no remaps.
    pub fn with_learning(mut self, learning: impl Learning + 'static) -> Self {
        self.learning = Box::new(learning);
        self
    }

    /// Hands each of the page's requests about a parameter's menu to
    /// `menus`, as a [`MenuCall`]. Until it is given, a menu opens nothing
    /// and a list holds no items.
    pub fn with_menus(mut self, menus: impl FnMut(MenuCall) + 'static) -> Self {
        self.menus = Box::new(menus);
        self
    }

    /// Reaches the plugin's presets through `presets`, so the snapshot and
    /// each tick carry their state, and the page's requests to load, save,
    /// rename and delete one reach them. Until it is given, the plugin has
    /// no presets, and each request is answered with an error.
    /// [`PresetAccess`] shows one.
    pub fn with_presets(mut self, presets: impl PresetAccess + 'static) -> Self {
        self.presets = Box::new(presets);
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
            PageMessage::Learn { param } => {
                self.teach_param(&param, |learning, id| learning.learn(id));
            }
            PageMessage::Forget { param } => {
                self.teach_param(&param, |learning, id| learning.forget(id));
            }
            PageMessage::CancelLearn { param } => {
                self.teach_param(&param, |learning, id| learning.cancel(id));
            }
            PageMessage::LearnRemap { remap } => {
                self.teach_remap(&remap, |learning| learning.learn_remap(&remap));
            }
            PageMessage::ForgetRemap { remap } => {
                self.teach_remap(&remap, |learning| learning.forget_remap(&remap));
            }
            PageMessage::CancelLearnRemap { remap } => {
                self.teach_remap(&remap, |learning| learning.cancel_remap(&remap));
            }
            PageMessage::ReverseRemap { remap, reversed } => {
                self.teach_remap(&remap, |learning| {
                    learning.reverse_remap(&remap, reversed);
                });
            }
            PageMessage::Menu { param, x, y, items } => {
                if let Some(index) = self.listed(&param) {
                    let choice = MenuChoice {
                        session: self.session,
                        param,
                        outgoing: Rc::downgrade(&self.outgoing),
                    };
                    let param = self.params[index].id;
                    (self.menus)(MenuCall::Open {
                        param,
                        x,
                        y,
                        items,
                        choice,
                    });
                }
            }
            PageMessage::ListMenu { param } => {
                let index = self.listed(&param);
                let list = MenuList {
                    session: self.session,
                    param,
                    outgoing: Some(Rc::downgrade(&self.outgoing)),
                };
                // A parameter that isn't listed has no menu. Its list drops
                // unsent and posts no items, so the page's request is
                // answered all the same.
                if let Some(index) = index {
                    let param = self.params[index].id;
                    (self.menus)(MenuCall::List { param, list });
                }
            }
            PageMessage::Choose { param, item } => {
                if let Some(index) = self.listed(&param) {
                    let param = self.params[index].id;
                    (self.menus)(MenuCall::Choose { param, item });
                }
            }
            PageMessage::LoadPreset { .. }
            | PageMessage::SavePreset { .. }
            | PageMessage::RenamePreset { .. }
            | PageMessage::DeletePreset { .. } => self.request_preset(message),
        }
    }

    /// Posts the state of each listed parameter, remap and bound value that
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
        // The parameters' learn and the remaps are read again only when
        // `learning` says that they may have changed.
        let changes = self.learning.changes();
        let learned = std::mem::replace(&mut self.learned, changes) != changes
            || std::mem::take(&mut self.unread);
        for index in 0..self.params.len() {
            let listed = &mut self.params[index];
            let moved = listed.watch.poll().is_some();
            let relearned = learned
                && match self.learning.read(listed.id) {
                    Some(learn) => learn != listed.learn,
                    None => {
                        self.unread = true;
                        false
                    }
                };
            if moved || relearned {
                self.post_state(index);
            }
        }
        if learned {
            let before = self.read_remaps();
            for index in 0..self.remaps.len() {
                if !before.contains(&self.remaps[index]) {
                    self.post_remap(index);
                }
            }
        }
        for index in 0..self.values.len() {
            let shown = &self.values[index];
            if shown.value.changes() != shown.posted {
                self.post_value(index);
            }
        }
        let presets = self.presets.changes();
        if std::mem::replace(&mut self.presets_seen, presets) != presets
            && let Some(state) = self.presets.state()
        {
            self.post(&NativeMessage::Presets { state });
        }
        for Answered { session, message } in answered {
            if session == self.session {
                self.post(&message);
            }
        }
    }

    /// Posts an event to the page, which is something that happened and has
    /// no current value to hold.
    ///
    /// The payload crosses as the JSON text that serde writes for its type,
    /// written once, as a bound value does. So an `f32` reaches the page as
    /// its own shortest text, a non-finite float as `null`, and a struct's
    /// fields in the order that it declares them. A map's keys come in the
    /// order that it iterates them, so a `HashMap`'s order can change from
    /// one event to the next, as [`BoundValues`] says.
    ///
    /// Nothing is posted while no page session is live, since no page is
    /// listening. The payload is written all the same, so one that serde
    /// can't write fails whether or not a page listens.
    ///
    /// Thread: UI.
    ///
    /// # Errors
    ///
    /// [`EncodeError`] when serde can't write `payload` as JSON, with serde's
    /// reason, and nothing is posted. Whether it can write a value can depend
    /// on the data, because a map keyed by pairs of numbers writes when it is
    /// empty and fails once it holds an entry.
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
    /// native.event("learned", serde_json::json!({ "controller": 74 }))?;
    /// assert!(native.outbox_mut().is_empty(), "no page yet");
    ///
    /// native.receive(r#"{"type":"ready","protocol":9}"#);
    /// native.event("learned", serde_json::json!({ "controller": 74 }))?;
    /// assert_eq!(
    ///     native.outbox_mut().last().map(String::as_str),
    ///     Some(r#"{"type":"event","name":"learned","payload":{"controller":74}}"#),
    /// );
    ///
    /// // An `f32` keeps its own shortest text.
    /// native.event("level", -23.4_f32)?;
    /// assert_eq!(
    ///     native.outbox_mut().last().map(String::as_str),
    ///     Some(r#"{"type":"event","name":"level","payload":-23.4}"#),
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn event(&mut self, name: &str, payload: impl Serialize) -> Result<(), EncodeError> {
        let payload = serde_json::value::to_raw_value(&payload).map_err(EncodeError)?;
        if self.live() {
            self.post(&NativeMessage::Event {
                name: name.to_owned(),
                payload,
            });
        }
        Ok(())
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
    /// native.receive(r#"{"type":"ready","protocol":9}"#);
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
        self.learned = self.learning.changes();
        self.read_remaps();
        self.presets.refresh();
        self.presets_seen = self.presets.changes();
        let presets = self.presets.state();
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
            remaps: self.remaps.clone(),
            presets,
        });
    }

    /// Runs the page's request `message` about a preset, and answers it at
    /// the next tick.
    fn request_preset(&mut self, message: PageMessage) {
        let (call, result) = match message {
            PageMessage::LoadPreset { call, preset } => (call, self.presets.load(&preset)),
            PageMessage::SavePreset { call, name } => (call, self.presets.save(&name)),
            PageMessage::RenamePreset { call, name, to } => (call, self.presets.rename(&name, &to)),
            PageMessage::DeletePreset { call, name } => (call, self.presets.delete(&name)),
            _ => return,
        };
        self.reply(call, result);
    }

    /// Answers the page's preset request `call` with `result` at the next
    /// tick, after the presets' new state, as a command's answer is posted.
    fn reply(&mut self, call: u32, result: Result<(), PresetFailure>) {
        let result = match result {
            Ok(()) => CallResult::Ok {
                value: RawValue::NULL.to_owned(),
            },
            Err(PresetFailure { reason, message }) => CallResult::Err {
                message,
                reason: Some(reason),
            },
        };
        let reply = NativeMessage::Reply { call, result };
        queue(&Rc::downgrade(&self.outgoing), self.session, reply);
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

    /// Runs `message`, which the page sent about the learn of the parameter
    /// that `key` names, and answers with the parameter's state, changed or
    /// not.
    fn teach_param(&mut self, key: &str, message: impl FnOnce(&mut dyn Learning, ParamId)) {
        if let Some(index) = self.listed(key) {
            message(&mut *self.learning, self.params[index].id);
            self.answer(index);
        }
    }

    /// Runs `message`, which the page sent about the remap `remap`, and
    /// answers with the remap's state, changed or not. Another remap that it
    /// changed is posted at the next tick, as `learning` counts the change.
    fn teach_remap(&mut self, remap: &str, message: impl FnOnce(&mut dyn Learning)) {
        let Some(index) = self.remaps.iter().position(|state| state.remap == remap) else {
            self.refusals.unknown_remaps += 1;
            return;
        };
        message(&mut *self.learning);
        let mut states = self.learning.remaps().into_iter().flatten();
        if let Some(state) = states.find(|state| state.remap == remap) {
            self.remaps[index] = state;
        }
        self.post_remap(index);
    }

    /// Reads the remaps' states again, and returns those last posted. Where
    /// learn can't be read, they stay as they were, and the next tick reads
    /// them again.
    fn read_remaps(&mut self) -> Vec<RemapState> {
        match self.learning.remaps() {
            Some(states) => std::mem::replace(&mut self.remaps, states),
            None => {
                self.unread = true;
                self.remaps.clone()
            }
        }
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

    /// Stores what the page wrote to the value `key` names, when the page may
    /// write it and it decodes, and answers with the value's state; a key
    /// nothing was bound under is dropped unanswered. Each refusal is counted.
    fn set_value(&mut self, key: &str, value: Json) {
        let Some(&index) = self.value_keys.get(key) else {
            self.refusals.unknown_values += 1;
            return;
        };
        match self.values[index].value.write(value) {
            Ok(()) => {}
            Err(Unwritten::ReadOnly) => self.refusals.read_only_values += 1,
            Err(Unwritten::Mistyped) => self.refusals.mistyped_values += 1,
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

    fn post_remap(&mut self, index: usize) {
        let state = self.remaps[index].clone();
        self.post(&NativeMessage::Remap { state });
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

    /// Returns the listed parameter's state now, as the page shows it, and
    /// keeps its learn as the one posted. Where learn can't be read, the
    /// state keeps the learn last posted, and the next tick reads it again.
    fn state(&mut self, index: usize) -> ParamState {
        let listed = &mut self.params[index];
        match self.learning.read(listed.id) {
            Some(learn) => listed.learn = learn,
            None => self.unread = true,
        }
        let (id, value) = (listed.id, listed.watch.value());
        let LearnReading {
            state: learn,
            controller,
        } = listed.learn.clone();
        let decl = self.decl(id);
        ParamState {
            param: decl.key.to_owned(),
            normalized: Position::clamped(decl.kind.normalize(value)),
            text: text(decl, value),
            learn,
            controller,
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
