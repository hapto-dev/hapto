//! The semaphore that wakes an output's thread, which the audio thread
//! signals without blocking.

use std::time::Duration;

use dispatch2::{DispatchRetained, DispatchSemaphore, DispatchTime};

/// A signal that the audio thread sets and an output's thread waits on.
///
/// It is a dispatch semaphore, which counts each `set`, so `wait` returns
/// once for each.
#[derive(Debug)]
pub(crate) struct Signal(DispatchRetained<DispatchSemaphore>);

impl Signal {
    /// Creates a signal, not set.
    pub(crate) fn new() -> Signal {
        Signal(DispatchSemaphore::new(0))
    }

    /// Sets the signal, waking the thread that waits on it.
    ///
    /// It never blocks, because the semaphore calls into the kernel only to
    /// wake a thread that waits.
    ///
    /// Thread: any.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn set(&self) {
        self.0.signal();
    }

    /// Waits until the signal is set or `timeout` passes, and consumes one
    /// `set` if one came. With no timeout, it waits for the signal alone.
    pub(super) fn wait(&self, timeout: Option<Duration>) {
        // A timeout past what dispatch's clock counts waits for the signal
        // alone.
        let until = timeout
            .and_then(|timeout| DispatchTime::try_from(timeout).ok())
            .unwrap_or(DispatchTime::FOREVER);
        self.0.wait(until);
    }
}
