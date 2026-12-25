//! What another thread asks of the next tick, such as the program that a MIDI
//! Program Change on the audio thread names, and the wait for the tick that
//! does it.

#[cfg(loom)]
use loom::sync::atomic::AtomicU32;
#[cfg(not(loom))]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
#[cfg(hapto_native_format)]
use std::time::Duration;

#[cfg(hapto_native_format)]
use super::{Engine, HostLink};
#[cfg(hapto_native_format)]
use crate::Plugin;
#[cfg(hapto_native_format)]
use crate::boundary::Wait;

/// Nothing asked for.
const NONE: u32 = u32::MAX;

/// A tick is doing what was asked for last.
const DOING: u32 = NONE - 1;

/// How much longer a call waits for a tick that has begun what it asked for,
/// because the plugin's own code can take a while. It has an end, since that
/// code may run the host's message loop, and the host may wait for the call
/// there.
#[cfg(hapto_native_format)]
const BEGUN_WAIT: Duration = Duration::from_secs(1);

/// What was asked for last, as a number of the asker's, until a tick has done
/// it. A newer request replaces one that no tick has taken.
#[derive(Debug)]
pub(super) struct Request(AtomicU32);

impl Request {
    pub(super) fn new() -> Self {
        Request(AtomicU32::new(NONE))
    }

    /// Asks the next tick for `what`, any number but the top two, and takes no
    /// lock. Thread: any.
    pub(super) fn ask(&self, what: u32) {
        debug_assert!(what < DOING, "a number that means something else");
        self.0.store(what, Ordering::Release);
    }

    /// Returns what was asked for since the last call, if anything. It still
    /// counts as waiting until a [`Finish`] drops. Thread: main.
    pub(super) fn take(&self) -> Option<u32> {
        if self.0.load(Ordering::Relaxed) >= DOING {
            return None;
        }
        // Another thread may have dropped it since the load.
        let what = self.0.swap(DOING, Ordering::Acquire);
        (what < DOING).then_some(what)
    }

    /// Takes `what` back, if it was asked for last and no tick has taken it,
    /// and returns whether it did. Thread: any.
    #[cfg(feature = "vst3")]
    pub(super) fn withdraw(&self, what: u32) -> bool {
        self.0
            .compare_exchange(what, NONE, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    }

    /// Drops what was asked for, for a newer call of the host's. Thread: any
    /// but audio.
    pub(super) fn forget(&self) {
        self.0.store(NONE, Ordering::Release);
    }

    /// Whether something waits for a tick, or a tick is doing it.
    #[cfg(any(hapto_native_format, all(test, loom)))]
    pub(super) fn waits(&self) -> bool {
        self.0.load(Ordering::Acquire) != NONE
    }

    /// Whether a tick is doing what was asked for last.
    #[cfg(hapto_native_format)]
    fn is_begun(&self) -> bool {
        self.0.load(Ordering::Relaxed) == DOING
    }
}

/// Ends, as it drops, what a tick [took](Request::take) from the request,
/// unless something newer was asked for by then. A tick that panics so ends it
/// too. Thread: main.
pub(super) struct Finish<'a>(pub(super) &'a Request);

impl Drop for Finish<'_> {
    fn drop(&mut self) {
        let request = &self.0.0;
        let _newer = request.compare_exchange(DOING, NONE, Ordering::Release, Ordering::Relaxed);
    }
}

#[cfg(hapto_native_format)]
impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Waits until a tick has done what `request` asks for, for `patience` at
    /// most, and for [`BEGUN_WAIT`] more if a tick has begun it by then.
    ///
    /// Past that, no later call waits until a tick comes, because the host's
    /// main thread may be waiting for the calling one. Thread: any but main.
    pub(super) fn await_tick(&self, request: &Request, patience: Duration) {
        if self.tickless.load(Ordering::Relaxed) {
            return;
        }
        let done_within = |patience| {
            let mut pace = Wait::new(patience);
            while request.waits() && pace.again() {}
            !request.waits()
        };
        if !(done_within(patience) || request.is_begun() && done_within(BEGUN_WAIT)) {
            self.tickless.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(all(test, loom))]
mod loom_models {
    use loom::sync::Arc;
    use loom::sync::atomic::{AtomicU32, Ordering};

    use super::{Finish, Request};

    /// A request, and what a tick did for it, as a preset's load writes a
    /// parameter.
    struct Asked {
        request: Request,
        done: AtomicU32,
    }

    impl Asked {
        fn new() -> Arc<Self> {
            Arc::new(Asked {
                request: Request::new(),
                done: AtomicU32::new(0),
            })
        }

        fn tick(&self) {
            let _finish = Finish(&self.request);
            if let Some(what) = self.request.take() {
                self.done.store(what, Ordering::Relaxed);
            }
        }
    }

    /// A caller asks and waits while ticks run on the main thread, whichever
    /// step of a tick its request meets. A tick does it, the wait ends, and
    /// the caller then reads what the tick did.
    #[test]
    fn loom_a_wait_ends_once_a_tick_has_done_what_was_asked() {
        loom::model(|| {
            let asked = Asked::new();
            let caller = Arc::clone(&asked);
            let caller = loom::thread::spawn(move || {
                caller.request.ask(7);
                while caller.request.waits() {
                    loom::thread::yield_now();
                }
                assert_eq!(caller.done.load(Ordering::Relaxed), 7);
            });
            while asked.done.load(Ordering::Relaxed) == 0 {
                asked.tick();
                loom::thread::yield_now();
            }
            caller.join().expect("the caller's thread");
        });
    }
}
