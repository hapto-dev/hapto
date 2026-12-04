//! The run loop timer: a handler that a VST3 host's run loop (`IRunLoop`)
//! calls, which a Linux host offers. The SDK defines the interface for Linux,
//! but the bindings define it on every system, so the timer builds and is
//! tested on each.
//!
//! A host should call the handler on its UI thread, the instance's main
//! thread. A faulty host may call it on another thread, so the tick is `Send`
//! and runs under a lock, which the timer's drop takes to wait for it. A timer
//! dropped inside its own tick, as when the editor whose frame drives it goes
//! from inside a tick, can't wait for that tick, so the tick ends first and is
//! dropped as it returns.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, ThreadId};

use ::vst3::Steinberg::Linux::{IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait};
use ::vst3::Steinberg::kResultOk;
use ::vst3::{Class, ComPtr, ComWrapper};

use super::Tick;
use crate::boundary::guard;
use crate::engine::module;

/// The milliseconds between ticks, about 60 a second.
pub(super) const PERIOD_MS: u64 = 16;

/// A handler registered with a host's run loop.
pub(crate) struct Timer {
    run_loop: ComPtr<IRunLoop>,
    handler: ComWrapper<Handler>,
}

/// A timer's handler.
#[derive(Clone)]
pub(crate) struct Handle(ComWrapper<Handler>);

/// The COM object that the run loop calls.
struct Handler {
    /// The tick, until it is taken. A tick holds the lock while it runs.
    tick: Mutex<Option<Tick>>,
    /// The thread that runs the tick now, if one does.
    ticking_on: Mutex<Option<ThreadId>>,
    /// Whether the timer was detached, after which no tick runs.
    detached: AtomicBool,
}

impl Class for Handler {
    type Interfaces = (ITimerHandler,);
}

impl ITimerHandlerTrait for Handler {
    unsafe fn onTimer(&self) {
        if self.detached.load(Ordering::Acquire) {
            return;
        }
        // A tick that is already running, nested in the host's loop or on
        // another thread, holds the lock, and so does a timer being dropped.
        // This tick then does nothing.
        let Ok(mut tick) = self.tick.try_lock() else {
            return;
        };
        if let Some(run) = tick.as_ref() {
            *self.ticking_on() = Some(thread::current().id());
            guard((), run);
            *self.ticking_on() = None;
        }
        // Once the handler is detached inside this tick, by `Handle::detach`
        // or by the timer's drop, the tick is dropped here.
        if self.detached.load(Ordering::Acquire) {
            drop(tick.take());
        }
    }
}

impl Handler {
    /// Returns whether this handler's tick runs on the calling thread, which
    /// then holds the tick's lock, even with other handlers' ticks nested
    /// inside it.
    fn is_ticking_here(&self) -> bool {
        *self.ticking_on() == Some(thread::current().id())
    }

    fn ticking_on(&self) -> MutexGuard<'_, Option<ThreadId>> {
        self.ticking_on
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the tick, after waiting for one that runs on another thread, so
    /// that none runs once this returns.
    fn take_tick(&self) {
        let mut tick = self.tick.lock().unwrap_or_else(PoisonError::into_inner);
        drop(tick.take());
    }
}

impl Timer {
    pub(super) fn start(tick: Tick, run_loop: ComPtr<IRunLoop>) -> Option<Timer> {
        let handler = ComWrapper::new(Handler {
            tick: Mutex::new(Some(tick)),
            ticking_on: Mutex::new(None),
            detached: AtomicBool::new(false),
        });
        let pointer = handler.as_com_ref::<ITimerHandler>()?.as_ptr();
        // SAFETY: the host's live run loop, on the thread that it runs on, and
        // a live handler, which the timer keeps until its drop unregisters it.
        if unsafe { run_loop.registerTimer(pointer, PERIOD_MS) } != kResultOk {
            // A faulty host may keep the handler that it refused and call it
            // later, when the instance that the tick reaches may be freed and
            // the module unloaded.
            module::keep_loaded();
            handler.take_tick();
            return None;
        }
        Some(Timer { run_loop, handler })
    }

    pub(super) fn handle(&self) -> Handle {
        Handle(self.handler.clone())
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.as_com_ref::<ITimerHandler>() {
            // SAFETY: the run loop that the handler is registered with, on the
            // thread that started the timer, because the timer lives in
            // main-thread state.
            unsafe { self.run_loop.unregisterTimer(handler.as_ptr()) };
        }
        if self.handler.is_ticking_here() {
            // The host is calling the handler now, and may have let go of it
            // as it unregistered the timer. So this leaks one reference, which
            // keeps the handler allocated and its module loaded, and `onTimer`
            // drops the tick after it returns.
            module::keep_loaded();
            self.handler.detached.store(true, Ordering::Release);
            std::mem::forget(self.handler.clone());
        } else {
            self.handler.take_tick();
        }
    }
}

impl std::fmt::Debug for Timer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Timer").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handle").finish_non_exhaustive()
    }
}

impl Handle {
    /// Marks the handler as detached. The host's run loop may still hold the
    /// handler, whose code is in the plugin's module, so this asks for the
    /// module to stay loaded.
    pub(super) fn detach(&self) {
        module::keep_loaded();
        self.0.detached.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn is_detached(&self) -> bool {
        let taken = self.0.tick.lock().map_or(true, |tick| tick.is_none());
        self.0.detached.load(Ordering::Acquire) || taken
    }
}
