//! A backend thread that serves an open device or the watch on the list. As
//! its worker drops, the worker tells the thread to end, wakes it with the
//! backend's signal and waits for it, but not for good.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::backend::Signal;
use crate::thread::{Join, Thread};

/// How long a stop waits for its thread.
///
/// An output's thread may take a second to send its last note-offs, and a
/// cable then two thirds of a second for the half page that ALSA's backend
/// keeps waiting at a card. The kernel holds the thread until those are out.
const STOP_WAIT: Duration = Duration::from_millis(1700);

/// The flag that tells a worker's thread to end, which the thread checks
/// each time it wakes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stop(Arc<AtomicBool>);

impl Stop {
    /// Returns whether the worker has begun to stop the thread.
    pub(crate) fn is_set(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Tells the thread to end, once its signal has woken it.
    pub(crate) fn set(&self) {
        self.0.store(true, Ordering::Release);
    }
}

/// A backend thread, which ends when this drops.
pub(crate) struct Worker<T> {
    stop: Stop,
    wake: Arc<Signal>,
    thread: Option<Thread<T>>,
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
        let thread = Thread::spawn(name, body)?;
        Some(Worker {
            stop,
            wake,
            thread: Some(thread),
        })
    }
}

impl<T> Worker<T> {
    /// Tells the thread to end and wakes it.
    pub(crate) fn begin_stop(&mut self) {
        if let Some(thread) = &mut self.thread {
            thread.ask();
        }
        self.stop.set();
        self.wake.set();
    }

    /// Tells the thread to end, waits for it at most [`STOP_WAIT`] and
    /// returns what it returned, or `None` if it was already stopped or it
    /// panicked. One that takes longer is left behind with all that it holds,
    /// and ends once the system lets it.
    pub(crate) fn stop(&mut self) -> Option<T> {
        self.begin_stop();
        let thread = self.thread.take()?;
        match thread.join_within(STOP_WAIT) {
            Join::Ended(returned) => returned,
            Join::StillRunning => None,
        }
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn a_stop_leaves_a_thread_behind_that_does_not_end() {
        // The sender lives to the test's end, so the thread waits for good.
        let (_keep, never) = mpsc::channel::<()>();
        let (stop, wake) = (Stop::default(), Arc::new(Signal::new()));
        let worker = Worker::spawn("never ends", stop, wake, move || {
            let _ = never.recv();
        });
        assert!(worker.expect("a thread").stop().is_none());
    }
}
