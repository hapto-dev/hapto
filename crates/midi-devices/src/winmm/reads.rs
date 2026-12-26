//! Reads of WinMM's devices on a thread of their own, so the main thread
//! doesn't stand still for as long as a driver holds one up.

use std::sync::mpsc::channel;
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The reads of WinMM's devices, of which one runs at a time.
#[derive(Debug)]
pub(super) struct Reads {
    /// The thread of a read that ran out of time.
    late: Mutex<Option<JoinHandle<()>>>,
}

impl Reads {
    pub(super) const fn new() -> Reads {
        Reads {
            late: Mutex::new(None),
        }
    }

    /// Runs `read` and returns what it read, or `None` if that takes longer
    /// than `wait`.
    ///
    /// While a read that ran out of time still runs, this returns `None` at
    /// once, because every other read would wait behind it in the driver. So
    /// a driver that never answers costs one wait and one thread.
    pub(super) fn within<T: Send + 'static>(
        &self,
        wait: Duration,
        read: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let mut late = self.late.lock().unwrap_or_else(PoisonError::into_inner);
        if late.as_ref().is_some_and(|thread| !thread.is_finished()) {
            return None;
        }
        let (tell, told) = channel();
        let thread = thread::Builder::new()
            .name("hapto MIDI list".to_owned())
            .spawn(move || {
                // Nobody takes what a late read brings.
                let _ = tell.send(read());
            })
            .ok()?;
        let brought = told.recv_timeout(wait).ok();
        *late = brought.is_none().then_some(thread);
        brought
    }
}

#[cfg(test)]
mod tests {
    //! Tests the time limit with a read that the test holds up, as a driver
    //! does.

    use std::time::Instant;

    use super::*;

    /// Longer than any read of a test takes that isn't held up.
    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn reads_that_a_driver_holds_up_cost_one_wait_until_it_answers() {
        let reads = Reads::new();
        assert_eq!(reads.within(LONG, || 1), Some(1));
        assert_eq!(reads.within(LONG, || 2), Some(2), "right after another");

        let (answer, held) = channel::<()>();
        let wait = Duration::from_millis(50);
        let start = Instant::now();
        assert_eq!(reads.within(wait, move || held.recv().is_ok()), None);
        assert!(start.elapsed() >= wait);
        let start = Instant::now();
        assert_eq!(reads.within(LONG, || 3), None, "behind the first");
        assert!(start.elapsed() < LONG / 2, "without a wait");

        answer.send(()).expect("the read waits for it");
        let start = Instant::now();
        while reads.within(LONG, || 4) != Some(4) {
            assert!(start.elapsed() < LONG, "never read again");
            thread::yield_now();
        }
    }
}
