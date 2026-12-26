//! The [`Mailbox`] of a plugin's instance: what other threads send to its
//! main thread. The closures that a [`PluginHandle`](crate::PluginHandle)
//! sends wait in it for the plugin's tick, and so do the results of the async
//! commands and the messages of their channels, which the tick hands to the
//! editor that made each call. It also keeps the plugin's
//! [handoffs](crate::Handoff), whose replaced values the tick frees.

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::Waker;

use hapto_params::audio_thread;
use serde_json::value::RawValue;
use tokio::task::AbortHandle;

use crate::Ended;
use crate::commands::private::Encoded;
use crate::handoff::Handoffs;

/// The payload of a panic, as `catch_unwind` returns it.
pub(crate) type Panic = Box<dyn Any + Send>;

/// A closure sent to the plugin's tick, which runs it with the plugin. It
/// returns the panic of the code it ran, or of the drop of its result, when
/// nothing waits to take it.
pub(crate) type Step = Box<dyn FnOnce(&mut dyn Any) -> Option<Panic> + Send>;

/// What goes back to the plugin's main thread from an async command or a
/// channel.
#[cfg_attr(
    not(hapto_editor),
    expect(
        dead_code,
        reason = "only an exporter that shows an editor takes what goes back"
    )
)]
pub(crate) enum Returned {
    /// An async command finished: its result, or `None` when it panicked.
    Finished {
        /// The call's number, which [`Mailbox::number`] gave it.
        call: u64,
        result: Option<Encoded>,
    },
    /// A message through a channel, as JSON text.
    Message {
        channel: u64,
        message: Box<RawValue>,
    },
    /// The last clone of a channel was dropped.
    End { channel: u64 },
}

/// The mailbox of one instance, which its parts, its handles, its channels,
/// its editors' parts and its engine share.
pub(crate) struct Mailbox {
    /// The plugin's type, which each handle of the mailbox must name.
    plugin: TypeId,
    /// The plugin type's name, for the message of a handle of another type.
    name: &'static str,
    /// The closures sent to the plugin's tick.
    steps: Closable<Step>,
    /// What the async commands and the channels send back.
    returned: Closable<Returned>,
    /// The async commands that run, by number, which are aborted when the
    /// instance ends. `None` once it has ended.
    tasks: Mutex<Option<HashMap<u64, AbortHandle>>>,
    /// The number of the next async command or channel.
    next: AtomicU64,
    /// The waker of a test's call that waits for what the mailbox brings,
    /// which each closure and each return wakes.
    waiter: Mutex<Option<Waker>>,
    /// The plugin's handoffs, whose replaced values the tick frees.
    handoffs: Handoffs,
}

impl Mailbox {
    /// Returns an empty mailbox for an instance of `P`.
    pub(crate) fn new<P: 'static>() -> Mailbox {
        Mailbox {
            plugin: TypeId::of::<P>(),
            name: type_name::<P>(),
            steps: Closable::default(),
            returned: Closable::default(),
            tasks: Mutex::new(Some(HashMap::new())),
            next: AtomicU64::new(0),
            waiter: Mutex::new(None),
            handoffs: Handoffs::default(),
        }
    }

    /// Checks that the mailbox was made for an instance of `P`.
    ///
    /// # Panics
    ///
    /// When it was made for another plugin, with a message that names both.
    pub(crate) fn check<P: 'static>(&self) {
        assert!(
            self.plugin == TypeId::of::<P>(),
            "the parts were made for a `{}`, so they can't serve a `{}`",
            self.name,
            type_name::<P>(),
        );
    }

    /// Queues `step` for the plugin's next tick.
    ///
    /// # Errors
    ///
    /// [`Ended`], once the instance has ended, and `step` is dropped.
    pub(crate) fn post(&self, step: Step) -> Result<(), Ended> {
        self.steps.push(step)?;
        self.wake();
        Ok(())
    }

    /// Queues `returned` for the plugin's next tick.
    ///
    /// # Errors
    ///
    /// [`Ended`], once the instance has ended.
    pub(crate) fn send_back(&self, returned: Returned) -> Result<(), Ended> {
        self.returned.push(returned)?;
        self.wake();
        Ok(())
    }

    /// Takes the closures that wait, in the order they were sent.
    pub(crate) fn take_steps(&self) -> Vec<Step> {
        self.steps.take()
    }

    /// Takes what the async commands and the channels sent back, in order.
    pub(crate) fn take_returned(&self) -> Vec<Returned> {
        self.returned.take()
    }

    /// Returns the plugin's handoffs.
    pub(crate) fn handoffs(&self) -> &Handoffs {
        &self.handoffs
    }

    /// Returns a number that no other async command or channel of the
    /// instance has.
    pub(crate) fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Keeps `task`, the async command numbered `call`, so that the end of
    /// the instance aborts it. Once the instance has ended, it aborts it at
    /// once.
    #[cfg(hapto_editor)]
    pub(crate) fn track(&self, call: u64, task: AbortHandle) {
        match lock(&self.tasks).as_mut() {
            Some(tasks) => {
                tasks.insert(call, task);
            }
            None => task.abort(),
        }
    }

    /// Forgets the async command numbered `call`, which has finished.
    #[cfg(hapto_editor)]
    pub(crate) fn untrack(&self, call: u64) {
        if let Some(tasks) = lock(&self.tasks).as_mut() {
            tasks.remove(&call);
        }
    }

    /// Whether the instance has ended, which closed the mailbox.
    pub(crate) fn is_closed(&self) -> bool {
        self.steps.is_closed()
    }

    /// Wakes `waker` whenever a closure or a return arrives, until the
    /// returned guard drops and puts back the waker that it replaced.
    pub(crate) fn wake_on_arrival(&self, waker: Waker) -> WakeOnArrival<'_> {
        let replaced = lock(&self.waiter).replace(waker);
        WakeOnArrival {
            mailbox: self,
            replaced,
        }
    }

    /// Closes the mailbox as the instance ends and returns the closures that
    /// wait. Each `with` that awaits one returns [`Ended`] once the caller
    /// drops it. What waits to go back is dropped, the async commands that
    /// run are aborted at their next `.await`, and nothing more is taken.
    ///
    /// Both lists are closed and every command aborted before anything drops,
    /// and the close runs none of the plugin's code. The caller drops each
    /// closure in a guard of its own, because a drop that panics while
    /// another drop's panic unwinds aborts the process.
    ///
    /// The close makes no check for the audio thread, which [`lock`] does, so
    /// a release closes the mailbox on whatever thread the host runs it.
    #[must_use = "the closures must drop one at a time, each in a guard"]
    pub(crate) fn close(&self) -> Vec<Step> {
        let steps = self.steps.close();
        let returned = self.returned.close();
        let tasks = lock_on_any_thread(&self.tasks).take();
        for task in tasks.into_iter().flat_map(HashMap::into_values) {
            task.abort();
        }
        drop(returned);
        steps
    }

    /// Wakes the test's call that waits, if one does.
    fn wake(&self) {
        if let Some(waker) = lock(&self.waiter).as_ref() {
            waker.wake_by_ref();
        }
    }
}

impl fmt::Debug for Mailbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mailbox")
            .field("plugin", &self.name)
            .field("steps", &self.steps.len())
            .field("returned", &self.returned.len())
            .finish_non_exhaustive()
    }
}

/// Puts back the waker that a test's call replaced when it drops, so a call
/// made inside another wakes the outer one again once it returns.
pub(crate) struct WakeOnArrival<'a> {
    mailbox: &'a Mailbox,
    replaced: Option<Waker>,
}

impl Drop for WakeOnArrival<'_> {
    fn drop(&mut self) {
        *lock(&self.mailbox.waiter) = self.replaced.take();
    }
}

/// A list that any thread pushes to until it is closed.
struct Closable<T> {
    list: Mutex<List<T>>,
}

/// What a [`Closable`] holds.
struct List<T> {
    items: Vec<T>,
    closed: bool,
}

impl<T> Default for Closable<T> {
    fn default() -> Self {
        Closable {
            list: Mutex::new(List {
                items: Vec::new(),
                closed: false,
            }),
        }
    }
}

impl<T> Closable<T> {
    /// Adds `item` at the end.
    ///
    /// # Errors
    ///
    /// [`Ended`], once the list is closed. `item` is then dropped after the
    /// lock is released, because a parameter drops after the locals.
    fn push(&self, item: T) -> Result<(), Ended> {
        let mut list = lock(&self.list);
        if list.closed {
            return Err(Ended);
        }
        list.items.push(item);
        Ok(())
    }

    /// Takes the items, in the order they were pushed.
    fn take(&self) -> Vec<T> {
        std::mem::take(&mut lock(&self.list).items)
    }

    /// Closes the list and returns what it held, for the caller to drop
    /// outside the lock.
    fn close(&self) -> Vec<T> {
        let mut list = lock_on_any_thread(&self.list);
        list.closed = true;
        std::mem::take(&mut list.items)
    }

    /// Returns how many items wait.
    fn len(&self) -> usize {
        lock(&self.list).items.len()
    }

    /// Whether the list is closed.
    fn is_closed(&self) -> bool {
        lock(&self.list).closed
    }
}

/// Locks `mutex`. Nothing panics while one of the mailbox's locks is held, so
/// a poisoned lock still holds whole data.
///
/// # Panics
///
/// In a debug build, on the audio thread, which must not wait on a lock. A
/// handle's sends and its `Debug` lock here, and so do a channel's sends of a
/// message that encodes, its `is_closed` until its page is gone, and its last
/// clone's drop.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    audio_thread::assert_not_here("a PluginHandle or Channel call");
    lock_on_any_thread(mutex)
}

/// Locks `mutex` with no check for the audio thread. Only the close locks
/// here: a host that releases an instance on its audio thread is at fault
/// already, and the instance must still end whole.
fn lock_on_any_thread<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
