//! One instance of the component. Its allocation starts with the interface
//! that AudioToolbox calls through, and the instance's state follows.
//!
//! The factory makes the allocation, `Open` builds the plugin's engine, and
//! `Close` releases the engine and frees the allocation. What only the
//! non-real-time selectors touch is behind one lock, and what the render
//! thread reads is in atomics and published values, so a render never
//! waits.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::ThreadId;

use hapto_params::ParamSet;
use objc2::MainThreadMarker;
use objc2_audio_toolbox::{
    AudioComponentInstance, AudioComponentPlugInInterface, HostCallbackInfo,
    kAudioUnitErr_CannotDoInCurrentContext, kAudioUnitErr_FailedInitialization,
    kAudioUnitErr_Initialized, kAudioUnitErr_InvalidPropertyValue,
};
use objc2_core_audio_types::kAudio_ParamError;

use super::buses::{Format, Source, default_width};
use super::host::{Host, Unit, parameter_changed};
use super::listeners::Listeners;
use super::midi_out::Callbacks;
use super::properties::Property;
use super::render::{Buffers, Notify};
use super::selectors;
use super::swap::Swap;
use crate::boundary::queue::Queue;
use crate::boundary::{AudioSlot, guard};
use crate::engine::timer::Source as TimerSource;
use crate::engine::{Engine, Release};
use crate::main_thread;
use crate::{MAX_FRAMES, Plugin};

/// The status of a call that went well.
pub(crate) const OK: i32 = 0;

/// The status of a call whose arguments are wrong, `kAudio_ParamError`.
pub(super) const PARAM_ERROR: i32 = kAudio_ParamError;

/// Returns the status of a call whose outcome is `result`.
pub(super) fn status(result: Result<(), i32>) -> i32 {
    result.err().unwrap_or(OK)
}

/// Returns `status`, a call's status, as an outcome.
pub(super) fn check(status: i32) -> Result<(), i32> {
    if status == OK { Ok(()) } else { Err(status) }
}

/// The maximum frames per slice that a host gets until it sets its own, as
/// Apple's base classes have it.
const DEFAULT_MAX_FRAMES: u32 = 1156;

/// The name of the preset that an instance starts with, and that a state
/// without a name restores.
pub(super) const UNTITLED: &str = "Untitled";

/// The component's instance, as AudioToolbox holds it.
#[repr(C)]
pub(super) struct Instance<P: Plugin> {
    /// What AudioToolbox calls through. It comes first, because the factory
    /// returns the allocation's address as the interface's.
    interface: AudioComponentPlugInInterface,
    /// The component instance that `Open` gave, which listeners and
    /// parameter events name.
    unit: OnceLock<Unit>,
    /// The thread that called `Open`, the instance's main thread.
    opened_on: OnceLock<Opener>,
    engine: OnceLock<Box<Engine<P, Host>>>,
    /// What only the non-real-time selectors touch.
    state: Mutex<State>,
    /// What the render thread reads.
    pub(super) shared: Shared,
    pub(super) listeners: Arc<Listeners>,
    /// Whether the plugin made an editor when the instance opened, so the
    /// component offers a view.
    offers_view: AtomicBool,
    /// How many calls are running on the instance. A `Close` while one runs
    /// leaves the allocation in place, because that call still holds it.
    calls: AtomicU32,
}

/// The thread that opened an instance.
#[derive(Debug, Clone, Copy)]
struct Opener {
    thread: ThreadId,
    /// Whether it is the process's main thread.
    is_main: bool,
}

/// One bus, as the host set it up.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bus {
    pub(super) format: Format,
    /// Whether the host asked the component to keep buffers of its own for
    /// the bus.
    pub(super) allocate: bool,
}

/// What only the non-real-time selectors touch, behind one lock.
#[derive(Debug)]
pub(super) struct State {
    /// The input bus, for a plugin that has inputs.
    pub(super) input: Bus,
    pub(super) output: Bus,
    /// The present preset as the host last set it, or as the class info
    /// that it restored last named it: its name, which the class info
    /// carries, and its number, -1 for one of the user's own.
    pub(super) preset: String,
    pub(super) preset_number: i32,
    /// How many times the instance had named a preset when the host last
    /// set the present preset. After a preset that loads from the page or
    /// MIDI, a save of the user's preset, or a rename of the current one,
    /// the current preset is the present one instead.
    pub(super) named_at: u64,
    /// The host's callbacks for its tempo and transport, as the bytes of the
    /// `HostCallbackInfo` that it set.
    pub(super) host_callbacks: [u8; size_of::<HostCallbackInfo>()],
}

/// What the render thread reads, without waiting.
pub(super) struct Shared {
    /// Whether the host has initialized the instance.
    pub(super) initialized: AtomicBool,
    /// The maximum frames per slice.
    pub(super) max_frames: AtomicU32,
    /// Whether the host bypasses a plugin that has no bypass parameter.
    pub(super) bypass: AtomicBool,
    /// Whether the host renders offline, as it does for a bounce.
    pub(super) offline: AtomicBool,
    /// The first error that a render returned since the host last read it.
    pub(super) last_error: AtomicI32,
    /// Where the input comes from.
    pub(super) source: Swap<Source>,
    /// The render notifications that the host added.
    pub(super) notifies: Swap<Vec<Notify>>,
    /// The MIDI that waits for the next render.
    pub(super) midi: Queue,
    /// The protocol that the host set last for its own MIDI, as CoreMIDI
    /// numbers it, or 0 before it sets one.
    pub(super) host_protocol: AtomicI32,
    /// The host's protocol as `Initialize` latched it.
    pub(super) latched_protocol: AtomicI32,
    /// The host's MIDI output callbacks.
    pub(super) midi_callbacks: Swap<Callbacks>,
    /// The messages of the plugin's MIDI out that were lost: those that a
    /// list can't carry, a SysEx that a join dropped, and those of a list
    /// whose callback returned an error.
    pub(super) midi_out_lost: AtomicU64,
    /// Set by a reset, so the next render forgets what the MIDI out keeps
    /// from block to block.
    pub(super) reset_midi_out: AtomicBool,
    /// The renders that have held the buffers, and those of them that have
    /// finished, so a set of a MIDI output callback can wait for one that
    /// is under way.
    pub(super) renders_started: AtomicU64,
    pub(super) renders_finished: AtomicU64,
    /// Each SysEx that the SysEx selector dropped because it was too long,
    /// counted until the next render tells the engine.
    pub(super) dropped_sysex: AtomicU32,
    /// The render's buffers, made at `Initialize`.
    pub(super) buffers: AudioSlot<Option<Buffers>>,
    /// The thread whose render holds the buffers, as
    /// [`render::this_thread`](super::render::this_thread) names it, or 0.
    pub(super) render_thread: AtomicUsize,
}

// The parts of an instance that AudioToolbox's threads share. The interface
// is AudioToolbox's own, and the engine checks itself.
const _: () = {
    const fn shared<T: Send + Sync>() {}
    shared::<Shared>();
    shared::<Mutex<State>>();
    shared::<Listeners>();
    shared::<OnceLock<Unit>>();
};

impl Shared {
    /// Keeps `error` as the last render error, unless one is waiting for the
    /// host to read already.
    pub(super) fn render_failed(&self, error: i32) {
        let _kept =
            self.last_error
                .compare_exchange(OK, error, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// A call that is running on an instance, counted until it drops.
pub(super) struct Entered<'a>(&'a AtomicU32);

impl Drop for Entered<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl<P: Plugin> Instance<P> {
    fn new() -> Instance<P> {
        let width = const { default_width::<P>() };
        let bus = |channels: usize| Bus {
            format: Format::new(channels),
            allocate: true,
        };
        Instance {
            interface: AudioComponentPlugInInterface {
                Open: open::<P>,
                Close: close::<P>,
                Lookup: selectors::lookup::<P>,
                reserved: std::ptr::null_mut(),
            },
            unit: OnceLock::new(),
            opened_on: OnceLock::new(),
            engine: OnceLock::new(),
            state: Mutex::new(State {
                input: bus(width.inputs),
                output: bus(width.outputs),
                preset: UNTITLED.to_owned(),
                preset_number: -1,
                named_at: 0,
                host_callbacks: [0; _],
            }),
            shared: Shared {
                initialized: AtomicBool::new(false),
                max_frames: AtomicU32::new(DEFAULT_MAX_FRAMES),
                bypass: AtomicBool::new(false),
                offline: AtomicBool::new(false),
                last_error: AtomicI32::new(OK),
                source: Swap::new(Source::None),
                notifies: Swap::new(Vec::new()),
                midi: Queue::new(),
                host_protocol: AtomicI32::new(0),
                latched_protocol: AtomicI32::new(0),
                midi_callbacks: Swap::new(Callbacks::default()),
                midi_out_lost: AtomicU64::new(0),
                reset_midi_out: AtomicBool::new(false),
                renders_started: AtomicU64::new(0),
                renders_finished: AtomicU64::new(0),
                dropped_sysex: AtomicU32::new(0),
                buffers: AudioSlot::new(None),
                render_thread: AtomicUsize::new(0),
            },
            listeners: Arc::new(Listeners::default()),
            offers_view: AtomicBool::new(false),
            calls: AtomicU32::new(0),
        }
    }

    /// Returns the instance behind `this`.
    ///
    /// # Safety
    ///
    /// `this` is a pointer that [`factory`] returned, which the host has not
    /// closed, and AudioToolbox passes it only while the instance lives.
    pub(super) unsafe fn of<'a>(this: NonNull<c_void>) -> &'a Instance<P> {
        // SAFETY: the caller's contract. The allocation is an `Instance<P>`,
        // whose first field is the interface that the pointer names.
        unsafe { this.cast::<Instance<P>>().as_ref() }
    }

    /// The plugin's engine, from `Open` on.
    pub(super) fn engine(&self) -> Option<&Engine<P, Host>> {
        self.engine.get().map(|engine| &**engine)
    }

    /// The component instance that `Open` gave.
    pub(super) fn unit(&self) -> Option<Unit> {
        self.unit.get().copied()
    }

    /// The state that only the non-real-time selectors touch.
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the host has initialized the instance.
    pub(super) fn is_initialized(&self) -> bool {
        self.shared.initialized.load(Ordering::Acquire)
    }

    /// Whether the component offers a view of the plugin's editor.
    pub(super) fn offers_view(&self) -> bool {
        self.offers_view.load(Ordering::Acquire)
    }

    /// Notifies the listeners of `property` that it changed in `scope` and
    /// `element`. Never while holding a lock that a listener's read of the
    /// property would take.
    pub(super) fn notify(&self, property: Property, scope: u32, element: u32) {
        if let Some(unit) = self.unit() {
            self.listeners.notify(unit, property.id(), scope, element);
        }
    }

    /// Counts a call as running on the instance until the guard drops.
    pub(super) fn enter(&self) -> Entered<'_> {
        self.calls.fetch_add(1, Ordering::AcqRel);
        Entered(&self.calls)
    }

    /// Runs a selector's body and returns its status. A panic in the body,
    /// or an instance that `Open` didn't build, returns `refused`, and a
    /// panic counts as a fault.
    pub(super) fn call(
        &self,
        refused: i32,
        body: impl FnOnce(&Engine<P, Host>) -> Result<(), i32>,
    ) -> i32 {
        let _entered = self.enter();
        match self.engine() {
            Some(engine) => status(engine.guard(Err(refused), || body(engine))),
            None => refused,
        }
    }

    /// Runs the body of a selector that needs the instance's main thread, as
    /// [`call`](Self::call) does. Called on another thread when that main
    /// thread is the process's, the body runs there and this thread waits
    /// (`../main_thread.rs`). A body that the main thread doesn't start in time
    /// never runs, and the call is refused with
    /// `kAudioUnitErr_CannotDoInCurrentContext`.
    pub(super) fn call_main(
        &self,
        refused: i32,
        body: impl FnOnce(&Engine<P, Host>) -> Result<(), i32>,
    ) -> i32 {
        let elsewhere = self
            .opened_on
            .get()
            .is_some_and(|opener| opener.is_main && opener.thread != std::thread::current().id());
        if !elsewhere {
            return self.call(refused, body);
        }
        // Counted here too, so a `Close` while this thread waits leaves the
        // instance in place.
        let _entered = self.enter();
        main_thread::run(|| self.call(refused, body))
            .unwrap_or(kAudioUnitErr_CannotDoInCurrentContext)
    }

    /// Sets the maximum frames per slice, which may be at most Hapto's
    /// [`MAX_FRAMES`]. The count it has may always be set again, and another
    /// one only while uninitialized. Returns whether it changed.
    pub(super) fn set_max_frames(&self, frames: u32) -> Result<bool, i32> {
        if frames == self.shared.max_frames.load(Ordering::Acquire) {
            return Ok(false);
        }
        if self.is_initialized() {
            return Err(kAudioUnitErr_Initialized);
        }
        if frames == 0 || frames as usize > MAX_FRAMES {
            return Err(kAudioUnitErr_InvalidPropertyValue);
        }
        self.shared.max_frames.store(frames, Ordering::Release);
        Ok(true)
    }

    /// Returns whether the plugin is bypassed: its own bypass parameter if it
    /// declares one, or else the component's own pass-through.
    pub(super) fn bypassed(&self, set: &ParamSet) -> bool {
        match set.bypass() {
            Some(id) => set.value(id) >= 0.5,
            None => self.shared.bypass.load(Ordering::Acquire),
        }
    }

    /// Bypasses the plugin, or takes it out of bypass, through its own
    /// bypass parameter if it declares one. Returns whether that changed
    /// anything.
    pub(super) fn set_bypass(&self, engine: &Engine<P, Host>, on: bool) -> bool {
        let set = engine.set();
        if self.bypassed(set) == on {
            return false;
        }
        match set.bypass() {
            Some(bypass) => {
                engine.host_write(bypass, if on { 1.0 } else { 0.0 });
                // The host's own controls for the parameter follow it.
                if let Some(unit) = self.unit() {
                    parameter_changed(unit, set.host_id(bypass));
                }
            }
            None => self.shared.bypass.store(on, Ordering::Release),
        }
        // Coming out of bypass starts the plugin afresh, as Apple's base
        // classes reset it.
        if !on && self.is_initialized() {
            engine.request_reset();
        }
        true
    }
}

/// Returns a new instance of `P`'s component, as the factory that
/// [`export_au!`](crate::export_au) exports does, or null if it can't be
/// made. AudioToolbox calls it once for each instance, and the instance's
/// `Close` frees it.
pub fn factory<P: Plugin>() -> *mut c_void {
    guard(std::ptr::null_mut(), || {
        Box::into_raw(Box::new(Instance::<P>::new())).cast()
    })
}

/// Builds the plugin's engine, on the thread that opens the instance, which
/// becomes its main thread, and starts the timer that ticks it there.
///
/// # Safety
///
/// AudioToolbox calls it once, with the pointer that the factory returned.
/// If it fails, the allocation is freed here, as Apple's base classes free
/// theirs, and AudioToolbox calls nothing more on it.
unsafe extern "C-unwind" fn open<P: Plugin>(
    this: NonNull<c_void>,
    unit: AudioComponentInstance,
) -> i32 {
    // SAFETY: the factory's pointer, still open.
    let instance = unsafe { Instance::<P>::of(this) };
    let opened = guard(false, || {
        let unit = Unit::new(unit);
        let _ = instance.unit.set(unit);
        let _ = instance.opened_on.set(Opener {
            thread: std::thread::current().id(),
            is_main: MainThreadMarker::new().is_some(),
        });
        let host = Host::new(unit, Arc::clone(&instance.listeners));
        // The engine goes into the instance before the timer starts, because
        // each tick reaches the engine at that address.
        if instance.engine.set(Engine::new(Some(host))).is_err() {
            return false;
        }
        if let Some(engine) = instance.engine() {
            // Asked here, on the instance's main thread, so a host may ask on
            // any thread whether the component offers a view.
            let offers = engine.main().is_some_and(|main| engine.keep_editor(&main));
            instance.offers_view.store(offers, Ordering::Release);
            engine.start_timer(TimerSource::Thread);
        }
        true
    });
    if opened {
        OK
    } else {
        // SAFETY: the factory boxed the allocation, and AudioToolbox calls
        // nothing more on an instance whose `Open` failed.
        let instance = unsafe { Box::from_raw(this.cast::<Instance<P>>().as_ptr()) };
        guard((), move || drop(instance));
        kAudioUnitErr_FailedInitialization
    }
}

/// Releases the engine and frees the allocation.
///
/// A `Close` that arrives while another call runs, from inside that call or
/// on another thread, releases the engine and leaves the allocation in place,
/// because that call still holds it.
///
/// # Safety
///
/// AudioToolbox calls it once, with the pointer that the factory returned,
/// and calls nothing on the instance afterwards.
unsafe extern "C-unwind" fn close<P: Plugin>(this: NonNull<c_void>) -> i32 {
    // SAFETY: the factory's pointer, which AudioToolbox passes until this
    // call, the last.
    let instance = unsafe { Instance::<P>::of(this) };
    if instance.calls.load(Ordering::Acquire) > 0 {
        guard((), || {
            if let Some(engine) = instance.engine() {
                // The engine and the allocation both stay, whatever the
                // release returns.
                let _ = engine.release();
            }
        });
        return OK;
    }
    // SAFETY: the factory boxed the allocation, and no call holds it now.
    let mut instance = unsafe { Box::from_raw(this.cast::<Instance<P>>().as_ptr()) };
    guard((), move || {
        if let Some(engine) = instance.engine.take() {
            match engine.release() {
                Release::Free => drop(engine),
                // A tick, or the plugin on its own thread, may still reach the
                // engine, which then never frees.
                Release::Leak => std::mem::forget(engine),
            }
        }
        drop(instance);
    });
    OK
}
