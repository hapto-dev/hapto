//! The component: one object that is both the audio processor and the edit
//! controller, a shell over the plugin's [`Engine`] that adds the SDK's
//! shape.
//!
//! Threads, as the SDK states them: `process` runs on the audio thread,
//! `setProcessing` on the audio or the UI thread, everything else on the UI
//! thread. The SDK does not say where a host creates the component, so the
//! plugin is built at `initialize`, which starts the component's life; a
//! call made before it answers `kNotInitialized`. The thread that calls
//! `initialize` becomes the main thread, and the threading rule on
//! [`Engine`] does the rest.
//!
//! A `process` call with `numSamples` 0 is the SDK's flush of parameters,
//! which a host makes while it does not process, with buses or without. Its
//! parameter changes land, as any block's do. Its MIDI, the events and the
//! controllers that come through proxies alike, is put in order and upgraded
//! at once. It then waits, and plays at frame 0 of the next call with
//! samples, before that call's own MIDI. The processor does not run and
//! nothing goes out. While inactive, a flush's parameters land and its MIDI
//! is dropped. The SDK names no thread for a flush, so one may come on the UI
//! thread while processing is off, and the engine takes the audio side
//! without waiting, as for any block.
//!
//! Open: a note-on in a flush that a stop follows plays after the stop's
//! reset, so a host that relied on the reset to end it leaves it sounding.

use std::ffi::c_void;
use std::ptr::NonNull;
#[cfg(any(test, feature = "test-host"))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, OnceLock};

use ::vst3::Steinberg::Linux::IRunLoop;
use ::vst3::Steinberg::Vst::{
    BusDirection, BusDirections_, BusInfo, BusInfo_::BusFlags_, BusType, BusTypes_,
    IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentHandler2,
    IComponentHandler2Trait, IComponentHandler3, IComponentHandlerTrait, IComponentTrait,
    IEditController, IMidiLearn2, IMidiMapping, IMidiMapping2, INoteExpressionController,
    IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, IProcessContextRequirements,
    IProcessContextRequirements_::Flags_::kNeedTransportState, IProcessContextRequirementsTrait,
    IUnitInfo, IoMode, MediaType, MediaTypes_, NoteOnOrchestralArticulation, ParamID,
    ProcessContext_::StatesAndFlags_, ProcessData, ProcessModes_, ProcessSetup as VstSetup,
    RestartFlags_, RoutingInfo, SpeakerArrangement, SymbolicSampleSizes_, kInfiniteTail, kNoTail,
};
use ::vst3::Steinberg::{
    FIDString, FUnknown, IBStream, IPluginBaseTrait, TBool, TUID, int32, kInternalError,
    kInvalidArgument, kNotImplemented, kNotInitialized, kResultFalse, kResultOk, kResultTrue,
    tresult, uint32,
};
use ::vst3::{Class, ComPtr, ComRef, ComWrapper, Interface};
use hapto_ci::Offer;
use hapto_learn::Learn;
use hapto_midi::{Articulations, Group};
use hapto_params::{HostEvent, ParamDecl, ParamId, ParamSet, audio_thread};

mod articulations;
mod attribute;
mod buses;
mod controller;
mod expression;
mod mapping;
pub(super) mod midi;
pub(super) mod midi_out;
mod pool;
mod profiles;
mod program;

use super::view;

use super::stream::{read_all, write_all};
use super::text::copy_utf16;
use crate::boundary::{AudioSlot, guard};
use crate::engine::timer::Source;
use crate::engine::{
    Engine, HostLink, MAX_SKIPPED_QUEUES, MidiIn, Outcome, Points, Release, Restart, Setup,
    TAIL_INFINITE, TAIL_NONE, takes_part_in_midi_ci,
};
use crate::faults::{Fault, Faults, report_line};
use crate::layout::Width;
use crate::{Category, MAX_STATE_BYTES, Plugin, first_width, widths};
use buses::{arrangement, bus_channels, channels_of, has_input, set_silence_flags, silence};
use profiles::Told;

// The engine's tail answers are the SDK's.
const _: () = assert!(kNoTail == TAIL_NONE && kInfiniteTail == TAIL_INFINITE);

/// The host's component handler, as the engine reaches it, with the pool
/// whose proxies the host routes MIDI 2.0 controllers to.
#[derive(Clone)]
pub(crate) struct Handler {
    /// The host's own handler.
    host: ComPtr<IComponentHandler>,
    pool: Arc<pool::Pool>,
}

impl Handler {
    /// Returns the host's handler as `IComponentHandler3`, whose menus the
    /// editor's views offer, if the host offers it.
    pub(crate) fn menu_handler(&self) -> Option<ComPtr<IComponentHandler3>> {
        self.host.cast()
    }
}

impl HostLink for Handler {
    /// A host may have read the latency before activating, as JUCE's
    /// hosting does, so `setActive` tells it of a change.
    const ACTIVATION_TELLS_LATENCY: bool = false;
    /// `process` brings the host's parameter changes as queues.
    const QUEUES: bool = true;
    /// The host reads them through `NoteOnOrchestralArticulation::IInfo`.
    const READS_ARTICULATIONS: bool = true;
    /// VST3 lists no profiles, so the component lists what they claim
    /// through its other interfaces instead.
    const READS_PROFILES: bool = true;
    /// A VST3 host handles MIDI-CI for its plugins, which state what they
    /// support through VST3's interfaces instead. Only a test host may ask
    /// for a component that replies itself ([`Component::wrap_in_band`]).
    const ANSWERS_MIDI_CI: bool = false;

    fn tell(&self, set: &ParamSet, event: HostEvent) {
        // SAFETY: `self` holds a reference, so the host's handler is alive.
        // The engine calls this only on the main thread (inside a tick,
        // `terminate` or `setComponentHandler`), where the SDK lets a plugin
        // call `IComponentHandler`. The engine holds no borrow the host could
        // reach back into.
        unsafe {
            match event {
                HostEvent::Begin(id) => self.host.beginEdit(set.host_id(id)),
                HostEvent::Value { id, normalized } => {
                    self.host.performEdit(set.host_id(id), normalized)
                }
                HostEvent::End(id) => self.host.endEdit(set.host_id(id)),
            };
        }
    }

    fn restart(&self, restart: Restart) {
        let mut flags = 0;
        if restart.values {
            flags |= RestartFlags_::kParamValuesChanged;
        }
        if restart.latency {
            flags |= RestartFlags_::kLatencyChanged;
        }
        if restart.controllers {
            flags |= RestartFlags_::kMidiCCAssignmentChanged;
        }
        // VST3 has no flag for its articulation info, so the flags name both
        // the note expressions, which carry a note's articulation, and the
        // key switches, VST3's older articulations, for a host that reads
        // either again.
        if restart.articulations {
            flags |= RestartFlags_::kNoteExpressionChanged | RestartFlags_::kKeyswitchChanged;
        }
        if restart.note_expressions {
            flags |= RestartFlags_::kNoteExpressionChanged;
        }
        // SAFETY: as in `tell`: a live handler, called on the main thread
        // inside a tick or `setActive`, with no borrow held.
        unsafe { self.host.restartComponent(flags) };
    }

    /// `IComponentHandler2::setDirty`, for a host whose handler has it.
    fn state_changed(&self) {
        if let Some(handler) = self.host.cast::<IComponentHandler2>() {
            // SAFETY: as in `tell`: the handler the cast answered is live
            // while `handler` holds its reference, and this is the main
            // thread, inside a tick, with no borrow held.
            unsafe { handler.setDirty(1) };
        }
    }

    /// Brings the pool in line with learn, so the host reads the list of
    /// MIDI 2.0 controllers again whenever a slot changed.
    fn sync_controllers(&self, learn: &Learn, faults: &Faults) -> bool {
        let changed = self.pool.sync(learn);
        if changed.newly_full {
            faults.record(Fault::PoolFull);
        }
        changed.slots
    }

    fn profiles_changed<P: Plugin>(
        before: &[Offer],
        now: &[Offer],
        played_before: &[[Articulations; 16]],
        played_now: &[[Articulations; 16]],
    ) -> Restart {
        profiles::changed::<P>(Told::new(before, played_before), Told::new(now, played_now))
    }

    fn claims(offers: &[Offer]) -> bool {
        profiles::claims(offers)
    }
}

/// What ticks an instance, from `initialize` to release.
pub(crate) enum Clock {
    /// Only the test host's own calls.
    #[cfg(any(test, feature = "test-host"))]
    ByHand,
    /// A timer from this source.
    Timer(Source),
    /// A run loop that `initialize` looks for, because the host passed the
    /// factory none: the one that `initialize`'s context offers, or else the
    /// ones that editors' frames offer.
    AtInitialize,
}

impl Clock {
    /// Returns this system's clock, given the run loop that the host passed
    /// the factory, if it passed one.
    pub(crate) fn of_system(run_loop: Option<ComPtr<IRunLoop>>) -> Clock {
        if cfg!(target_os = "linux") {
            Clock::of_run_loop(run_loop)
        } else {
            Clock::Timer(Source::Thread)
        }
    }

    /// Returns the clock of a host that passes its run loop, as a Linux host
    /// does, given the one that it passed the factory, if it passed one.
    pub(crate) fn of_run_loop(run_loop: Option<ComPtr<IRunLoop>>) -> Clock {
        run_loop.map_or(Clock::AtInitialize, |run_loop| {
            Clock::Timer(Source::RunLoop(run_loop))
        })
    }
}

/// A plugin as one VST3 component: a shell over its engine.
pub(crate) struct Component<P: Plugin> {
    /// Built at `initialize`.
    engine: OnceLock<Owned<P>>,
    /// What ticks the instance once `initialize` has built it.
    clock: Clock,
    /// The address of the component's own `IEditController`, set as it is
    /// made ([`wrap`](Self::wrap)), with no reference of its own: what a
    /// view takes a reference to the component through.
    this: OnceLock<usize>,
    /// The notes that the host gave ids, kept across blocks for their note
    /// expressions. The audio thread holds them in a block, and an activation
    /// clears them.
    notes: AudioSlot<midi::Notes>,
    /// What sending the plugin's MIDI keeps across blocks, the notes it sent
    /// under a host's id and its SysEx room. The audio thread holds it in a
    /// block, and an activation clears it.
    midi_out: AudioSlot<midi_out::Out>,
    /// The proxies that carry the MIDI 2.0 assignable controllers that learn
    /// listens to, which the main thread binds and the audio thread reads.
    /// The host's handler shares it, so each tick brings it in line.
    pool: Arc<pool::Pool>,
    /// The event buses that the host has active, one bit for each group's
    /// bus, the inputs' and then the outputs'. Each starts active, as its
    /// flags say.
    active: [AtomicU16; 2],
    /// Whether the plugin replies to MIDI-CI in-band now, or `None` for a
    /// component that never does, as every host but the test host makes.
    #[cfg(any(test, feature = "test-host"))]
    in_band: Option<AtomicBool>,
}

/// The event buses that a block reads or writes in one direction, one bit
/// for each group's bus.
#[derive(Debug, Clone, Copy)]
pub(in crate::vst3) struct Buses(u16);

impl Buses {
    /// Returns the buses of a plugin's first `groups` groups.
    pub(in crate::vst3) fn of(groups: u8) -> Buses {
        let declared = u16::MAX
            .checked_shr(16_u32.saturating_sub(u32::from(groups)))
            .unwrap_or(0);
        Buses(declared)
    }

    /// Returns whether it holds the bus of `group`.
    fn carry(self, group: u8) -> bool {
        1_u16
            .checked_shl(u32::from(group))
            .is_some_and(|bit| self.0 & bit != 0)
    }
}

/// The engine's box, freed in the component's `Drop` when the engine says
/// it may be, leaked otherwise. A timer's tick holds the same address.
struct Owned<P: Plugin>(NonNull<Engine<P, Handler>>);

// SAFETY: the pointer stands in for a `Box<Engine>`, which is `Send` and
// `Sync` (the engine checks it of itself).
unsafe impl<P: Plugin> Send for Owned<P> {}
// SAFETY: as above.
unsafe impl<P: Plugin> Sync for Owned<P> {}

impl<P: Plugin> Class for Component<P> {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IEditController,
        IMidiMapping,
        IMidiMapping2,
        IMidiLearn2,
        INoteExpressionController,
        IProcessContextRequirements,
        NoteOnOrchestralArticulation::IInfo,
        IUnitInfo,
    );
}

impl<P: Plugin> Component<P> {
    /// Makes a component whose plugin `initialize` builds, as a COM object,
    /// and then ticks as `clock` says.
    ///
    /// A plugin that declares a bus the exporter cannot arrange fails to
    /// build here, as in [`export_vst3!`](crate::export_vst3).
    pub(crate) fn wrap(clock: Clock) -> ComWrapper<Self> {
        Self::wrap_as(clock, false)
    }

    /// Makes a component as [`wrap`](Self::wrap) does, but one whose plugin
    /// replies to MIDI-CI itself, in the SysEx of its event buses, until
    /// [`set_in_band`](Self::set_in_band) turns that off. No VST3 host asks
    /// for that, so only the test host makes one.
    ///
    /// A plugin that sends no MIDI then has an event output bus for its first
    /// group, which carries the replies.
    #[cfg(any(test, feature = "test-host"))]
    pub(crate) fn wrap_in_band(clock: Clock) -> ComWrapper<Self> {
        Self::wrap_as(clock, true)
    }

    fn wrap_as(clock: Clock, in_band: bool) -> ComWrapper<Self> {
        const { super::check_layouts(widths::<P>()) };
        // A plugin that takes no part in MIDI-CI has no replies to send.
        let in_band = in_band && takes_part_in_midi_ci::<P>();
        let component = ComWrapper::new(Component {
            engine: OnceLock::new(),
            clock,
            this: OnceLock::new(),
            notes: AudioSlot::new(midi::Notes::new()),
            midi_out: AudioSlot::new(midi_out::Out::new(groups_out::<P>(in_band), in_band)),
            pool: Arc::new(pool::Pool::new(if P::INFO.midi_input {
                P::INFO.midi_groups
            } else {
                0
            })),
            active: [AtomicU16::new(u16::MAX), AtomicU16::new(u16::MAX)],
            #[cfg(any(test, feature = "test-host"))]
            in_band: in_band.then(|| AtomicBool::new(true)),
        });
        if let Some(this) = component.as_com_ref::<IEditController>() {
            let _ = component.this.set(this.as_ptr() as usize);
        }
        component
    }

    /// Sets whether the plugin of a component that
    /// [`wrap_in_band`](Self::wrap_in_band) made replies to MIDI-CI in-band,
    /// and returns whether the component is one. A host sets it while the
    /// component is inactive, because it can change the event output buses.
    #[cfg(any(test, feature = "test-host"))]
    pub(crate) fn set_in_band(&self, on: bool) -> bool {
        match &self.in_band {
            Some(in_band) => {
                in_band.store(on, Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Returns whether [`wrap_in_band`](Self::wrap_in_band) made the
    /// component, so its plugin can reply to MIDI-CI in-band.
    #[cfg(any(test, feature = "test-host"))]
    pub(crate) fn may_reply(&self) -> bool {
        self.in_band.is_some()
    }

    /// Returns whether the plugin replies to MIDI-CI in-band now, or `None`
    /// for a component that never does.
    fn in_band(&self) -> Option<bool> {
        #[cfg(any(test, feature = "test-host"))]
        {
            let in_band = self.in_band.as_ref();
            in_band.map(|in_band| in_band.load(Ordering::Relaxed))
        }
        #[cfg(not(any(test, feature = "test-host")))]
        None
    }

    /// Returns how many of the plugin's groups have an event output bus.
    fn groups_out(&self) -> u8 {
        groups_out::<P>(self.in_band() == Some(true))
    }

    /// Makes the engine, whose plugin may reply to MIDI-CI in-band only in a
    /// component that [`wrap_in_band`](Self::wrap_in_band) made.
    fn new_engine(&self) -> Box<Engine<P, Handler>> {
        #[cfg(any(test, feature = "test-host"))]
        if self.in_band.is_some() {
            return Engine::new_in_band(None);
        }
        Engine::new(None)
    }

    /// A reference to this component, as its own `IEditController`.
    fn this(&self) -> Option<ComPtr<IEditController>> {
        let this = *self.this.get()?;
        // SAFETY: the address is this component's own `IEditController`,
        // set as `wrap` made it, and the component is alive while `&self`
        // is. `to_com_ptr` adds the reference the result holds.
        unsafe { ComRef::from_raw(this as *mut IEditController) }.map(|this| this.to_com_ptr())
    }

    /// The engine, once `initialize` built it.
    pub(crate) fn engine(&self) -> Option<&Engine<P, Handler>> {
        // SAFETY: the box came from `Box::leak` in `initialize`, and only
        // `Drop` frees it, so it is live while `&self` is, and only ever
        // shared.
        self.engine.get().map(|owned| unsafe { owned.0.as_ref() })
    }

    /// Whether the engine's processor came with learn's audio side; `None`
    /// before `initialize` or with no processor.
    #[cfg(test)]
    pub(crate) fn holds_learn_audio(&self) -> Option<bool> {
        self.engine()?.holds_learn_audio()
    }

    /// The main bus layout: the engine's, or the first declared before
    /// `initialize`.
    fn layout(&self) -> Width {
        self.engine()
            .map_or(const { first_width::<P>() }, Engine::layout)
    }

    /// Runs an entry point's body, answering `refused` if it panics: inside
    /// the engine's guard once `initialize` built it, so the instance counts
    /// the fault, and inside the process's before.
    fn guard<R>(&self, refused: R, body: impl FnOnce() -> R) -> R {
        match self.engine() {
            Some(engine) => engine.guard(refused, body),
            None => guard(refused, body),
        }
    }

    /// As [`guard`](Self::guard), holding a reference to the component for
    /// the body's length: for a call whose body may reach the host, which may
    /// release its last reference from inside it.
    ///
    /// The one held here is then the last. Dropping it would free the
    /// component under its own call, which Rust's aliasing rules forbid, so
    /// the engine goes now and the component's own few bytes never.
    fn guard_held(&self, body: impl FnOnce() -> tresult) -> tresult {
        let held = self.this();
        let answer = self.guard(kInternalError, body);
        if let Some(held) = held
            && only_holder(&held)
        {
            self.retire();
            std::mem::forget(held);
        }
        answer
    }

    /// Lets the engine go, once: nothing reads it through this component
    /// after.
    fn retire(&self) {
        guard((), || {
            let Some(owned) = self.engine.get() else {
                return;
            };
            // SAFETY: as in `engine`: the box is live until freed below.
            let engine = unsafe { owned.0.as_ref() };
            // In `drop` the reference count is 0, so a handler that held the
            // component inside a call would free it a second time.
            engine.disconnect();
            if engine.release() == Release::Free {
                // SAFETY: the box came from `Box::leak` in `initialize` and
                // is freed once, here. `release` said nothing reaches it any
                // more: this is the main thread, outside any tick, and the
                // timer whose tick held its address is dropped.
                drop(unsafe { Box::from_raw(owned.0.as_ptr()) });
            }
        });
    }

    /// How many faults the instance has had, on every thread; none before
    /// `initialize`.
    #[cfg(any(test, feature = "test-host"))]
    pub(crate) fn faults(&self) -> u64 {
        self.engine().map_or(0, Engine::faults)
    }

    /// The engine's running timer's handle.
    #[cfg(test)]
    pub(crate) fn timer_handle(&self) -> Option<crate::engine::timer::Handle> {
        self.engine().and_then(Engine::timer_handle)
    }

    /// Starts the engine's timer from `source`, as a shell does when a host
    /// gives it a run loop.
    #[cfg(test)]
    pub(crate) fn start_timer(&self, source: Source) {
        self.engine().expect("initialized").start_timer(source);
    }

    /// Every automation point the last block carried, and how many it had
    /// no room for.
    #[cfg(test)]
    pub(crate) fn carried(&self) -> (Vec<crate::engine::Point>, u64) {
        self.engine().expect("initialized").carried()
    }

    /// Returns what `read` makes of the last block's MIDI, decoded as its
    /// processor read it, or `None` before `initialize` or while inactive.
    #[cfg(test)]
    pub(crate) fn heard<T>(&self, read: impl FnOnce(hapto_midi::Midi<'_>) -> T) -> Option<T> {
        self.engine()?.heard(read)
    }

    /// Returns how many of the plugin's messages VST3 had no event for, or
    /// the host refused, since the component was made.
    #[cfg(test)]
    pub(crate) fn lost_out(&self) -> u64 {
        self.midi_out.hold().lost()
    }

    /// Starts what ticks the instance, as its clock says, on its main
    /// thread. `context` is the one that the host passed `initialize`.
    fn start_clock(&self, engine: &Engine<P, Handler>, context: Option<ComRef<'_, FUnknown>>) {
        match &self.clock {
            #[cfg(any(test, feature = "test-host"))]
            Clock::ByHand => {}
            Clock::Timer(source) => engine.start_timer(source.clone()),
            Clock::AtInitialize => match context.and_then(|context| context.cast::<IRunLoop>()) {
                Some(run_loop) => engine.start_timer(Source::RunLoop(run_loop)),
                None => {
                    report_line(&format!(
                        "hapto: {}: the host passed the plugin no run loop, so the plugin \
                         ticks only while its editor is open.",
                        P::INFO.name
                    ));
                    engine.tick_from_frames();
                }
            },
        }
    }

    /// Runs one main-thread tick, as `Engine::idle` does. For the test host.
    #[cfg(any(test, feature = "test-host"))]
    pub(crate) fn tick(&self) {
        if let Some(engine) = self.engine() {
            engine.idle();
        }
    }

    /// The tick exactly as the timer holds it; for tests that release the
    /// component inside one.
    #[cfg(test)]
    pub(crate) fn ticker(&self) -> crate::engine::timer::Tick {
        self.engine().expect("initialized").ticker()
    }

    /// Processes one block's parameter changes, then its MIDI, then its
    /// audio.
    ///
    /// # Safety
    ///
    /// `data` is null, or the host's `ProcessData` for this `process` call,
    /// valid for reads and writes until it returns. Its buses, channel
    /// buffers, parameter changes and events are valid as the VST3 SDK
    /// promises for that call. The host touches none of them meanwhile.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    unsafe fn process_block(&self, data: *mut ProcessData) -> tresult {
        // SAFETY: the caller's contract, and `data` is used only inside this
        // call.
        let Some(data) = (unsafe { data.as_mut() }) else {
            return kInvalidArgument;
        };
        let Some(engine) = self.engine() else {
            return kNotInitialized;
        };
        // SAFETY: the SDK makes `processContext` null or valid for reads until
        // `process` returns.
        let context = unsafe { data.processContext.as_ref() };
        engine.set_song_plays(
            context.is_some_and(|context| context.state & StatesAndFlags_::kPlaying as uint32 != 0),
        );
        let changes = data.inputParameterChanges;
        // A host may move every hidden proxy in a block, before the
        // plugin's own parameters.
        let hidden = midi::proxies::<P>() as usize;
        let writes = |points: &mut Points<'_>| {
            points.pass_over_hidden(hidden);
            // SAFETY: the SDK makes `inputParameterChanges` null or the
            // host's `IParameterChanges`, alive with every queue it hands
            // out until `process` returns. `ComRef` borrows it without a
            // reference for no longer than that.
            if let Some(changes) = unsafe { ComRef::from_raw(changes) } {
                // SAFETY: as above.
                unsafe { read_changes(engine.set(), points, changes) };
            }
        };
        if data.symbolicSampleSize != SymbolicSampleSizes_::kSample32 as int32 {
            // The host's writes still land; the block is refused unplayed.
            // SAFETY: no channel is passed, so none needs to be valid.
            unsafe { engine.process(0, &[], &[], writes, |_| {}, |_| {}) };
            return kResultFalse;
        }
        let events = data.inputEvents;
        // As many queues as the automation's walk reads, plus the proxies.
        let most = engine
            .set()
            .len()
            .saturating_add(hidden)
            .saturating_add(MAX_SKIPPED_QUEUES);
        #[cfg(any(test, feature = "test-host"))]
        if let Some(in_band) = self.in_band() {
            engine.set_midi_ci(in_band);
            engine.set_midi_1_out(true);
        }
        let in_buses = self.event_buses(BusDirections_::kInput as BusDirection);
        let out_buses = self.event_buses(BusDirections_::kOutput as BusDirection);
        let mut notes = self.notes.try_hold();
        let midi = |into: &mut MidiIn<'_>| {
            if !P::INFO.midi_input {
                return;
            }
            // SAFETY: the SDK makes `inputEvents` null or the host's
            // `IEventList`, alive with each SysEx message's bytes until
            // `process` returns. `ComRef` borrows it for no longer than that.
            let events = unsafe { ComRef::from_raw(events) };
            // SAFETY: as above.
            let keep = events.map_or(0, |events| unsafe { midi::event_count(events) });
            // Controllers go first, so at one frame they precede the notes,
            // as in JUCE's wrapper, and they leave the notes their room, so
            // dense controllers drop no note-off.
            // SAFETY: as for the automation above.
            if let Some(changes) = unsafe { ComRef::from_raw(changes) } {
                let groups = P::INFO.midi_groups;
                // SAFETY: as above.
                unsafe { midi::read_controllers(changes, groups, most, keep, &self.pool, into) };
            }
            if let Some(events) = events {
                let declared = P::INFO.note_controllers;
                // SAFETY: as above.
                unsafe {
                    midi::read_events(events, in_buses, declared, notes.as_deref_mut(), into)
                };
            }
        };
        let frames = usize::try_from(data.numSamples).unwrap_or(0);
        let output_events = data.outputEvents;
        let mut sending = self.midi_out.try_hold();
        let sends = self.groups_out() > 0;
        let sent = |packets: &[crate::Event]| {
            if !sends {
                return;
            }
            // SAFETY: the SDK makes `outputEvents` null or the host's
            // `IEventList`, alive until `process` returns. `ComRef` borrows
            // it for no longer than that.
            let list = unsafe { ComRef::from_raw(output_events) };
            if let (Some(list), Some(out)) = (list, sending.as_deref_mut()) {
                let declared = P::INFO.note_controllers;
                // SAFETY: as above.
                unsafe { midi_out::write_events(list, packets, out_buses, declared, out) };
            }
        };
        // SAFETY: the caller's contract: `inputs` and `outputs` are null or
        // hold `numInputs` and `numOutputs` buses for this call, each
        // channel valid for `numSamples` floats. The setup is 32-bit
        // (checked above), as `bus_channels` requires.
        let (inputs, outputs) = unsafe {
            (
                bus_channels(data.inputs, data.numInputs),
                bus_channels(data.outputs, data.numOutputs),
            )
        };
        // SAFETY: as above: each channel holds `frames` floats for this
        // call, and the host touches none of them meanwhile. The engine also
        // asks that any two channels are one buffer or share no float, which
        // the VST3 SDK does not promise but hosts do: a buffer per channel,
        // or an input handed again as its output in place. A host that broke
        // it would get wrong audio, not an unsound access: `Channels` gives
        // no two channels a float in common.
        match unsafe { engine.process(frames, inputs, outputs, writes, midi, sent) } {
            Outcome::Empty => {}
            Outcome::Silent => {
                // SAFETY: as above, as `silence` requires.
                unsafe { silence(data) };
                if P::INFO.category == Category::Effect && engine.awaits_activation() {
                    // `MuseScore` Studio then plays an effect's channel
                    // without the effect. It keeps a refused block's events
                    // for the next one, so an instrument refuses none: it
                    // would start with every note since.
                    return kResultFalse;
                }
            }
            // SAFETY: the host's output buses are valid for the call.
            Outcome::Played(_) => unsafe { set_silence_flags(data, false) },
        }
        kResultOk
    }

    fn param(&self, host_id: ParamID) -> Option<(ParamId, &ParamDecl)> {
        let set = self.engine()?.set();
        let id = set.by_host_id(host_id)?;
        Some((id, set.decl(id)))
    }

    /// Returns which of the event buses in `direction` the host has active.
    fn active(&self, direction: BusDirection) -> Option<&AtomicU16> {
        self.active.get(usize::try_from(direction).ok()?)
    }

    /// Returns the event buses in `direction` that a block reads or writes,
    /// those of the plugin's groups that the host has active.
    fn event_buses(&self, direction: BusDirection) -> Buses {
        let declared = Buses::of(if direction == BusDirections_::kInput as BusDirection {
            P::INFO.midi_groups
        } else {
            self.groups_out()
        });
        let active = self
            .active(direction)
            .map_or(0, |active| active.load(Ordering::Relaxed));
        Buses(declared.0 & active)
    }
}

/// Hands the engine every queue whose id names a parameter, as the host's
/// automation for the block.
///
/// Each point keeps its sample offset, and the queues go in the host's order,
/// until [`Points::walking`] says the walk is over.
///
/// # Safety
///
/// `changes` and every queue it hands out are alive until this call
/// returns, as the SDK promises for the changes `process` receives.
unsafe fn read_changes(
    set: &ParamSet,
    points: &mut Points<'_>,
    changes: ComRef<'_, IParameterChanges>,
) {
    // SAFETY: the caller's contract, for each call below.
    let claimed = usize::try_from(unsafe { changes.getParameterCount() }).unwrap_or(0);
    for index in 0..claimed {
        if !points.walking() {
            break;
        }
        let index = int32::try_from(index).unwrap_or(int32::MAX);
        // SAFETY: as above.
        let Some(queue) = (unsafe { ComRef::from_raw(changes.getParameterData(index)) }) else {
            points.skip();
            continue;
        };
        // SAFETY: as above.
        let Some(id) = set.by_host_id(unsafe { queue.getParameterId() }) else {
            points.skip();
            continue;
        };
        // SAFETY: as above.
        let count = usize::try_from(unsafe { queue.getPointCount() }).unwrap_or(0);
        points.queue(id, count, |point| {
            let point = int32::try_from(point).ok()?;
            let (mut offset, mut value) = (0, 0.0);
            // SAFETY: as above; `offset` and `value` are room for the point.
            let read = unsafe { queue.getPoint(point, &mut offset, &mut value) };
            (read == kResultOk).then(|| (u32::try_from(offset).unwrap_or(0), value))
        });
    }
}

impl<P: Plugin> Drop for Component<P> {
    fn drop(&mut self) {
        self.retire();
    }
}

/// Whether `held` is the only reference to its object: the host released
/// every one of its own. Counted by adding a reference and taking it back,
/// which COM answers with the count. A host calls on its main thread, or on
/// another while it holds a reference of its own.
pub(super) fn only_holder<I: Interface>(held: &ComPtr<I>) -> bool {
    let this = held.as_ptr();
    // SAFETY: `held` keeps the object alive across both calls, and the
    // reference added is taken back at once.
    let count = unsafe {
        let count = I::add_ref(this);
        I::release(this);
        count
    };
    count == 2
}

impl<P: Plugin> std::fmt::Debug for Component<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Component")
            .field("plugin", &P::INFO.name)
            .finish_non_exhaustive()
    }
}

impl<P: Plugin> IPluginBaseTrait for Component<P> {
    unsafe fn initialize(&self, context: *mut FUnknown) -> tresult {
        self.guard(kInternalError, || {
            let mut built = false;
            let owned = self.engine.get_or_init(|| {
                built = true;
                Owned(NonNull::from(Box::leak(self.new_engine())))
            });
            // SAFETY: as in `engine`: the box is live while `&self` is.
            let engine = unsafe { owned.0.as_ref() };
            // A second `initialize` on another thread is refused, and
            // counted.
            if engine.main().is_none() {
                return kResultFalse;
            }
            if built {
                // SAFETY: the SDK's contract: `context` is null or the host's
                // live context during the call. A run loop cast from it gets
                // the reference that the timer keeps.
                let context = unsafe { ComRef::from_raw(context) };
                self.start_clock(engine, context);
            }
            kResultOk
        })
    }

    unsafe fn terminate(&self) -> tresult {
        self.guard_held(|| {
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            let Some(main) = engine.main() else {
                return kResultFalse;
            };
            engine.connect(&main, None);
            kResultOk
        })
    }
}

impl<P: Plugin> IComponentTrait for Component<P> {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        // The component is its own controller: a host asks it for
        // `IEditController` instead.
        kNotImplemented
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kNotImplemented
    }

    /// Counts an audio output bus, and an audio input bus for a plugin with
    /// inputs. For a plugin that takes MIDI it counts an event input bus
    /// for each of its groups, and for one that sends MIDI an event output
    /// bus for each. One that sends none has one while it replies to MIDI-CI
    /// in-band.
    unsafe fn getBusCount(&self, media: MediaType, direction: BusDirection) -> int32 {
        let input = direction == BusDirections_::kInput as BusDirection;
        if media == MediaTypes_::kAudio as MediaType {
            int32::from(!input || has_input::<P>())
        } else if media == MediaTypes_::kEvent as MediaType {
            int32::from(match (input, P::INFO.midi_input) {
                (true, true) => P::INFO.midi_groups,
                (true, false) => 0,
                (false, _) => self.groups_out(),
            })
        } else {
            0
        }
    }

    unsafe fn getBusInfo(
        &self,
        media: MediaType,
        direction: BusDirection,
        index: int32,
        bus: *mut BusInfo,
    ) -> tresult {
        self.guard(kInternalError, || {
            // SAFETY: the SDK's contract: `bus` is null or valid for writing
            // one `BusInfo` until this call returns.
            let Some(bus) = (unsafe { bus.as_mut() }) else {
                return kInvalidArgument;
            };
            // SAFETY: `getBusCount` is this object's own method and reads no
            // pointer, so it has no precondition.
            if !(0..unsafe { self.getBusCount(media, direction) }).contains(&index) {
                return kInvalidArgument;
            }
            let input = direction == BusDirections_::kInput as BusDirection;
            let (channels, name) = if media == MediaTypes_::kAudio as MediaType {
                let layout = self.layout();
                if input {
                    (layout.inputs, String::from("Input"))
                } else {
                    (layout.outputs, String::from("Output"))
                }
            } else {
                // The count keeps the index within the 16 groups.
                let group = Group::from_wire(u8::try_from(index).unwrap_or(0));
                (16, format!("Group {group}"))
            };
            bus.mediaType = media;
            bus.direction = direction;
            bus.channelCount = channels as int32;
            copy_utf16(&name, &mut bus.name);
            // The SDK puts a main bus before any auxiliary one.
            bus.busType = if index == 0 {
                BusTypes_::kMain as BusType
            } else {
                BusTypes_::kAux as BusType
            };
            bus.flags = BusFlags_::kDefaultActive as uint32;
            kResultOk
        })
    }

    unsafe fn getRoutingInfo(&self, _in: *mut RoutingInfo, _out: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }

    /// Accepts each bus that `getBusCount` counts, and keeps whether an
    /// event bus is active, as JUCE's wrapper does. A block then reads no
    /// event from an inactive input and writes none to an inactive output.
    unsafe fn activateBus(
        &self,
        media: MediaType,
        direction: BusDirection,
        index: int32,
        state: TBool,
    ) -> tresult {
        // SAFETY: `getBusCount` is this object's own method and reads no
        // pointer, so it has no precondition.
        if !(0..unsafe { self.getBusCount(media, direction) }).contains(&index) {
            return kInvalidArgument;
        }
        let bit = u32::try_from(index)
            .ok()
            .and_then(|bus| 1_u16.checked_shl(bus))
            .unwrap_or(0);
        if let Some(active) = self.active(direction)
            && media == MediaTypes_::kEvent as MediaType
        {
            if state != 0 {
                active.fetch_or(bit, Ordering::Relaxed);
            } else {
                active.fetch_and(!bit, Ordering::Relaxed);
            }
        }
        kResultOk
    }

    unsafe fn setActive(&self, state: TBool) -> tresult {
        self.guard_held(|| {
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            let active = state != 0;
            if active {
                // The kept notes belong to the last activation.
                self.notes.hold().clear();
                self.midi_out.hold().clear();
            }
            if engine.set_active(active) {
                kResultOk
            } else {
                kResultFalse
            }
        })
    }

    unsafe fn setState(&self, stream: *mut IBStream) -> tresult {
        self.guard(kInternalError, || {
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            // SAFETY: the SDK's contract: `stream` is null or an `IBStream`
            // the host keeps alive until this call returns, as `read_all`
            // requires. A longer block fails the call unread.
            let Some(bytes) = (unsafe { read_all(stream, MAX_STATE_BYTES) }) else {
                return kResultFalse;
            };
            if engine.load_saved(&bytes).is_ok() {
                // A host may set the program it stored with the project next.
                engine.adopt_program();
                kResultOk
            } else {
                kResultFalse
            }
        })
    }

    unsafe fn getState(&self, stream: *mut IBStream) -> tresult {
        self.guard(kInternalError, || {
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            let bytes = engine.save();
            // SAFETY: the SDK's contract: `stream` is null or an `IBStream`
            // the host keeps alive until this call returns, as `write_all`
            // requires.
            if unsafe { write_all(stream, &bytes) } {
                kResultOk
            } else {
                kResultFalse
            }
        })
    }
}

impl<P: Plugin> IAudioProcessorTrait for Component<P> {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        input_count: int32,
        outputs: *mut SpeakerArrangement,
        output_count: int32,
    ) -> tresult {
        self.guard(kInternalError, || {
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            let Some(main) = engine.main() else {
                return kResultFalse;
            };
            let expected_inputs = int32::from(has_input::<P>());
            if input_count != expected_inputs || output_count != 1 || outputs.is_null() {
                return kResultFalse;
            }
            let inputs = if expected_inputs == 1 {
                // SAFETY: the SDK's contract: `inputs` holds `input_count`
                // arrangements, and `input_count` is 1 and `inputs` non-null
                // here.
                match (!inputs.is_null()).then(|| channels_of(unsafe { *inputs })) {
                    Some(Some(channels)) => channels,
                    _ => return kResultFalse,
                }
            } else {
                0
            };
            // SAFETY: the SDK's contract: `outputs` holds `output_count`
            // arrangements, and `output_count` is 1 and `outputs` non-null
            // here.
            let Some(outputs) = channels_of(unsafe { *outputs }) else {
                return kResultFalse;
            };
            if engine.arrange(&main, Width::new(inputs, outputs)) {
                kResultTrue
            } else {
                kResultFalse
            }
        })
    }

    unsafe fn getBusArrangement(
        &self,
        direction: BusDirection,
        index: int32,
        arrangement_out: *mut SpeakerArrangement,
    ) -> tresult {
        self.guard(kInternalError, || {
            // SAFETY: the SDK's contract: `arrangement_out` is null or valid
            // for writing one arrangement until this call returns.
            let Some(out) = (unsafe { arrangement_out.as_mut() }) else {
                return kInvalidArgument;
            };
            let input = direction == BusDirections_::kInput as BusDirection;
            if index != 0 || (input && !has_input::<P>()) {
                return kInvalidArgument;
            }
            let layout = self.layout();
            match arrangement(if input { layout.inputs } else { layout.outputs }) {
                Some(arrangement) => {
                    *out = arrangement;
                    kResultOk
                }
                None => kInvalidArgument,
            }
        })
    }

    unsafe fn canProcessSampleSize(&self, size: int32) -> tresult {
        if size == SymbolicSampleSizes_::kSample32 as int32 {
            kResultTrue
        } else {
            kResultFalse
        }
    }

    unsafe fn getLatencySamples(&self) -> uint32 {
        self.engine().map_or(0, Engine::latency)
    }

    unsafe fn setupProcessing(&self, setup: *mut VstSetup) -> tresult {
        self.guard(kInternalError, || {
            // SAFETY: the SDK's contract: `setup` is null or valid for
            // reading one `ProcessSetup` until this call returns.
            let Some(setup) = (unsafe { setup.as_ref() }) else {
                return kInvalidArgument;
            };
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            if setup.symbolicSampleSize != SymbolicSampleSizes_::kSample32 as int32 {
                return kResultFalse;
            }
            // A negative block size says nothing, as 0 does.
            let max_frames = usize::try_from(setup.maxSamplesPerBlock).unwrap_or(0);
            let Some(setup) = Setup::new(setup.sampleRate, max_frames) else {
                return kInvalidArgument;
            };
            engine.set_setup(setup);
            kResultOk
        })
    }

    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    unsafe fn setProcessing(&self, state: TBool) -> tresult {
        // Either thread, the audio thread included, so a debug build checks
        // it takes no lock. `setParamNormalized` stays unmarked: the SDK
        // puts it on the UI thread.
        let _audio = audio_thread::enter();
        match self.engine() {
            Some(engine) => {
                if state == 0 {
                    engine.stop_processing();
                }
                kResultOk
            }
            None => kNotInitialized,
        }
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        // SAFETY: the SDK's contract for `process`: `data` is null or the
        // host's process data for this call. Its buses and changes are valid
        // until it returns and untouched by the host meanwhile, which is
        // `process_block`'s contract.
        let result = self.guard(kInternalError, || unsafe { self.process_block(data) });
        // SAFETY: as above.
        let mode = unsafe { data.as_ref() }.map(|data| data.processMode);
        if mode == Some(ProcessModes_::kOffline as int32)
            && let Some(engine) = self.engine()
        {
            engine.await_program();
        }
        result
    }

    unsafe fn getTailSamples(&self) -> uint32 {
        self.engine().map_or(kNoTail, Engine::tail)
    }
}

impl<P: Plugin> IProcessContextRequirementsTrait for Component<P> {
    /// The transport's state, which tells a block whether the song plays.
    unsafe fn getProcessContextRequirements(&self) -> uint32 {
        kNeedTransportState as uint32
    }
}

/// Returns how many of plugin `P`'s groups have an event output bus: each of
/// them for a plugin that sends MIDI, and otherwise the first alone while the
/// plugin replies to MIDI-CI `in_band`.
const fn groups_out<P: Plugin>(in_band: bool) -> u8 {
    if P::INFO.midi_output {
        P::INFO.midi_groups
    } else if in_band {
        1
    } else {
        0
    }
}

/// The class id as the SDK's type. `PluginInfo::vst3_class_id` holds a UUID's
/// bytes in the order the UUID is written, and the SDK's `uid` lays them out as
/// each system's VST3 reads a class id: in COM's order on Windows, whose first
/// three fields are little-endian, and as written elsewhere. So a host shows
/// the same UUID on every system, and a session saved on one finds the plugin
/// on another.
pub(crate) fn class_id<P: Plugin>() -> TUID {
    let id = P::INFO.vst3_class_id;
    let word = |at: usize| u32::from_be_bytes([id[at], id[at + 1], id[at + 2], id[at + 3]]);
    ::vst3::uid(word(0), word(4), word(8), word(12))
}

/// Creates a component and hands the host the interface it asked for.
///
/// # Safety
///
/// `interface` is null or points to a 16-byte interface id, readable during
/// the call, and `object` is null or valid for writing one pointer.
pub(crate) unsafe fn create<P: Plugin>(
    interface: FIDString,
    object: *mut *mut c_void,
    clock: Clock,
) -> tresult {
    if object.is_null() || interface.is_null() {
        return kInvalidArgument;
    }
    // SAFETY: the caller's contract, with `object` non-null here.
    unsafe { *object = std::ptr::null_mut() };
    guard(kInternalError, || {
        let component = Component::<P>::wrap(clock);
        let Some(unknown) = component.to_com_ptr::<FUnknown>() else {
            return kInternalError;
        };
        let unknown = unknown.as_ptr();
        // SAFETY: `unknown` is the live object just made, held by the
        // `ComPtr` above; `interface` and `object` meet `queryInterface`'s
        // contract by this function's. `queryInterface` adds the reference
        // the host gets, and `component` drops its own when it goes.
        unsafe { ((*(*unknown).vtbl).queryInterface)(unknown, interface.cast::<TUID>(), object) }
    })
}
