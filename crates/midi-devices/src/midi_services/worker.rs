//! The backend thread, which starts the first time a reader needs it and runs
//! for the rest of the process.

use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use super::detect::Detected;
use super::watch;

/// What the backend thread found when it started the service.
static SERVICE: Service = Service {
    state: Mutex::new(ServiceState::Unknown),
    checked: Condvar::new(),
};

struct Service {
    state: Mutex<ServiceState>,
    checked: Condvar,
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
pub(crate) fn listed(limit: Duration) -> ServiceState {
    let (state, _) = SERVICE
        .checked
        .wait_timeout_while(lock(), limit, |state| {
            matches!(state, ServiceState::Unknown | ServiceState::Running)
        })
        .unwrap_or_else(PoisonError::into_inner);
    *state
}

fn lock() -> MutexGuard<'static, ServiceState> {
    SERVICE.state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The backend thread's body, which holds the watchers for the rest of the
/// process.
fn run(detected: Detected) {
    let _on_panic = OnPanic;
    // `init_mta` keeps the multithreaded apartment alive for the rest of the
    // process, so this thread, which initializes no apartment of its own,
    // runs in it, as Microsoft advises for the API, and no COM reference can
    // outlive the apartment.
    if !(windows_core::init_mta().is_ok() && detected.ensure_service_available()) {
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

/// Sets the service's state, unless it is already final, and wakes whoever
/// waits for it.
pub(super) fn report(state: ServiceState) {
    let mut current = lock();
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
