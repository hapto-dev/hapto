//! A backend thread that serves an open device or the watch on the list. As
//! its worker drops, the worker tells the thread to end, wakes it with the
//! backend's signal and joins it.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use crate::backend::Signal;

/// The flag that tells a worker's thread to end, which the thread checks
/// each time it wakes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stop(Arc<AtomicBool>);

impl Stop {
    /// Returns whether the worker has begun to stop the thread.
    pub(crate) fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// A backend thread, which ends when this drops.
pub(crate) struct Worker<T> {
    stop: Stop,
    wake: Arc<Signal>,
    thread: Option<JoinHandle<T>>,
}

impl<T: Send + 'static> Worker<T> {
    /// Starts `body` on a thread named `name`, which ends once `stop` is set
    /// and `wake` has woken it, or returns `None` if the thread can't start,
    /// which drops what `body` holds.
    pub(crate) fn spawn(
        name: &str,
        stop: Stop,
        wake: Arc<Signal>,
        body: impl FnOnce() -> T + Send + 'static,
    ) -> Option<Worker<T>> {
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(body)
            .ok()?;
        Some(Worker {
            stop,
            wake,
            thread: Some(thread),
        })
    }
}

impl<T> Worker<T> {
    /// Tells the thread to end, wakes it, joins it and returns what it
    /// returned, or `None` if it was already stopped or it panicked.
    pub(crate) fn stop(&mut self) -> Option<T> {
        let thread = self.thread.take()?;
        self.stop.0.store(true, Ordering::Release);
        self.wake.set();
        thread.join().ok()
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.stop();
    }
}

impl<T> fmt::Debug for Worker<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Worker")
            .field("running", &self.thread.is_some())
            .finish_non_exhaustive()
    }
}
