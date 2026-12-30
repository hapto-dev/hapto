//! The body of a host's call run on the process's main thread, when the host
//! makes the call on another thread.
//!
//! macOS's out-of-process hosting opens a component on the hosting process's
//! main thread, and then calls `Initialize` and `Uninitialize` from threads
//! of its own. An instance opened on the main thread is bound to it, so such
//! a call hands its body to the main thread through the main dispatch queue
//! and waits. A body that the main thread hasn't started within [`PATIENCE`]
//! never runs, and the call is refused, because the main thread may be
//! waiting for the calling thread. A body that has started is waited for to
//! its end, because it may borrow the calling thread's stack.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long a call waits for the main thread to start its body.
pub(crate) const PATIENCE: Duration = Duration::from_secs(2);

unsafe extern "C" {
    /// The main dispatch queue, which `dispatch_get_main_queue()` returns.
    /// Only its address is used.
    static _dispatch_main_q: u8;

    fn dispatch_async_f(
        queue: *const c_void,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
}

/// Where a body handed to the main thread is.
enum State<F, R> {
    /// Queued, not started.
    Queued(F),
    Running,
    /// Finished, with its result, or `None` if it panicked.
    Done(Option<R>),
    /// Given up by the calling thread before the main thread started it.
    Abandoned,
}

/// A body handed to the main thread, and the calling thread's wait for it.
struct Handoff<F, R> {
    state: Mutex<State<F, R>>,
    changed: Condvar,
}

impl<F, R> Handoff<F, R> {
    fn state(&self) -> MutexGuard<'_, State<F, R>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Returns whether the calling thread is the process's main thread.
#[cfg(feature = "cabi")]
pub(crate) fn is_current() -> bool {
    // SAFETY: it takes nothing and only reads which thread calls it.
    unsafe { libc::pthread_main_np() != 0 }
}

/// Runs `body` on the process's main thread, from another thread, and
/// returns its result. Returns `None` if the main thread didn't start it
/// within [`PATIENCE`], when it never runs, or if it panicked.
pub(crate) fn run<F: FnOnce() -> R, R>(body: F) -> Option<R> {
    let handoff = Arc::new(Handoff {
        state: Mutex::new(State::Queued(body)),
        changed: Condvar::new(),
    });
    let context = Arc::into_raw(Arc::clone(&handoff))
        .cast_mut()
        .cast::<c_void>();
    // SAFETY: libdispatch's main queue, and a context that `start` takes
    // back once, on the main thread. The body that the context reaches may
    // borrow this thread's stack: this function returns only once the body
    // has finished, or after it has dropped the body unstarted, so the main
    // thread never runs it or drops it once the borrow ends.
    unsafe {
        dispatch_async_f((&raw const _dispatch_main_q).cast(), context, start::<F, R>);
    }
    let state = handoff.state();
    let (mut state, _) = handoff
        .changed
        .wait_timeout_while(state, PATIENCE, |state| matches!(state, State::Queued(_)))
        .unwrap_or_else(PoisonError::into_inner);
    if matches!(*state, State::Queued(_)) {
        // The body drops here, unstarted, on this thread.
        *state = State::Abandoned;
        return None;
    }
    let mut state = handoff
        .changed
        .wait_while(state, |state| matches!(state, State::Running))
        .unwrap_or_else(PoisonError::into_inner);
    match std::mem::replace(&mut *state, State::Abandoned) {
        State::Done(result) => result,
        State::Queued(_) | State::Running | State::Abandoned => None,
    }
}

/// Runs the body that `context` reaches, on the main thread, unless the
/// calling thread has given it up.
extern "C" fn start<F: FnOnce() -> R, R>(context: *mut c_void) {
    // SAFETY: the pointer that `run` made from an `Arc`, taken back once.
    let handoff = unsafe { Arc::from_raw(context.cast::<Handoff<F, R>>()) };
    let body = {
        let mut state = handoff.state();
        match std::mem::replace(&mut *state, State::Running) {
            State::Queued(body) => body,
            other => {
                *state = other;
                return;
            }
        }
    };
    // A panic must not unwind into libdispatch, and the calling thread waits
    // for a result.
    let result = catch_unwind(AssertUnwindSafe(body)).ok();
    *handoff.state() = State::Done(result);
    handoff.changed.notify_all();
}
