//! The calls that wait for the plugin's tick, [`CallQueue`], which an
//! editor's parts share with the engine, the [`Reply`] that answers each, and
//! [`run_calls`], which the engine's tick runs them with.
#![cfg_attr(
    not(hapto_editor),
    expect(
        dead_code,
        reason = "only an exporter that shows an editor runs the calls"
    )
)]

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::task::{Context, Poll};

use serde_json::Value as Json;
use serde_json::value::RawValue;

use super::channel::Opened;
#[cfg(hapto_editor)]
use super::private::{self, Begun};
use super::private::{Encoded, Task};
#[cfg(hapto_editor)]
use crate::Plugin;
#[cfg(hapto_editor)]
use crate::engine::Clear;
#[cfg(hapto_editor)]
use crate::faults::{Fault, Faults};
#[cfg(hapto_editor)]
use crate::handle::run_posted;
use crate::mailbox::Mailbox;
#[cfg(hapto_editor)]
use crate::mailbox::Returned;

/// What a page's call of a command is answered through: the command's
/// result, and the messages of the channels that the call's arguments name.
/// An editor hands one to [`EditorParts::call`](crate::EditorParts::call).
///
/// A closure that takes the result is one, for an editor whose page passes no
/// channels.
///
/// The result's value and each message come as the JSON text that serde
/// wrote for the command's types, which the editor hands to its page as it
/// is. So an `f32` reaches the page as its own shortest text, as it does from
/// a bound value, and nothing builds a `serde_json::Value` on the way.
///
/// # Examples
///
/// An editor's reply that keeps what reaches it, and a call through it:
///
/// ```
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use hapto_host::EditorParts;
/// use hapto_host::ipc::Reply;
/// use serde_json::json;
/// use serde_json::value::RawValue;
///
/// /// What reached a call's reply, as the JSON text that the page gets.
/// #[derive(Debug, Default)]
/// struct Kept {
///     result: Option<Result<Box<RawValue>, String>>,
///     messages: Vec<(u32, Box<RawValue>)>,
/// }
///
/// /// The reply that the editor hands over, which shares what it keeps.
/// struct Keeping(Rc<RefCell<Kept>>);
///
/// impl Reply for Keeping {
///     fn result(&mut self, result: Result<Box<RawValue>, String>) {
///         self.0.borrow_mut().result = Some(result);
///     }
///
///     fn message(&mut self, channel: u32, message: Box<RawValue>) -> bool {
///         self.0.borrow_mut().messages.push((channel, message));
///         true
///     }
/// }
///
/// /// Calls `load`, whose progress goes through the page's channel 7.
/// fn load(parts: &EditorParts) -> Rc<RefCell<Kept>> {
///     let kept = Rc::new(RefCell::new(Kept::default()));
///     let args = json!({ "progress": "__CHANNEL__:7" });
///     parts.call("load", args, Keeping(Rc::clone(&kept)));
///     kept
/// }
/// ```
pub trait Reply: 'static {
    /// Takes the command's result, once, which is its value as JSON text or
    /// the text of what went wrong, which the page's call rejects with.
    fn result(&mut self, result: Result<Box<RawValue>, String>);

    /// Takes a message, as JSON text, that the command sent through the
    /// channel that the page numbered `channel`, and returns whether the page
    /// can still take the channel's messages. One that returns `false`
    /// closes the channel, so the command's later sends fail. Messages may
    /// come before the result and after it. The default takes none, and
    /// returns `false`.
    fn message(&mut self, channel: u32, message: Box<RawValue>) -> bool {
        let _ = (channel, message);
        false
    }

    /// Takes the end of the channel that the page numbered `channel`, once
    /// every clone of it on the native side is dropped. The default does
    /// nothing.
    fn end(&mut self, channel: u32) {
        let _ = channel;
    }
}

impl<F: FnMut(Result<Box<RawValue>, String>) + 'static> Reply for F {
    fn result(&mut self, result: Result<Box<RawValue>, String>) {
        self(result);
    }
}

/// A call's reply, which its result and its channels share.
pub(crate) type Shared = Rc<RefCell<dyn Reply>>;

/// One call waiting for the plugin's tick.
struct Waiting {
    command: String,
    args: Json,
    reply: Shared,
}

/// An async command that runs on the runtime, until its result returns.
struct Started {
    command: String,
    reply: Shared,
}

/// Where a channel's messages go: the reply of the call that opened it, and
/// the page's number for it.
struct Route {
    reply: Shared,
    page: u32,
    /// The channel's end, which is closed when the page is gone.
    opened: Weak<Opened>,
}

/// The calls that an instance's editors made, until the plugin's next tick
/// runs them, and the async commands and the channels that they started,
/// until the tick delivers what those send back.
pub(crate) struct CallQueue {
    waiting: RefCell<VecDeque<Waiting>>,
    /// Set while the engine runs the calls and the closures.
    running: Cell<bool>,
    /// The instance's mailbox, through which the async commands and the
    /// channels send back.
    mailbox: Arc<Mailbox>,
    /// The async commands that run, by number.
    started: RefCell<HashMap<u64, Started>>,
    /// The channels that the native side holds, by number.
    channels: RefCell<HashMap<u64, Route>>,
}

impl CallQueue {
    /// Returns an empty queue for the instance whose mailbox is `mailbox`.
    pub(crate) fn new(mailbox: Arc<Mailbox>) -> CallQueue {
        CallQueue {
            waiting: RefCell::default(),
            running: Cell::new(false),
            mailbox,
            started: RefCell::default(),
            channels: RefCell::default(),
        }
    }

    /// Queues a call of `command` with `args`, which `reply` answers.
    pub(crate) fn push(&self, command: &str, args: Json, reply: Shared) {
        self.waiting.borrow_mut().push_back(Waiting {
            command: command.to_owned(),
            args,
            reply,
        });
    }

    /// Whether the engine is running a command, or a closure that the
    /// plugin's handles sent, now.
    pub(crate) fn running(&self) -> bool {
        self.running.get()
    }

    /// Starts the call `waiting` on `plugin`. A plain command runs and its
    /// reply takes its result, after the messages that it sent, and an async
    /// one goes to the runtime. A panic is a [`Fault::CommandPanic`] in
    /// `faults`, and fails the call.
    #[cfg(hapto_editor)]
    fn start<P: Plugin>(&self, plugin: &mut P, waiting: Waiting, faults: &Faults) {
        let Waiting {
            command,
            args,
            reply,
        } = waiting;
        let mut cx = private::Context::new(&self.mailbox);
        let begun = panic::catch_unwind(AssertUnwindSafe(|| {
            P::COMMANDS.begin(plugin, &command, args, &mut cx)
        }));
        // Each channel's route goes in before the tick hands out the
        // channel's first message.
        for opening in cx.into_opened() {
            let route = Route {
                reply: Rc::clone(&reply),
                page: opening.page,
                opened: opening.opened,
            };
            self.channels.borrow_mut().insert(opening.number, route);
        }
        let result = match begun {
            Ok(Begun::Running(task)) => return self.spawn(command, reply, task),
            Ok(Begun::Done(result)) => result,
            Err(_) => panicked(&command, faults),
        };
        self.deliver(faults);
        reply.borrow_mut().result(result);
    }

    /// Runs `task`, the future of the async command `command`, on the
    /// runtime, and keeps `reply` for its result. Once the instance has
    /// ended, as when a host releases it from inside a command's dialog, the
    /// task is dropped unrun.
    #[cfg(hapto_editor)]
    fn spawn(&self, command: String, reply: Shared, task: Task) {
        if self.mailbox.is_closed() {
            return;
        }
        let call = self.mailbox.number();
        self.started
            .borrow_mut()
            .insert(call, Started { command, reply });
        let mailbox = Arc::clone(&self.mailbox);
        let running = crate::async_runtime::runtime().spawn(async move {
            let result = Caught(task).await;
            // Once the instance has ended, there is no page to tell.
            let _ = mailbox.send_back(Returned::Finished { call, result });
        });
        self.mailbox.track(call, running.abort_handle());
    }

    /// Hands each reply what its async command and its channels sent back
    /// since the last tick, in the order they sent it. A panic of an async
    /// command is a [`Fault::CommandPanic`] in `faults`, and fails its call.
    #[cfg(hapto_editor)]
    fn deliver(&self, faults: &Faults) {
        for returned in self.mailbox.take_returned() {
            match returned {
                Returned::Finished { call, result } => {
                    self.mailbox.untrack(call);
                    let started = self.started.borrow_mut().remove(&call);
                    if let Some(Started { command, reply }) = started {
                        let result = result.unwrap_or_else(|| panicked(&command, faults));
                        reply.borrow_mut().result(result);
                    }
                }
                Returned::Message { channel, message } => self.route(channel, message),
                Returned::End { channel } => {
                    let route = self.channels.borrow_mut().remove(&channel);
                    if let Some(Route { reply, page, .. }) = route {
                        reply.borrow_mut().end(page);
                    }
                }
            }
        }
    }

    /// Hands `message` to the reply of the call that opened the channel
    /// numbered `channel`. When the page can no longer take it, the channel
    /// closes.
    #[cfg(hapto_editor)]
    fn route(&self, channel: u64, message: Box<RawValue>) {
        let route = self
            .channels
            .borrow()
            .get(&channel)
            .map(|route| (Rc::clone(&route.reply), route.page));
        let Some((reply, page)) = route else {
            return;
        };
        if reply.borrow_mut().message(page, message) {
            return;
        }
        let route = self.channels.borrow_mut().remove(&channel);
        if let Some(opened) = route.and_then(|route| route.opened.upgrade()) {
            opened.close();
        }
    }
}

impl std::fmt::Debug for CallQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let waiting: Vec<String> = self
            .waiting
            .try_borrow()
            .map(|waiting| waiting.iter().map(|call| call.command.clone()).collect())
            .unwrap_or_default();
        f.debug_struct("CallQueue")
            .field("waiting", &waiting)
            .field("running", &self.running.get())
            .field("mailbox", &self.mailbox)
            .finish_non_exhaustive()
    }
}

/// Records the panic of the command `command` as a fault in `faults`, and
/// returns the error that its call fails with.
#[cfg(hapto_editor)]
fn panicked(command: &str, faults: &Faults) -> Encoded {
    faults.record(Fault::CommandPanic);
    Err(format!("the command {command:?} panicked"))
}

/// Hands each reply what returned since the last tick, runs the calls that
/// wait in `queue` with `plugin`, in order, and then runs the closures that
/// the plugin's handles sent. A call made while they run waits for the next
/// tick. A panic in a command fails its call and counts as a
/// [`Fault::CommandPanic`] in `faults`, a panic in a closure that nothing
/// awaits counts as a [`Fault::PostedPanic`], and the rest still run.
#[cfg(hapto_editor)]
pub(crate) fn run_calls<P: Plugin>(queue: &CallQueue, plugin: &mut P, faults: &Faults) {
    queue.running.set(true);
    let _running = Clear(&queue.running);
    queue.deliver(faults);
    for waiting in queue.waiting.take() {
        queue.start(plugin, waiting, faults);
    }
    // The closures run with the flag set too, because one may show a dialog,
    // as a command may.
    run_posted(&queue.mailbox, plugin, |_| {
        faults.record(Fault::PostedPanic);
    });
}

/// An async command's future, which turns a panic into `None`, so that the
/// call is answered with an error rather than never.
struct Caught(Task);

impl Future for Caught {
    type Output = Option<Encoded>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match panic::catch_unwind(AssertUnwindSafe(|| self.0.as_mut().poll(cx))) {
            Ok(Poll::Ready(result)) => Poll::Ready(Some(result)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(_) => Poll::Ready(None),
        }
    }
}
