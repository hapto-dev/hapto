//! A backend's thread that says when it ends, so a close can wait for it a
//! bounded time and leave it behind if it doesn't end.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// A thread whose join waits at most a given time.
pub(crate) struct Thread<T> {
    handle: JoinHandle<T>,
    /// Told once the thread's body has ended, however it ended.
    ended: Receiver<()>,
}

/// What [`Thread::join_within`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Join<T> {
    /// The thread ended, with what it returned, or `None` if it panicked.
    Ended(Option<T>),
    /// The thread had not ended in time, so it was left running with all
    /// that it holds.
    StillRunning,
}

impl<T: Send + 'static> Thread<T> {
    /// Starts `body` on a thread named `name`, or returns `None` if the
    /// thread can't start, which drops what `body` holds.
    pub(crate) fn spawn(
        name: &str,
        body: impl FnOnce() -> T + Send + 'static,
    ) -> Option<Thread<T>> {
        let (tell, ended) = mpsc::sync_channel(1);
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _ending = Ending(tell);
                body()
            })
            .ok()?;
        Some(Thread { handle, ended })
    }
}

impl<T> Thread<T> {
    /// Waits up to `limit` for the thread to end, and joins it if it did.
    pub(crate) fn join_within(self, limit: Duration) -> Join<T> {
        match self.ended.recv_timeout(limit) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => Join::Ended(self.handle.join().ok()),
            Err(RecvTimeoutError::Timeout) => Join::StillRunning,
        }
    }
}

/// Tells that its thread's body ended as it drops, after a return or while
/// a panic unwinds.
struct Ending(SyncSender<()>);

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.0.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_thread_that_never_ends_is_left_running_once_the_wait_is_over() {
        // The sender lives to the test's end, so the thread waits for good.
        let (_keep, never) = mpsc::channel::<()>();
        let thread = Thread::spawn("never ends", move || {
            let _ = never.recv();
        })
        .expect("a thread");
        // The join runs on a helper thread, so a join that never returns
        // fails the test at the watchdog's limit instead of hanging the run.
        let (answer, answered) = mpsc::channel();
        thread::spawn(move || {
            let started = Instant::now();
            let joined = thread.join_within(Duration::from_millis(100));
            let _ = answer.send((joined, started.elapsed()));
        });
        let (joined, waited) = answered
            .recv_timeout(Duration::from_secs(10))
            .expect("the join returns within ten seconds");
        assert_eq!(joined, Join::StillRunning);
        assert!(waited >= Duration::from_millis(100), "{waited:?}");
        assert!(waited < Duration::from_secs(5), "{waited:?}");
    }

    #[test]
    fn a_thread_that_ends_is_joined_with_what_it_returned_or_none_after_a_panic() {
        let thread = Thread::spawn("ends", || 7).expect("a thread");
        assert_eq!(
            thread.join_within(Duration::from_secs(10)),
            Join::Ended(Some(7))
        );
        let thread =
            Thread::spawn("panics", || -> u8 { panic!("the thread fails") }).expect("a thread");
        assert_eq!(
            thread.join_within(Duration::from_secs(10)),
            Join::Ended(None)
        );
    }
}
