//! The runtime that runs a plugin's async commands, which the plugin's own
//! code can start work on too, as Tauri's `async_runtime` is for a Tauri
//! app.
//!
//! It is a tokio runtime with two worker threads, which starts the first time
//! an async command runs or this module is called, and which every instance
//! of the plugin in the host's process shares. Two are enough, because an
//! async command mostly waits, and blocking work goes to [`spawn_blocking`]'s
//! threads, which start as they are needed and end when they are idle. A
//! host runs many plugins in one process, and each plugin's runtime keeps its
//! workers until the process ends, so Hapto keeps their number small where
//! Tauri takes one for each core.
//!
//! Blocking work runs on at most eight threads at once, where tokio allows
//! 512, because the plugin is a guest in the host's process, beside the
//! host's own threads and every other plugin's. Work past the eighth waits in
//! a queue for a free thread, so a kit of 300 files, each decoded with its own
//! [`spawn_blocking`], loads eight files at a time on eight threads, not on
//! 300. Blocking work that waits for other blocking work stalls once eight
//! such waiters run, because they hold every thread and what they wait for
//! stays queued behind them. So the wait belongs in an async command, which
//! awaits each piece without holding a thread. The functions of `tokio::fs`
//! take threads from the same eight, so they wait behind long blocking work
//! too. tokio's `block_in_place` runs its closure at once, but it hands the
//! other tasks of the worker that calls it to another thread from the same
//! eight, so those tasks can wait behind long blocking work until the closure
//! ends.
//!
//! An async command runs on the runtime already, so its code may call tokio's
//! own functions, such as `tokio::time::sleep`, and crates built on tokio work
//! in it. A plugin that calls tokio's functions depends on `tokio` itself,
//! with the features that they need. Code that doesn't run on the runtime,
//! such as a plain command or a thread of the plugin's own, starts work on it
//! with [`spawn`] and [`spawn_blocking`], whose errors convert into a `String`.
//! The end of an instance aborts its async commands, but not the work that
//! they started here. Tauri's `block_on` is left out, because blocking the
//! host's main thread on async work freezes the host.
//!
//! The runtime's threads run the plugin's code until the process ends. So on
//! Windows and Linux the runtime's start pins a VST3 module, or a build for
//! the C interface such as the JUCE adapter's, as a VST3 module is pinned
//! once an editor has opened, and macOS unloads no plugin's module.

use std::error::Error;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;
use std::task::{Context, Poll};

use tokio::runtime::{Builder, EnterGuard, Runtime};

/// Starts `future` on the runtime, and returns at once.
///
/// # Panics
///
/// When the system refuses the runtime its threads, the first time.
///
/// # Examples
///
/// A thread of the plugin's own that starts async work:
///
/// ```
/// use std::sync::mpsc;
///
/// use hapto_host::async_runtime;
///
/// let (sender, receiver) = mpsc::channel();
/// async_runtime::spawn(async move {
///     let sum = async_runtime::spawn_blocking(|| (1..=10).sum::<u32>()).await?;
///     sender.send(sum).map_err(|error| error.to_string())
/// });
/// assert_eq!(receiver.recv()?, 55);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    JoinHandle(runtime().spawn(future))
}

/// Runs `work` on a thread of the runtime's that may block, such as one
/// that decodes a file, and returns at once. Awaiting the returned handle
/// returns what `work` returned.
///
/// # Panics
///
/// When the system refuses the runtime its threads, the first time.
///
/// # Examples
///
/// An async command that decodes a file away from the host's threads:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::async_runtime::spawn_blocking;
/// use hapto_host::{Commands, Plugin};
///
/// struct Sampler;
///
/// /// Returns the length of the file at `path`, in bytes.
/// fn decode(path: &str) -> Result<u64, String> {
///     std::fs::metadata(path).map(|meta| meta.len()).map_err(|error| error.to_string())
/// }
///
/// #[hapto_host::commands]
/// impl Sampler {
///     /// The length of the sample at `path`, in bytes.
///     async fn length(path: String) -> Result<u64, String> {
///         spawn_blocking(move || decode(&path)).await?
///     }
/// }
///
/// impl Plugin for Sampler {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Sampler);
/// }
///
/// let (params, parts) = Parts::for_plugin::<Sampler>()?;
/// let driver = hapto_host::Driver::of(&parts);
/// let mut sampler = Sampler::new(params, parts);
/// let args = serde_json::json!({ "path": "Cargo.toml" });
/// let length = driver.call(&mut sampler, "length", args)?;
/// assert!(length.as_u64().is_some_and(|bytes| bytes > 0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn spawn_blocking<F, R>(work: F) -> JoinHandle<R>
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    JoinHandle(runtime().spawn_blocking(work))
}

/// Work that [`spawn`] or [`spawn_blocking`] started. Awaiting it returns
/// the work's result, or a [`JoinError`] when the work panicked or was
/// aborted. Dropping it leaves the work running.
///
/// # Examples
///
/// Work that is aborted before it ends:
///
/// ```
/// use std::sync::mpsc;
/// use std::time::Duration;
///
/// use hapto_host::async_runtime;
///
/// let forever = async_runtime::spawn(std::future::pending::<()>());
/// forever.abort();
/// let (sender, receiver) = mpsc::channel();
/// async_runtime::spawn(async move {
///     let _ = sender.send(forever.await.is_err_and(|error| error.is_cancelled()));
/// });
/// assert_eq!(receiver.recv_timeout(Duration::from_secs(10)), Ok(true));
/// ```
pub struct JoinHandle<T>(tokio::task::JoinHandle<T>);

impl<T> JoinHandle<T> {
    /// Stops the work at its next `.await`, so awaiting the handle returns a
    /// [`JoinError`]. Blocking work that has started runs to its end.
    pub fn abort(&self) {
        self.0.abort();
    }
}

impl<T> Future for JoinHandle<T> {
    type Output = Result<T, JoinError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0).poll(cx).map_err(JoinError::from)
    }
}

impl<T> fmt::Debug for JoinHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinHandle")
            .field("finished", &self.0.is_finished())
            .finish()
    }
}

/// Why work that [`spawn`] or [`spawn_blocking`] started has no result. It
/// panicked, and its text holds the panic's message, or it was aborted. Its
/// text converts into a `String`, so `?` passes it on from a command that
/// returns `Result<T, String>`.
///
/// # Examples
///
/// Work that panicked:
///
/// ```
/// use std::sync::mpsc;
///
/// use hapto_host::async_runtime;
///
/// let (sender, receiver) = mpsc::channel();
/// async_runtime::spawn(async move {
///     let broken = async_runtime::spawn_blocking(|| panic!("broken")).await;
///     let _ = sender.send(broken.map_err(|error| (error.is_panic(), error.to_string())));
/// });
/// let panicked = "the work panicked: broken".to_owned();
/// assert_eq!(receiver.recv()?, Err((true, panicked)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct JoinError(Why);

/// Why work has no result.
#[derive(Debug)]
enum Why {
    /// It panicked, with this message when the panic's payload is text.
    Panicked(Option<String>),
    Aborted,
}

impl JoinError {
    /// Whether the work panicked.
    pub fn is_panic(&self) -> bool {
        matches!(self.0, Why::Panicked(_))
    }

    /// Whether the work was aborted.
    pub fn is_cancelled(&self) -> bool {
        matches!(self.0, Why::Aborted)
    }
}

impl From<tokio::task::JoinError> for JoinError {
    fn from(error: tokio::task::JoinError) -> JoinError {
        match error.try_into_panic() {
            Ok(panic) => {
                let message = panic
                    .downcast_ref::<&str>()
                    .map(|text| (*text).to_owned())
                    .or_else(|| panic.downcast_ref::<String>().cloned());
                JoinError(Why::Panicked(message))
            }
            Err(_) => JoinError(Why::Aborted),
        }
    }
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Why::Panicked(Some(message)) => write!(f, "the work panicked: {message}"),
            Why::Panicked(None) => f.write_str("the work panicked"),
            Why::Aborted => f.write_str("the work was aborted"),
        }
    }
}

impl Error for JoinError {}

impl From<JoinError> for String {
    fn from(error: JoinError) -> String {
        error.to_string()
    }
}

/// Enters the runtime on the calling thread until the guard drops, so a
/// future polled there may call tokio's own functions, as one that runs on
/// the runtime may.
pub(crate) fn enter() -> EnterGuard<'static> {
    runtime().enter()
}

/// The most threads that [`spawn_blocking`]'s work runs on at once, which
/// the module's doc explains.
const MAX_BLOCKING_THREADS: usize = 8;

/// Returns the runtime, which the first call starts.
pub(crate) fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        // The runtime's threads run the module's code until the process
        // ends, so the module must stay loaded under them.
        #[cfg(hapto_exporter)]
        crate::engine::module::keep_loaded();
        builder()
            .build()
            .expect("the system gives the async runtime its threads")
    })
}

/// Returns the builder of the runtime, with its threads set.
fn builder() -> Builder {
    let mut builder = Builder::new_multi_thread();
    builder
        .worker_threads(2)
        .max_blocking_threads(MAX_BLOCKING_THREADS)
        .enable_all()
        .thread_name("hapto-async");
    builder
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};

    use hapto_testkit::sync::PATIENCE;

    use super::builder;

    #[test]
    fn blocking_work_runs_on_at_most_eight_threads_at_once() {
        // The runtime names each thread on the thread that starts it, before
        // the start returns, so the count of names is the count of threads.
        let started = Arc::new(AtomicUsize::new(0));
        let runtime = builder()
            .thread_name_fn({
                let started = Arc::clone(&started);
                move || {
                    started.fetch_add(1, Ordering::Relaxed);
                    "hapto-async".to_owned()
                }
            })
            .build()
            .expect("the system gives the runtime its threads");
        let workers = started.load(Ordering::Relaxed);

        // Each piece of work holds its thread until the gate opens, so while
        // they are started no thread is free to take a second piece, and a
        // runtime with no ceiling starts a thread for each.
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let works: Vec<_> = (0..16)
            .map(|_| {
                let gate = Arc::clone(&gate);
                runtime.spawn_blocking(move || {
                    let (open, opened) = &*gate;
                    let open = open.lock().unwrap_or_else(PoisonError::into_inner);
                    let _ = opened.wait_timeout_while(open, PATIENCE, |open| !*open);
                })
            })
            .collect();
        let blocking = started.load(Ordering::Relaxed) - workers;

        let (open, opened) = &*gate;
        *open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        opened.notify_all();
        runtime.block_on(async {
            for work in works {
                work.await.expect("the work waited its turn and ran");
            }
        });
        assert_eq!(blocking, 8, "the threads that 16 pieces of work started");
    }
}
