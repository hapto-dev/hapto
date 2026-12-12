//! The engine's own timer, which a shell starts because its host gives it no
//! tick. The timer lives in the engine's main-thread state, and its handle
//! where any thread can detach it.
//!
//! A VST3 host on Linux may pass its run loop only in the frames of editors'
//! views. The timer then runs from the run loop of the first view whose frame
//! offers one, and moves to the next when that frame goes.

use std::ptr::NonNull;
#[cfg(feature = "vst3")]
use std::rc::{Rc, Weak};
use std::sync::{MutexGuard, PoisonError};

#[cfg(feature = "vst3")]
use ::vst3::ComPtr;
#[cfg(feature = "vst3")]
use ::vst3::Steinberg::Linux::IRunLoop;

#[cfg(feature = "vst3")]
use super::EditorSlot;
use super::timer::{Handle, Source, Tick, Timer};
use super::{Engine, HostLink, OnThread};
use crate::Plugin;
use crate::faults::Fault;

/// The run loops that editors' frames offer, in the order that the editors
/// first offered one.
#[cfg(feature = "vst3")]
#[derive(Default)]
pub(super) struct FrameLoops(Vec<FrameLoop>);

/// The run loop that one editor's frame offers.
#[cfg(feature = "vst3")]
struct FrameLoop {
    /// The editor whose view's frame offered it.
    editor: Weak<EditorSlot>,
    run_loop: ComPtr<IRunLoop>,
}

#[cfg(feature = "vst3")]
impl FrameLoops {
    /// Records the run loop that `editor`'s frame offers, or `None` when it
    /// offers none or goes. An editor keeps its place when its frame changes,
    /// and editors that have gone drop out.
    fn set(&mut self, editor: &Rc<EditorSlot>, run_loop: Option<ComPtr<IRunLoop>>) {
        let place = self
            .0
            .iter()
            .position(|frame| frame.editor.as_ptr() == Rc::as_ptr(editor));
        match (place, run_loop) {
            (Some(place), Some(run_loop)) => {
                if let Some(frame) = self.0.get_mut(place) {
                    frame.run_loop = run_loop;
                }
            }
            (Some(place), None) => drop(self.0.remove(place)),
            (None, Some(run_loop)) => self.0.push(FrameLoop {
                editor: Rc::downgrade(editor),
                run_loop,
            }),
            (None, None) => {}
        }
        self.0.retain(|frame| frame.editor.strong_count() > 0);
    }

    /// Returns the run loop that drives the timer, the first one.
    fn first(&self) -> Option<&ComPtr<IRunLoop>> {
        self.0.first().map(|frame| &frame.run_loop)
    }
}

impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Starts a timer from `source` that ticks the plugin about 60 times a
    /// second on this thread, until the instance is released. If a timer
    /// already runs, it stays, and this starts none.
    ///
    /// Only an engine bound to this thread starts one, because the timer may
    /// not leave it. A call on an unbound engine, or a source that refuses a
    /// timer, counts as a fault, and the instance then never ticks.
    pub(crate) fn start_timer(&self, source: Source) {
        let Some(on_thread) = self.on_thread() else {
            self.faults.record(Fault::NoTimer);
            return;
        };
        if on_thread.timer.borrow().is_some() {
            return;
        }
        // No borrow is held while the timer starts, because a host's run loop
        // may call into the instance from inside `registerTimer`.
        let Some(timer) = Timer::start(self.ticker(), source) else {
            self.faults.record(Fault::NoTimer);
            return;
        };
        // A call into the instance from inside `registerTimer` may have
        // started a timer of its own, which then stays, and this one drops.
        if on_thread.timer.borrow().is_some() {
            return;
        }
        *self.handle_slot() = Some(timer.handle());
        *on_thread.timer.borrow_mut() = Some(timer);
    }

    /// Lets editors' frames drive the timer, for an instance whose host
    /// passed no run loop of its own. Thread: main.
    #[cfg(feature = "vst3")]
    pub(crate) fn tick_from_frames(&self) {
        if let Some(on_thread) = self.on_thread() {
            on_thread
                .frames
                .borrow_mut()
                .get_or_insert_with(FrameLoops::default);
        }
    }

    /// Records the run loop that the frame of `editor`'s view offers, or
    /// `None` when its frame offers none or goes, and moves the timer to the
    /// first frame's run loop. It does nothing unless frames drive the timer.
    /// Thread: main.
    #[cfg(feature = "vst3")]
    pub(crate) fn set_frame_run_loop(
        &self,
        editor: &Rc<EditorSlot>,
        run_loop: Option<ComPtr<IRunLoop>>,
    ) {
        let Some(on_thread) = self.on_thread() else {
            return;
        };
        let first = {
            let Ok(mut frames) = on_thread.frames.try_borrow_mut() else {
                return;
            };
            let Some(frames) = frames.as_mut() else {
                return;
            };
            let driving = frames.first().map(ComPtr::as_ptr);
            frames.set(editor, run_loop);
            if frames.first().map(ComPtr::as_ptr) == driving {
                return;
            }
            frames.first().cloned()
        };
        // No borrow is held while the old timer goes and the new one starts,
        // because the host's run loop may call into the instance from inside
        // either.
        let Ok(mut old) = on_thread
            .timer
            .try_borrow_mut()
            .map(|mut timer| timer.take())
        else {
            return;
        };
        self.stop_timer(&mut old);
        match first {
            Some(run_loop) => self.start_timer(Source::RunLoop(run_loop)),
            // Nothing ticks the instance until a frame offers a run loop
            // again, so a relayed burst would never end.
            None => {
                if let Ok(main) = self.main.lend() {
                    self.end_relayed(&main);
                }
            }
        }
    }

    /// Drops the running timer, on the main thread.
    pub(super) fn stop_timer(&self, timer: &mut Option<Timer>) {
        // The handle goes first, so that no other thread detaches a dropped
        // timer.
        self.handle_slot().take();
        drop(timer.take());
    }

    /// Detaches the running timer, if there is one, from any thread.
    pub(super) fn detach_timer(&self) {
        if let Some(handle) = self.handle_slot().as_ref() {
            handle.detach();
        }
    }

    /// Returns the running timer's handle.
    #[cfg(all(test, feature = "vst3"))]
    pub(crate) fn timer_handle(&self) -> Option<Handle> {
        self.handle_slot().clone()
    }

    /// Returns the tick that a timer holds. It reaches the engine through a
    /// pointer, because a host may release the shell inside a tick.
    pub(crate) fn ticker(&self) -> Tick {
        let engine = EnginePtr(NonNull::from(self));
        Box::new(move || {
            // SAFETY: the engine never moves once its address is out, as it
            // is here. Its shell frees it only after `release` dropped the
            // timer that holds this tick, on the main thread and outside any
            // tick, and the drop waits for a tick that runs on another
            // thread. Otherwise the engine leaks. Either way, the engine is
            // live whenever a tick runs.
            unsafe { engine.get() }.timer_tick();
        })
    }

    /// Runs one `idle` for the engine's own timer. A tick on a thread other
    /// than the instance's main thread also detaches the timer, because a
    /// host that runs it there would otherwise count a fault at every tick. A
    /// timer starts only on a bound engine, so such a thread isn't the owner.
    fn timer_tick(&self) {
        self.idle();
        if !self.main.is_owner() {
            self.detach_timer();
        }
    }

    /// Returns the main-thread state that isn't `Send`, if this is the thread
    /// that the engine is bound to.
    fn on_thread(&self) -> Option<&OnThread> {
        self.main.owned().and_then(|main| main.on_thread.as_ref())
    }

    fn handle_slot(&self) -> MutexGuard<'_, Option<Handle>> {
        self.timer_handle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// A pointer to the engine that a timer's tick holds, which may go to any
/// thread, because the engine is `Sync`.
struct EnginePtr<P: Plugin, H>(NonNull<Engine<P, H>>);

// SAFETY: a shared reference to a `Sync` engine may go to any thread, which
// the bound checks. The pointer's validity is argued where it is followed.
unsafe impl<P: Plugin, H> Send for EnginePtr<P, H> where Engine<P, H>: Sync {}

impl<P: Plugin, H> EnginePtr<P, H> {
    /// Returns the engine. It's a method, so that a closure captures the
    /// whole pointer, which is `Send`, and not its field, which isn't.
    ///
    /// # Safety
    ///
    /// The engine must be live.
    unsafe fn get(&self) -> &Engine<P, H> {
        // SAFETY: the caller's.
        unsafe { self.0.as_ref() }
    }
}
