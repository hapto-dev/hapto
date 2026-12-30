//! The backend thread, which starts the first time a reader needs it and runs
//! for the rest of the process.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use super::detect::Detected;
use super::watch;

/// What the backend thread found when it started the service.
static SERVICE: Service = Service::new();

struct Service {
    state: Mutex<ServiceState>,
    checked: Condvar,
    /// Whether a wait for the service ran out.
    is_late: AtomicBool,
}

impl Service {
    const fn new() -> Service {
        Service {
            state: Mutex::new(ServiceState::Unknown),
            checked: Condvar::new(),
            is_late: AtomicBool::new(false),
        }
    }

    /// Waits as [`listed`] says.
    fn listed(&self, limit: Duration) -> ServiceState {
        let limit = if self.is_late.load(Ordering::Relaxed) {
            Duration::ZERO
        } else {
            limit
        };
        let (state, wait) = self
            .checked
            .wait_timeout_while(self.lock(), limit, |state| {
                matches!(state, ServiceState::Unknown | ServiceState::Running)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() {
            self.is_late.store(true, Ordering::Relaxed);
        }
        *state
    }

    fn lock(&self) -> MutexGuard<'_, ServiceState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether the service is running and the backend's watchers follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServiceState {
    /// The backend thread hasn't checked yet.
    Unknown,
    /// The service is running, and the watchers are finding what is there.
    Running,
    /// The service is running, and the watchers have found what was there
    /// when they started.
    Listed,
    /// The service is turned off or didn't start, or a watcher couldn't start
    /// or has stopped.
    Unavailable,
    /// The backend thread panicked.
    Panicked,
}

impl ServiceState {
    /// Returns whether the backend can no longer list devices, which no
    /// later state changes.
    fn is_final(self) -> bool {
        matches!(self, ServiceState::Unavailable | ServiceState::Panicked)
    }
}

/// Starts the backend thread the first time, and returns whether it started.
///
/// The thread starts the service if it isn't running, which can take several
/// seconds. A new list waits for it only as [`listed`] says. Nothing joins the
/// thread, so neither a list that drops nor the app's exit waits for it.
pub(crate) fn start(detected: Detected) -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        thread::Builder::new()
            .name("hapto midi services".to_owned())
            .spawn(move || run(detected))
            .is_ok()
    })
}

/// Waits up to `limit` for the watchers to find what is there, or for the
/// backend to fail, and returns the state at the end of the wait.
///
/// Once a wait has run out, every later call only looks, because a service
/// that hangs would otherwise hold the app's main thread at each of them.
pub(crate) fn listed(limit: Duration) -> ServiceState {
    SERVICE.listed(limit)
}

/// The backend thread's body, which holds the watchers for the rest of the
/// process.
fn run(detected: Detected) {
    let _on_panic = OnPanic;
    // `init_mta` keeps the multithreaded apartment alive for the rest of the
    // process, so this thread, which initializes no apartment of its own,
    // runs in it, as Microsoft advises for the API, and no COM reference can
    // outlive the apartment.
    let runs = || looks(|| detected.ensure_service_available());
    if !(windows_core::init_mta().is_ok() && runs()) {
        report(ServiceState::Unavailable);
        return;
    }
    // Running is reported before the watchers start, because they report
    // Listed once they have found what is there, and Running mustn't come
    // after that.
    report(ServiceState::Running);
    let Some(_watchers) = watch::start(detected) else {
        report(ServiceState::Unavailable);
        return;
    };
    loop {
        thread::park();
    }
}

/// Calls `look`, which says whether the service runs, until it says yes, up to
/// five times over a second, and returns whether it did.
///
/// One look can fail while the service runs, as just after an app made a
/// virtual device, and the app would then read through WinMM until it ends.
fn looks(mut look: impl FnMut() -> bool) -> bool {
    look()
        || (0..4).any(|_| {
            thread::sleep(Duration::from_millis(250));
            look()
        })
}

/// Sets the service's state, unless it is already final, and wakes whoever
/// waits for it.
pub(super) fn report(state: ServiceState) {
    let mut current = SERVICE.lock();
    if !current.is_final() {
        *current = state;
    }
    SERVICE.checked.notify_all();
}

/// Reports a panic of the backend thread as its state, because nothing joins
/// the thread to see the panic, and a waiter would wait for a state that
/// never comes.
struct OnPanic;

impl Drop for OnPanic {
    fn drop(&mut self) {
        if thread::panicking() {
            report(ServiceState::Panicked);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_look_that_failed_is_made_again() {
        let mut left = 2;
        let found = looks(|| {
            left -= 1;
            left == 0
        });
        assert!(found);
        assert!(!looks(|| false), "a service that is off stays off");
    }

    #[test]
    fn only_the_first_call_waits_for_a_service_that_hangs() {
        let service = Service::new();
        let limit = Duration::from_millis(50);
        assert_eq!(service.listed(limit), ServiceState::Unknown);
        // A second wait would outlast the test.
        let start = Instant::now();
        assert_eq!(
            service.listed(Duration::from_secs(60)),
            ServiceState::Unknown
        );
        assert!(start.elapsed() < Duration::from_secs(30), "it only looked");
        // One that lists its devices late is found at the next look.
        *service.lock() = ServiceState::Listed;
        assert_eq!(service.listed(limit), ServiceState::Listed);
    }
}
