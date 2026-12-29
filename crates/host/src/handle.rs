//! [`PluginHandle`], through which an async command and any thread run code
//! with the plugin at its next tick, and [`run_posted`], which the tick runs
//! that code with.

use std::any::Any;
use std::fmt;
use std::future::Future;
use std::marker::PhantomData;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use tokio::sync::oneshot;

use crate::Parts;
use crate::mailbox::{Mailbox, Panic, Step};

/// Runs each closure that waits in `mailbox` with `plugin`, in the order they
/// were sent, and returns how many ran. It hands `panicked` the panic of each
/// one that panicked with nothing waiting for its result, or whose result
/// panicked as it dropped. A closure that is sent while they run waits for the
/// next call.
///
/// Once the instance has ended, as when a host releases it from inside a
/// closure's dialog, the rest are dropped unrun. Each drops in a guard of its
/// own, which hands `panicked` a panic in the drop of what the closure
/// captured, because a drop that panics while another drop's panic unwinds
/// aborts the process. A test's `panicked` raises the panic, and the rest then
/// drop unrun in guards of their own too.
pub(crate) fn run_posted<P: 'static>(
    mailbox: &Mailbox,
    plugin: &mut P,
    mut panicked: impl FnMut(Panic),
) -> usize {
    let mut ran = 0;
    let mut steps = Steps(mailbox.take_steps().into_iter());
    for step in steps.0.by_ref() {
        let panic = if mailbox.is_closed() {
            drop_caught(step)
        } else {
            ran += 1;
            step(plugin)
        };
        if let Some(panic) = panic {
            panicked(panic);
        }
    }
    ran
}

/// The closures that [`run_posted`] took and hasn't run yet, each of which
/// drops in a guard of its own.
struct Steps(std::vec::IntoIter<Step>);

impl Drop for Steps {
    fn drop(&mut self) {
        for step in self.0.by_ref() {
            // A panic already unwinds, or nothing is left, so this one has
            // nobody to go to.
            let _ = drop_caught(step);
        }
    }
}

/// Drops `value` and returns the panic of its drop, if it panicked.
fn drop_caught(value: impl Sized) -> Option<Panic> {
    panic::catch_unwind(AssertUnwindSafe(|| drop(value))).err()
}

/// A handle to a plugin's instance that any thread may keep. It runs
/// closures with the plugin at the plugin's next tick, on the plugin's main
/// thread, as Tauri's `AppHandle` runs them on an app's main thread.
///
/// A command takes one as a parameter, which Hapto passes in by its type, as
/// Tauri passes a command its `AppHandle`. An async command takes one in
/// place of `self`, and a plain one may take one to hand to work that
/// outlives it. A thread of the plugin's own, such as one that watches a
/// folder, keeps one from the plugin's parts ([`PluginHandle::of`]).
/// [`with`](Self::with) runs a closure and returns its result to the code
/// that awaits it, and [`post`](Self::post) runs one with nothing to wait
/// for. The tick runs them after the page's calls and before
/// [`Plugin::idle`](crate::Plugin::idle), in the order they were sent, and
/// [`EditorParts::in_command`](crate::EditorParts::in_command) returns `true`
/// while one runs, as it does while a command runs. It doesn't suit the audio
/// thread, because a send allocates and takes a lock.
///
/// Once the instance ends, the closures still waiting never run, and the
/// handle sends nothing more, so each call returns [`Ended`]. A thread of the
/// plugin's own learns of the end only through a send that fails, so the
/// plugin stops its threads and joins them when it drops, as it would
/// without a handle.
///
/// # Examples
///
/// A thread of the plugin's own that counts at the plugin's tick, as one that
/// watches a folder would reload it, and a test that runs the tick:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Driver, Plugin, PluginHandle};
///
/// struct Watcher {
///     changes: u32,
/// }
///
/// impl Plugin for Watcher {
///     // ...
/// #   rest_of_plugin!(Watcher { changes: 0 });
/// }
///
/// let (params, parts) = Parts::for_plugin::<Watcher>()?;
/// let driver = Driver::of(&parts);
/// // A plugin's `new` would make it from the parts it is given.
/// let handle = PluginHandle::<Watcher>::of(&parts);
/// let mut watcher = Watcher::new(params, parts);
///
/// let watching = std::thread::spawn(move || {
///     handle.post(|watcher| watcher.changes += 1)
/// });
/// watching.join().expect("the thread ends")?;
/// driver.run_posted(&mut watcher);
/// assert_eq!(watcher.changes, 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PluginHandle<P: 'static> {
    mailbox: Arc<Mailbox>,
    /// Sends closures that take a `P`, so the handle is `Send` and `Sync`
    /// whatever `P` is.
    plugin: PhantomData<fn(&mut P)>,
}

impl<P: 'static> PluginHandle<P> {
    /// Returns the handle of the instance whose parts are `parts`.
    ///
    /// # Panics
    ///
    /// When `P` isn't the plugin that the parts were made for.
    pub fn of(parts: &Parts) -> PluginHandle<P> {
        PluginHandle::new(Arc::clone(parts.mailbox()))
    }

    /// Returns the handle that sends to `mailbox`.
    ///
    /// # Panics
    ///
    /// When `mailbox` was made for a plugin other than `P`.
    pub(crate) fn new(mailbox: Arc<Mailbox>) -> PluginHandle<P> {
        mailbox.check::<P>();
        PluginHandle {
            mailbox,
            plugin: PhantomData,
        }
    }

    /// Runs `f` with the plugin at its next tick, and returns `f`'s result
    /// to the code that awaits it.
    ///
    /// The closure is sent at once, so it runs even when the result is
    /// dropped unawaited. A panic in it reaches the code that awaits, as if
    /// that code had called it. A panic that nothing awaits is a fault of the
    /// instance, as in [`post`](Self::post).
    ///
    /// # Errors
    ///
    /// [`Ended`], when the instance ended before the tick ran it.
    ///
    /// # Examples
    ///
    /// An async command that keeps what it made at the plugin's next tick:
    ///
    /// ```
    #[doc = include_str!("../doc/commands.rs")]
    /// use hapto_host::{Commands, Driver, Plugin, PluginHandle};
    ///
    /// struct Sampler {
    ///     kept: Vec<String>,
    /// }
    ///
    /// #[hapto_host::commands]
    /// impl Sampler {
    ///     /// Keeps the sample named `name`, and returns how many are kept.
    ///     async fn keep(plugin: PluginHandle<Self>, name: String) -> Result<usize, String> {
    ///         let count = plugin
    ///             .with(move |sampler| {
    ///                 sampler.kept.push(name);
    ///                 sampler.kept.len()
    ///             })
    ///             .await?;
    ///         Ok(count)
    ///     }
    /// }
    ///
    /// impl Plugin for Sampler {
    ///     const COMMANDS: Commands<Self> = Commands::methods();
    ///     // ...
    /// #   rest_of_plugin!(Sampler { kept: Vec::new() });
    /// }
    ///
    /// let (params, parts) = Parts::for_plugin::<Sampler>()?;
    /// let driver = Driver::of(&parts);
    /// let mut sampler = Sampler::new(params, parts);
    /// let kick = serde_json::json!({ "name": "kick" });
    /// assert_eq!(driver.call(&mut sampler, "keep", kick), Ok(1.into()));
    /// assert_eq!(sampler.kept, ["kick"]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[doc(alias = "run_on_main_thread")]
    pub fn with<R, F>(&self, f: F) -> impl Future<Output = Result<R, Ended>> + Send + 'static
    where
        R: Send + 'static,
        F: FnOnce(&mut P) -> R + Send + 'static,
    {
        let (sender, receiver) = oneshot::channel::<std::thread::Result<R>>();
        let sent = self.mailbox.post(Box::new(move |plugin: &mut dyn Any| {
            let outcome = panic::catch_unwind(AssertUnwindSafe(|| f(downcast(plugin))));
            match sender.send(outcome) {
                Ok(()) => None,
                // Nothing awaits the result, so the panic is the tick's, as
                // is one in the drop of a result.
                Err(Err(panic)) => Some(panic),
                Err(Ok(result)) => drop_caught(result),
            }
        }));
        async move {
            sent?;
            match receiver.await {
                Ok(Ok(value)) => Ok(value),
                Ok(Err(panic)) => panic::resume_unwind(panic),
                // The instance ended, and the closure was dropped unrun.
                Err(_) => Err(Ended),
            }
        }
    }

    /// Runs `f` with the plugin at its next tick, with nothing to wait for,
    /// as a thread that watches a folder sends a reload. A panic in it is a
    /// fault of the instance, as a panic in a command is.
    ///
    /// # Errors
    ///
    /// [`Ended`], once the instance has ended, and `f` never runs.
    #[doc(alias = "run_on_main_thread")]
    pub fn post<F>(&self, f: F) -> Result<(), Ended>
    where
        F: FnOnce(&mut P) + Send + 'static,
    {
        self.mailbox.post(Box::new(move |plugin: &mut dyn Any| {
            panic::catch_unwind(AssertUnwindSafe(|| f(downcast(plugin)))).err()
        }))
    }
}

/// Returns `plugin` as the `P` that a handle's mailbox was made for, which
/// [`PluginHandle::new`] checked.
fn downcast<P: 'static>(plugin: &mut dyn Any) -> &mut P {
    plugin
        .downcast_mut()
        .expect("a handle's mailbox runs its closures with its own plugin")
}

impl<P: 'static> Clone for PluginHandle<P> {
    fn clone(&self) -> Self {
        PluginHandle {
            mailbox: Arc::clone(&self.mailbox),
            plugin: PhantomData,
        }
    }
}

impl<P: 'static> fmt::Debug for PluginHandle<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginHandle")
            .field("mailbox", &self.mailbox)
            .finish()
    }
}

/// Why a [`PluginHandle`] sent nothing. The plugin's instance has ended, as
/// when the host removed it. Its text converts into a `String`, so `?` passes
/// it on from a command that returns `Result<T, String>`.
///
/// # Examples
///
/// ```
/// use hapto_host::Ended;
///
/// let text: String = Ended.into();
/// assert_eq!(text, "the plugin's instance has ended");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended;

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the plugin's instance has ended")
    }
}

impl std::error::Error for Ended {}

impl From<Ended> for String {
    fn from(error: Ended) -> String {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::panic::{self, AssertUnwindSafe};
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    #[cfg(debug_assertions)]
    use hapto_params::audio_thread;
    #[cfg(debug_assertions)]
    use hapto_testkit::contract::expect_contract_panic;

    use super::{Ended, PluginHandle, run_posted};
    #[cfg(debug_assertions)]
    use crate::ipc::Channel;
    use crate::mailbox::Mailbox;

    /// Polls `future` once, as a test that must not wait does.
    fn poll_once<T>(future: impl Future<Output = T>) -> Poll<T> {
        pin!(future).poll(&mut Context::from_waker(Waker::noop()))
    }

    /// A plugin that keeps what its closures did.
    #[derive(Debug, Default)]
    struct Counter(Vec<u32>);

    /// A handle of a new mailbox of a [`Counter`], and the mailbox.
    fn handle() -> (PluginHandle<Counter>, Arc<Mailbox>) {
        let mailbox = Arc::new(Mailbox::new::<Counter>());
        (PluginHandle::new(Arc::clone(&mailbox)), mailbox)
    }

    #[test]
    fn closures_run_in_the_order_sent_and_one_sent_while_they_run_waits() {
        let (handle, mailbox) = handle();
        let again = handle.clone();
        handle
            .post(move |counter| {
                counter.0.push(1);
                again
                    .post(|counter| counter.0.push(3))
                    .expect("the mailbox is open");
            })
            .expect("the mailbox is open");
        handle
            .post(|counter| counter.0.push(2))
            .expect("the mailbox is open");
        let mut counter = Counter::default();
        assert_eq!(run_posted(&mailbox, &mut counter, |_| {}), 2);
        assert_eq!(counter.0, [1, 2]);
        assert_eq!(run_posted(&mailbox, &mut counter, |_| {}), 1);
        assert_eq!(counter.0, [1, 2, 3]);
    }

    #[test]
    fn a_closure_still_waiting_when_the_instance_ends_never_runs() {
        let (handle, mailbox) = handle();
        let waiting = handle.with(|counter| counter.0.push(1));
        drop(mailbox.close());
        let mut counter = Counter::default();
        assert_eq!(run_posted(&mailbox, &mut counter, |_| {}), 0);
        assert_eq!(poll_once(waiting), Poll::Ready(Err(Ended)));
        let sent_after = handle.with(|counter| counter.0.push(2));
        assert_eq!(poll_once(sent_after), Poll::Ready(Err(Ended)));
        assert_eq!(handle.post(|counter| counter.0.push(3)), Err(Ended));
        assert!(counter.0.is_empty());
    }

    #[test]
    fn a_panic_with_nothing_waiting_for_it_is_the_ticks() {
        let (handle, mailbox) = handle();
        handle
            .post(|_| panic!("the posted closure breaks"))
            .expect("the mailbox is open");
        drop(handle.with(|_| panic!("the dropped closure breaks")));
        let mut panics = 0;
        run_posted(&mailbox, &mut Counter::default(), |_| panics += 1);
        assert_eq!(panics, 2);
    }

    /// Panics as it drops, as a value with a debug assertion of the plugin's
    /// own may.
    struct PanicsOnDrop;

    impl Drop for PanicsOnDrop {
        fn drop(&mut self) {
            panic!("a captured value's drop's bug");
        }
    }

    #[test]
    fn panics_as_closures_drop_after_the_end_in_the_middle_are_each_handed_over() {
        let (handle, mailbox) = handle();
        let ending = Arc::clone(&mailbox);
        handle
            .post(move |counter| {
                counter.0.push(1);
                // As a release does, while the closure's dialog is open.
                drop(ending.close());
            })
            .expect("the mailbox is open");
        for _ in 0..2 {
            let captured = PanicsOnDrop;
            handle
                .post(move |counter| {
                    let _ = &captured;
                    counter.0.push(2);
                })
                .expect("the mailbox is open");
        }
        let last = handle.with(|counter| counter.0.push(3));
        let mut counter = Counter::default();
        let mut panics = 0;
        assert_eq!(run_posted(&mailbox, &mut counter, |_| panics += 1), 1);
        assert_eq!(counter.0, [1], "the rest never run");
        assert_eq!(panics, 2, "each drop's panic, caught");
        assert_eq!(poll_once(last), Poll::Ready(Err(Ended)), "the last dropped");
    }

    #[test]
    fn a_panic_that_a_tests_driver_raises_drops_the_rest_one_at_a_time() {
        let (handle, mailbox) = handle();
        handle
            .post(|_| panic!("the posted closure breaks"))
            .expect("the mailbox is open");
        for _ in 0..2 {
            let captured = PanicsOnDrop;
            handle
                .post(move |counter| {
                    let _ = &captured;
                    counter.0.push(1);
                })
                .expect("the mailbox is open");
        }
        let mut counter = Counter::default();
        let raised = panic::catch_unwind(AssertUnwindSafe(|| {
            run_posted(&mailbox, &mut counter, |panic| panic::resume_unwind(panic));
        }))
        .expect_err("the closure's panic");
        assert_eq!(
            raised.downcast_ref::<&str>(),
            Some(&"the posted closure breaks")
        );
        assert!(counter.0.is_empty(), "the rest never run");
    }

    #[test]
    fn a_panic_as_a_result_that_nothing_awaits_drops_is_the_ticks() {
        let (handle, mailbox) = handle();
        for _ in 0..2 {
            drop(handle.with(|_| PanicsOnDrop));
        }
        handle
            .post(|counter| counter.0.push(1))
            .expect("the mailbox is open");
        let mut counter = Counter::default();
        let mut panics = 0;
        assert_eq!(run_posted(&mailbox, &mut counter, |_| panics += 1), 3);
        assert_eq!(panics, 2);
        assert_eq!(counter.0, [1], "the closure behind them still ran");
    }

    #[test]
    #[should_panic(expected = "the parts were made for a `")]
    fn a_handle_of_another_plugin_is_refused_where_it_is_made() {
        let mailbox = Arc::new(Mailbox::new::<Counter>());
        let _ = PluginHandle::<u32>::new(mailbox);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_handle_or_a_channel_is_refused_on_the_audio_thread() {
        let (handle, mailbox) = handle();
        let channel = Channel::<u32>::open(&mailbox);
        let refused = "a PluginHandle or Channel call must not run on the audio thread";
        let _audio = audio_thread::enter();
        expect_contract_panic(refused, || {
            let _ = handle.post(|counter| counter.0.push(1));
        });
        expect_contract_panic(refused, || drop(handle.with(|counter| counter.0.push(2))));
        expect_contract_panic(refused, || {
            let _ = channel.send(3);
        });
        expect_contract_panic(refused, || {
            let _ = channel.is_closed();
        });
        expect_contract_panic(refused, || drop(channel));
    }
}
