//! The backend thread, which starts the first time a reader needs it and runs
//! for the rest of the process.

use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::thread;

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
    Running,
    /// The service is turned off or didn't start, or a watcher couldn't start
    /// or has stopped.
    Unavailable,
    /// The backend thread panicked before it could check.
    Panicked,
}

/// Starts the backend thread the first time, and returns whether it started.
///
/// The thread starts the service if it isn't running, which can take several
/// seconds. Nothing waits for the thread, and it is never joined, so neither
/// a list that drops nor the app's exit waits for the service.
pub(crate) fn start(detected: Detected) -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        thread::Builder::new()
            .name("hapto midi services".to_owned())
            .spawn(move || run(detected))
            .is_ok()
    })
}

/// Returns the service's state as the backend thread last found it, without
/// waiting.
pub(crate) fn state() -> ServiceState {
    *SERVICE.state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits up to `limit` for the backend thread to check whether the service
/// is running, and returns the state at the end of the wait.
#[cfg(test)]
pub(crate) fn service(limit: std::time::Duration) -> ServiceState {
    let state = SERVICE.state.lock().unwrap_or_else(PoisonError::into_inner);
    let (state, _) = SERVICE
        .checked
        .wait_timeout_while(state, limit, |state| *state == ServiceState::Unknown)
        .unwrap_or_else(PoisonError::into_inner);
    *state
}

/// The backend thread's body, which holds the watchers for the rest of the
/// process.
fn run(detected: Detected) {
    let _on_panic = OnPanic;
    // `init_mta` keeps the multithreaded apartment alive for the rest of the
    // process, so this thread, which initializes no apartment of its own,
    // runs in it, as Microsoft advises for the API, and no COM reference can
    // outlive the apartment.
    let running = windows_core::init_mta().is_ok() && detected.ensure_service_available();
    let Some(_watchers) = running.then(|| watch::start(detected)).flatten() else {
        report(ServiceState::Unavailable);
        return;
    };
    report(ServiceState::Running);
    loop {
        thread::park();
    }
}

/// Sets the service's state and wakes whoever waits for it.
pub(super) fn report(state: ServiceState) {
    *SERVICE.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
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
