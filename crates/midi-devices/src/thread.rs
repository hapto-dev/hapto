//! A backend's thread that says when it ends, so a close can wait for it a
//! bounded time and leave it behind if it doesn't end.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// A thread whose join waits at most a given time.
pub(crate) struct Thread<T> {
    handle: JoinHandle<T>,
    /// Told once the thread's body has ended, however it ended.
    ended: Receiver<()>,
    /// When the thread was first asked to end.
    asked: Option<Instant>,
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
        Some(Thread {
            handle,
            ended,
            asked: None,
        })
    }
}

impl<T> Thread<T> {
    /// Notes that the thread is asked to end now, so that threads that are
    /// asked together have their time together.
    pub(crate) fn ask(&mut self) {
        self.asked.get_or_insert_with(Instant::now);
    }

    /// Waits until `limit` after the thread was [asked](Self::ask) to end, or
    /// from now if it wasn't, and joins it if it ended.
    pub(crate) fn join_within(self, limit: Duration) -> Join<T> {
        let limit = self
            .asked
            .map_or(limit, |asked| limit.saturating_sub(asked.elapsed()));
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
    fn a_join_counts_from_when_the_thread_was_asked_to_end() {
        let (_keep, never) = mpsc::channel::<()>();
        let mut thread = Thread::spawn("never ends", move || {
            let _ = never.recv();
        })
        .expect("a thread");
        let limit = Duration::from_millis(500);
        thread.ask();
        let asked = Instant::now();
        thread::sleep(Duration::from_millis(400));
        let started = Instant::now();
        assert_eq!(thread.join_within(limit), Join::StillRunning);
        assert!(asked.elapsed() >= limit - Duration::from_millis(1));
        assert!(started.elapsed() < limit, "{:?}", started.elapsed());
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
