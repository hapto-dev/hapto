//! A VST3 host inside the test's own process: the host's side (streams,
//! parameter queues, the component handler) in Rust, driving the plugin
//! through the exporter's own vtables.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::marker::PhantomData;
#[cfg(test)]
use std::mem::MaybeUninit;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ::vst3::Steinberg::IPlugView;
use ::vst3::Steinberg::Linux::IRunLoop;
use ::vst3::Steinberg::Vst::IContextMenuItem_::Flags_::{kIsGroupEnd, kIsGroupStart, kIsSeparator};
#[cfg(test)]
use ::vst3::Steinberg::Vst::NoteExpressionTypeInfo_::NoteExpressionTypeFlags_;
use ::vst3::Steinberg::Vst::NoteOnOrchestralArticulation::{
    ClassificationVariations, IInfo, IInfoTrait, Variations,
};
use ::vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, BusDirection, BusDirections_, DataEvent, Event,
    IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentHandler2,
    IComponentHandler2Trait, IComponentHandlerTrait, IComponentTrait, IEditController,
    IEditControllerTrait, IEventList, IEventListTrait, IMidiMapping, IMidiMappingTrait,
    IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait,
    LegacyMIDICCOutEvent, MediaTypes_, NoteExpressionIntValueEvent, NoteExpressionValueEvent,
    NoteOffEvent, NoteOnEvent, ParamID, ParamValue, ParameterInfo, ParameterInfo_::ParameterFlags_,
    PolyPressureEvent, ProcessContext, ProcessContext_::StatesAndFlags_, ProcessData,
    ProcessModes_, ProcessSetup as VstSetup, SpeakerArr, SpeakerArrangement, String128,
    SymbolicSampleSizes_,
};
use ::vst3::Steinberg::Vst::{
    BusDirections, IMidiMapping2, IMidiMapping2Trait, Midi2Controller,
    Midi2ControllerParamIDAssignment, Midi2ControllerParamIDAssignmentList,
};
#[cfg(test)]
use ::vst3::Steinberg::Vst::{BusInfo, BusType, MediaType};
use ::vst3::Steinberg::Vst::{
    IComponentHandler3, IComponentHandler3Trait, IContextMenu, IContextMenuItem,
    IContextMenuTarget, IContextMenuTargetTrait, IContextMenuTrait,
};
#[cfg(test)]
use ::vst3::Steinberg::Vst::{
    IMidiLearn2, IMidiLearn2Trait, Midi1ControllerParamIDAssignment,
    Midi1ControllerParamIDAssignmentList,
};
use ::vst3::Steinberg::Vst::{
    INoteExpressionController, INoteExpressionControllerTrait, NoteExpressionTypeIDs_,
    NoteExpressionTypeInfo,
};
use ::vst3::Steinberg::Vst::{IUnitInfo, IUnitInfoTrait, ProgramListInfo, UnitInfo};
use ::vst3::Steinberg::{
    FIDString, IBStream, IBStreamTrait, IPluginBaseTrait, TBool, int8, int32, int64,
    kInternalError, kInvalidArgument, kNoInterface, kNotImplemented, kNotInitialized, kOutOfMemory,
    kResultFalse, kResultOk, kResultTrue, tresult, uint32,
};
use ::vst3::Steinberg::{FUnknown, IPluginFactory3Trait};
use ::vst3::{Class, ComPtr, ComRef, ComWrapper};
use hapto_midi::Classification;

use super::component::{Clock, Component};
use super::events::{
    DATA, EXPRESSION, INT_EXPRESSION, LEGACY_CC_OUT, NOTE_OFF, NOTE_ON, POLY_PRESSURE, SYSEX, blank,
};
use super::factory::Factory;
use super::text::{copy_utf16, read_utf16};
use crate::Plugin;
use crate::engine::timer::pump;
use crate::engine::{REPLY_BYTES, REPLY_ROOM};
use crate::layout::Width;

mod midi;
mod run_loop;
mod view;
mod window;

use midi::HostMidi;

pub(crate) use run_loop::TestRunLoop;
pub use view::TestView;
#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) use view::stub_window;
pub use window::{ChildWindow, HiddenWindow};

/// VST3's restart flag asking the host to re-read every parameter value.
pub const RESTART_VALUES: i32 = 4;
/// VST3's restart flag saying the latency changed.
pub const RESTART_LATENCY: i32 = 8;
/// VST3's restart flags for the note expressions and the key switches
/// together, which the plugin sets when its articulations change.
pub const RESTART_ARTICULATIONS: i32 = 1 << 6 | 1 << 10;
/// VST3's restart flag for the note expressions, which the plugin sets when
/// its MIDI-CI profiles change the note expressions that it lists.
pub const RESTART_NOTE_EXPRESSIONS: i32 = 1 << 6;
/// VST3's restart flag for the MIDI controllers that the plugin maps, which
/// the plugin sets when learn or its MIDI-CI profiles change them.
pub const RESTART_CONTROLLERS: i32 = 1 << 5;

/// What the plugin told the host through its component handler.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::{HostCall, TestHost};
///
/// let host = TestHost::<Gain>::new();
/// let id = host.parameter(0).expect("listed").id;
///
/// // The plugin's UI drags the gain to +6 dB.
/// EDIT.store(true, Ordering::Relaxed);
/// host.tick();
/// // The host hears the whole gesture, the value as 0..1.
/// assert_eq!(
///     host.calls(),
///     [HostCall::Begin(id), HostCall::Perform(id, 0.625), HostCall::End(id)]
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HostCall {
    /// `beginEdit`, with the parameter's host id.
    Begin(u32),
    /// `performEdit`: the host id and the 0..1 value.
    Perform(u32, f64),
    /// `endEdit`.
    End(u32),
    /// `restartComponent`, with its flags ([`RESTART_VALUES`],
    /// [`RESTART_LATENCY`], [`RESTART_ARTICULATIONS`],
    /// [`RESTART_NOTE_EXPRESSIONS`], [`RESTART_CONTROLLERS`]).
    Restart(i32),
    /// `IComponentHandler2::setDirty`, with its state: state the host does
    /// not list changed, so its project counts as changed.
    Dirty(bool),
}

/// A call the plugin refused, and the `tresult` it answered: anything but
/// `kResultOk`.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::{Refused, TestHost};
///
/// let host = TestHost::<Gain>::new();
/// // A block that is not a saved one: the host is told the load failed.
/// let refused: Refused = host.load(b"not a block").expect_err("refused");
/// assert_eq!(refused.to_string(), "the plugin answered kResultFalse");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused(pub i32);

impl Refused {
    /// `Ok` for `kResultOk`, and the refusal for any other answer.
    fn check(result: tresult) -> Result<(), Refused> {
        if result == kResultOk {
            Ok(())
        } else {
            Err(Refused(result))
        }
    }
}

/// The SDK's names for the answers a plugin refuses a call with.
const REFUSALS: [(tresult, &str); 7] = [
    (kResultFalse, "kResultFalse"),
    (kInvalidArgument, "kInvalidArgument"),
    (kNotImplemented, "kNotImplemented"),
    (kInternalError, "kInternalError"),
    (kNotInitialized, "kNotInitialized"),
    (kOutOfMemory, "kOutOfMemory"),
    (kNoInterface, "kNoInterface"),
];

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match REFUSALS.iter().find(|(result, _)| *result == self.0) {
            Some((_, name)) => write!(f, "the plugin answered {name}"),
            None => write!(f, "the plugin answered the tresult {}", self.0),
        }
    }
}

impl std::error::Error for Refused {}

/// A parameter as the host lists it.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::TestHost;
///
/// let host = TestHost::<Gain>::new();
/// let info = host.parameter(0).expect("listed");
/// assert_eq!((info.title.as_str(), info.units.as_str()), ("Gain", "dB"));
/// assert_eq!(info.step_count, 0, "continuous");
/// assert_eq!(info.default_normalized, 0.5, "0 dB, halfway through -24..24");
/// assert!(info.can_automate && !info.is_list && !info.is_bypass);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ParamInfo {
    /// The host id.
    pub id: u32,
    /// The name.
    pub title: String,
    /// The unit.
    pub units: String,
    /// VST3's step count: 0 for continuous, else the values minus one.
    pub step_count: i32,
    /// The default, as 0..1.
    pub default_normalized: f64,
    /// Whether the host may automate it.
    pub can_automate: bool,
    /// Whether the host shows it as a list.
    pub is_list: bool,
    /// Whether it is the bypass.
    pub is_bypass: bool,
    /// Whether it is hidden, as a plugin's MIDI controller proxies are.
    pub is_hidden: bool,
    /// Whether it selects a program of the plugin's program list, as the
    /// program parameter of a plugin with factory presets does.
    pub is_program_change: bool,
}

impl ParamInfo {
    fn new(info: &ParameterInfo) -> Self {
        ParamInfo {
            id: info.id,
            title: wide(&info.title),
            units: wide(&info.units),
            step_count: info.stepCount,
            default_normalized: info.defaultNormalizedValue,
            can_automate: info.flags & ParameterFlags_::kCanAutomate != 0,
            is_list: info.flags & ParameterFlags_::kIsList != 0,
            is_bypass: info.flags & ParameterFlags_::kIsBypass != 0,
            is_hidden: info.flags & ParameterFlags_::kIsHidden != 0,
            is_program_change: info.flags & ParameterFlags_::kIsProgramChange != 0,
        }
    }
}

/// A note expression as the host lists it, which
/// [`TestHost::listed_note_expressions`] returns.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/synth.rs")]
/// use hapto_host::vst3::{NoteExpression, TestHost};
///
/// let of_midi_2 = |listed: &NoteExpression| {
///     listed.registered.is_some() || listed.articulation.is_some()
/// };
/// // The synth names no controller of MIDI 2.0's for its notes, so it lists
/// // VST3's own expressions alone.
/// let host = TestHost::<Synth>::new();
/// assert!(!host.listed_note_expressions(0, 0).iter().any(of_midi_2));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteExpression {
    /// Its VST3 type.
    pub kind: u32,
    /// Its title.
    pub title: String,
    /// The number of MIDI 2.0's registered per-note controller that its type
    /// stands for, if VST3 has the type for one.
    pub registered: Option<u8>,
    /// The classification of orchestral articulations whose note-on attribute
    /// its type stands for, if VST3 has the type for one.
    pub articulation: Option<Classification>,
}

impl NoteExpression {
    fn new(info: &NoteExpressionTypeInfo) -> Self {
        let within = |first: u32| {
            let number = info.typeId.checked_sub(first)?;
            u8::try_from(number).ok()
        };
        NoteExpression {
            kind: info.typeId,
            title: wide(&info.title),
            registered: within(NoteExpressionTypeIDs_::kMidi2RegisteredPerNoteControllerStart),
            articulation: within(NoteExpressionTypeIDs_::kMidi2NoteOnAttributeStart)
                .and_then(Classification::from_attribute_type),
        }
    }
}

/// A MIDI 2.0 controller that the plugin maps to one of its parameters on
/// one channel, which [`TestHost::midi2_controllers`] returns.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/synth.rs")]
/// use hapto_host::vst3::{MappedController, TestHost};
///
/// // The 3D sound controllers' azimuth, on any channel.
/// let azimuth = |mapped: &MappedController| {
///     mapped.registered && (mapped.bank, mapped.index) == (0x3D, 0)
/// };
/// // The synth ties no parameter to it.
/// let host = TestHost::<Synth>::new();
/// assert!(!host.midi2_controllers().iter().any(azimuth));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappedController {
    /// The event input bus, which carries the group of the same number.
    pub bus: i32,
    /// The channel, 0 to 15.
    pub channel: u8,
    /// Whether it's a registered controller rather than an assignable one.
    pub registered: bool,
    /// Its bank, 0 to 127.
    pub bank: u8,
    /// Its index in its bank, 0 to 127.
    pub index: u8,
    /// The parameter's host id.
    pub id: u32,
}

impl MappedController {
    fn new(assigned: &Midi2ControllerParamIDAssignment) -> Self {
        let Midi2Controller { byte1, byte2 } = assigned.controller;
        MappedController {
            bus: assigned.busIndex,
            channel: assigned.channel,
            registered: is_registered(assigned.controller),
            bank: byte1 & 0x7F,
            index: byte2 & 0x7F,
            id: assigned.pId,
        }
    }
}

/// How a [`TestHost`] makes its instance.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::{Options, TestHost};
///
/// // A host that creates the instance on another thread, as some do.
/// let host = TestHost::<Gain>::with(Options {
///     created_elsewhere: true,
///     ..Options::default()
/// });
/// assert_eq!(host.parameter_count(), 1);
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Create it on another thread, as a host may; it is initialized on the
    /// test's thread all the same.
    pub created_elsewhere: bool,
    /// Start its own timer, as in a host.
    /// [`TestHost::with_timer`] says what runs it.
    pub timer: bool,
    /// Let the plugin reply to MIDI-CI itself, in the SysEx of its event
    /// buses, as the C interface and the standalone app do, for experiments.
    ///
    /// A VST3 host handles MIDI-CI for its plugins, so no real host lets a
    /// Hapto plugin do this, and the exporter ignores MIDI-CI without the
    /// option. It does nothing for a plugin that names no
    /// [`MIDI_CI`](crate::Plugin::MIDI_CI) identity or takes no MIDI. A
    /// plugin that sends no MIDI gets an event output bus for the replies.
    /// [`TestHost::set_midi_ci_in_band`] turns it off and on. With the option,
    /// making the test host panics for an identity that the wire can't carry.
    pub midi_ci_in_band: bool,
}

/// Where a [`TestHost`] passes the plugin its run loop, VST3's `IRunLoop`,
/// which the exporter's timer runs from on Linux. A test host made by
/// [`with`](TestHost::with) passes it in the factory's context.
///
/// Each place is one that some Linux host uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the exporter's own tests pass the run loop elsewhere"
    )
)]
pub(crate) enum RunLoopIn {
    /// In the context that the host gives the plugin's factory, as the SDK
    /// asks a Linux host to. The timer runs for the instance's life.
    Factory,
    /// In the context that the host gives the instance's `initialize`. The
    /// timer runs for the instance's life.
    Initialize,
    /// Only in each view's frame. The timer runs only while a view has a
    /// frame.
    Frames,
    /// Nowhere, so the instance never ticks on Linux.
    Nowhere,
}

/// A VST3 host for tests, holding one instance of `P`.
///
/// It initializes the instance on the test's thread, which becomes the
/// instance's main thread, and makes every call through the component's COM
/// interfaces. [`tick`](Self::tick) stands in for the exporter's timer, or a
/// host made [`with_timer`](Self::with_timer) runs the real one.
///
/// Processing takes the host's buffers either separate or in place, after a
/// list of `(host id, 0..1)` changes, each sent as one queue of one point at
/// the block's start, or [queues of points at sample
/// offsets](Self::process_queues). A block of up to 16 channels and 256
/// queues that share 4,096 points allocates nothing in the host.
///
/// Its instance must have no fault, on any thread: it checks when dropped,
/// allowing only the faults a test provokes on purpose and declares with
/// [`expect_faults`](Self::expect_faults).
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::TestHost;
///
/// let mut host = TestHost::<Gain>::new();
/// let id = host.parameter(0).expect("listed").id;
/// host.setup(48_000.0, 4)?;
/// host.activate()?;
/// host.start()?;
///
/// let (mut left, mut right) = ([1.0_f32; 4], [1.0_f32; 4]);
/// // The host sends 0.0 for the gain with the block: -24 dB.
/// let block = &mut [&mut left[..], &mut right[..]];
/// host.process_in_place(block, 4, &[(id, 0.0)])?;
/// assert!((left[0] - 0.0631).abs() < 1e-4);
/// # Ok::<(), hapto_host::vst3::Refused>(())
/// ```
pub struct TestHost<P: Plugin> {
    component: ComWrapper<Component<P>>,
    /// The host's run loop, which [`pump_until`](Self::pump_until) and
    /// [`fire_run_loop_timers`](Self::fire_run_loop_timers) run.
    run_loop: ComWrapper<TestRunLoop>,
    /// Where the host passes the run loop.
    run_loop_in: RunLoopIn,
    plugin: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    controller: ComPtr<IEditController>,
    handler: ComWrapper<Recorder>,
    blocks: Blocks,
    /// The faults the test provokes on purpose.
    provoked: Cell<u64>,
}

impl<P: Plugin> std::fmt::Debug for TestHost<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestHost")
            .field("plugin", &P::INFO.name)
            .finish_non_exhaustive()
    }
}

impl<P: Plugin> Default for TestHost<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Plugin> TestHost<P> {
    /// Creates and initializes an instance, and gives it a component
    /// handler that records what it is told.
    ///
    /// # Panics
    ///
    /// When the plugin's parameter set has its host event drain taken: the
    /// exporter owns it.
    pub fn new() -> Self {
        Self::with(Options::default())
    }

    /// Creates and initializes an instance whose own timer ticks it, as in a
    /// host.
    ///
    /// The timer ticks on this thread's message loop (Windows) or run loop
    /// (macOS), or on the run loop that the host passes the plugin's factory
    /// (Linux), which only [`pump_until`](Self::pump_until) and
    /// [`fire_run_loop_timers`](Self::fire_run_loop_timers) run.
    ///
    /// # Panics
    ///
    /// As [`new`](Self::new).
    pub fn with_timer() -> Self {
        Self::with(Options {
            timer: true,
            ..Options::default()
        })
    }

    /// Creates and initializes an instance as `options` say.
    ///
    /// # Panics
    ///
    /// As [`new`](Self::new).
    pub fn with(options: Options) -> Self {
        let clock: fn(Option<ComPtr<IRunLoop>>) -> Clock = if options.timer {
            Clock::of_system
        } else {
            |_| Clock::ByHand
        };
        Self::through_factory(options, RunLoopIn::Factory, clock)
    }

    /// Creates and initializes an instance that ticks from the host's run
    /// loop on every system, as on Linux. `run_loop` says where the host
    /// passes it.
    #[cfg(test)]
    pub(crate) fn on_run_loop(run_loop: RunLoopIn) -> Self {
        Self::through_factory(Options::default(), run_loop, Clock::of_run_loop)
    }

    /// Creates an instance through the plugin's factory, as a host does, on
    /// another thread and able to reply to MIDI-CI in-band if `options` say
    /// so, with the host's run loop where `run_loop_in` says and the clock
    /// that `clock` picks. Then initializes it on this thread.
    fn through_factory(
        options: Options,
        run_loop_in: RunLoopIn,
        clock: fn(Option<ComPtr<IRunLoop>>) -> Clock,
    ) -> Self {
        let run_loop = TestRunLoop::new();
        let context = (run_loop_in == RunLoopIn::Factory)
            .then(|| run_loop.to_com_ptr::<FUnknown>())
            .flatten();
        let make = move || {
            let factory = Factory::<P>::new();
            if let Some(context) = context {
                // SAFETY: a live context, which the factory keeps a
                // reference to if it takes it.
                unsafe { factory.setHostContext(context.as_ptr()) };
            }
            let clock = factory.instance_clock(clock);
            if options.midi_ci_in_band {
                Component::<P>::wrap_in_band(clock)
            } else {
                Component::<P>::wrap(clock)
            }
        };
        let component = if options.created_elsewhere {
            std::thread::spawn(make)
                .join()
                .expect("created on another thread")
        } else {
            make()
        };
        Self::initialize(component, run_loop, run_loop_in)
    }

    /// Runs this thread's message loop or run loop, as a host's would,
    /// until `done` holds or ten seconds pass, and returns whether it holds:
    /// a host made [`with_timer`](Self::with_timer) ticks meanwhile.
    pub fn pump_until(&self, mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if done() {
                return true;
            }
            pump(Duration::from_millis(10));
            self.run_loop.fire();
        }
        done()
    }

    /// Calls each timer on the host's run loop, VST3's `IRunLoop`, once,
    /// whatever its interval, as the host's loop does when a timer is due.
    /// On Linux the exporter of a host made [`with_timer`](Self::with_timer)
    /// puts its timer there. Elsewhere the exporter uses the system's loop,
    /// so this calls nothing.
    pub fn fire_run_loop_timers(&self) {
        self.run_loop.fire();
    }

    /// Creates an instance on another thread, as a host may, then
    /// initializes it on this one, which becomes its main thread.
    ///
    /// # Panics
    ///
    /// As [`new`](Self::new).
    pub fn created_elsewhere() -> Self {
        Self::with(Options {
            created_elsewhere: true,
            ..Options::default()
        })
    }

    fn initialize(
        component: ComWrapper<Component<P>>,
        run_loop: ComWrapper<TestRunLoop>,
        run_loop_in: RunLoopIn,
    ) -> Self {
        let plugin = component.to_com_ptr::<IComponent>().expect("a component");
        let processor = component
            .to_com_ptr::<IAudioProcessor>()
            .expect("an audio processor");
        let controller = component
            .to_com_ptr::<IEditController>()
            .expect("its own controller");
        let handler = ComWrapper::new(Recorder::default());
        let with_run_loop = (run_loop_in == RunLoopIn::Initialize)
            .then(|| run_loop.to_com_ptr::<FUnknown>())
            .flatten();
        let context = with_run_loop
            .as_ref()
            .map_or(std::ptr::null_mut(), ComPtr::as_ptr);
        // SAFETY: the component was just made and these interfaces hold it.
        // The context is null or a live run loop, which the instance keeps a
        // reference to if it takes it. The handler is a live
        // `IComponentHandler`, and the component keeps its own reference.
        unsafe {
            assert_eq!(plugin.initialize(context), kResultOk);
            let recorder = handler
                .as_com_ref::<IComponentHandler>()
                .expect("a handler")
                .as_ptr();
            assert_eq!(controller.setComponentHandler(recorder), kResultOk);
        }
        TestHost {
            blocks: Blocks::new(plugin.clone(), processor.clone(), component.may_reply()),
            component,
            run_loop,
            run_loop_in,
            plugin,
            processor,
            controller,
            handler,
            provoked: Cell::new(0),
        }
    }

    /// Returns how many faults the instance has had, on every thread.
    pub fn faults(&self) -> u64 {
        self.component.faults()
    }

    /// Declares `count` more faults the test provokes on any thread on
    /// purpose, which the check at drop then allows.
    pub fn expect_faults(&self, count: u64) {
        self.provoked.set(self.provoked.get() + count);
    }

    /// Sets whether the plugin replies to MIDI-CI in-band, in an instance
    /// made with [`Options::midi_ci_in_band`], which starts with it on.
    ///
    /// Call it while the instance is inactive, because it can change the
    /// event output buses, as [`event_outputs`](Self::event_outputs) shows.
    /// While it's off, the instance is the one that every other VST3 host
    /// gets, and the processor receives MIDI-CI as any other SysEx. A reply
    /// that still waited for a block goes out once it's on again.
    ///
    /// # Panics
    ///
    /// For an instance made without the option, or whose plugin names no
    /// MIDI-CI identity or takes no MIDI.
    pub fn set_midi_ci_in_band(&self, on: bool) {
        assert!(
            self.component.set_in_band(on),
            "{}: only a plugin with a MIDI-CI identity and MIDI in, in a host made with \
             `Options::midi_ci_in_band`, replies in-band",
            P::INFO.name
        );
    }

    /// The component, for the exporter's own tests.
    #[cfg(test)]
    pub(crate) fn component(&self) -> &Component<P> {
        &self.component
    }

    /// The host's run loop, for the exporter's own tests.
    #[cfg(test)]
    pub(crate) fn run_loop(&self) -> &TestRunLoop {
        &self.run_loop
    }

    /// The component's interfaces, for the exporter's own tests.
    #[cfg(test)]
    pub(crate) fn interfaces(
        &self,
    ) -> (
        &ComPtr<IComponent>,
        &ComPtr<IAudioProcessor>,
        &ComPtr<IEditController>,
    ) {
        (&self.plugin, &self.processor, &self.controller)
    }

    /// Returns the plugin's own parameters in the host's order, without the
    /// 2,080 hidden MIDI 1.0 controller proxies that
    /// [`parameter_count`](Self::parameter_count) counts.
    pub fn parameters(&self) -> Vec<ParamInfo> {
        (0..self.parameter_count())
            .filter_map(|index| self.listed(index))
            .filter(|info| info.flags & ParameterFlags_::kIsHidden == 0)
            .map(|info| ParamInfo::new(&info))
            .collect()
    }

    /// Returns how many parameters the host lists, including the hidden
    /// ones.
    pub fn parameter_count(&self) -> usize {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        usize::try_from(unsafe { self.controller.getParameterCount() }).unwrap_or(0)
    }

    /// Returns the parameter the host lists at `index`.
    pub fn parameter(&self, index: usize) -> Option<ParamInfo> {
        self.listed(index).map(|info| ParamInfo::new(&info))
    }

    /// Returns what the plugin fills in for the parameter at `index`, whose
    /// texts [`ParamInfo::new`] reads.
    fn listed(&self, index: usize) -> Option<ParameterInfo> {
        // SAFETY: all zeros is a valid info, which the call overwrites.
        let mut info: ParameterInfo = unsafe { std::mem::zeroed() };
        let index = int32::try_from(index).ok()?;
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `info` is valid for writing one `ParameterInfo`
        // during the call.
        let result = unsafe { self.controller.getParameterInfo(index, &mut info) };
        (result == kResultOk).then_some(info)
    }

    /// Returns the plugin's answer when the host asks for the info of the
    /// parameter at `index`. The room that it passes holds nothing yet, as a
    /// C++ host's may, so Miri reports a plugin that reads it.
    #[cfg(test)]
    pub(crate) fn parameter_answer(&self, index: usize) -> tresult {
        let mut info = MaybeUninit::<ParameterInfo>::uninit();
        let index = int32::try_from(index).expect("an index");
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `info` is valid for writing one `ParameterInfo`
        // during the call.
        unsafe { self.controller.getParameterInfo(index, info.as_mut_ptr()) }
    }

    /// Returns the names of the programs in the root unit's program list, as
    /// a host's preset menu reads them through `IUnitInfo`, or none for a
    /// plugin without one.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/presets.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// let host = TestHost::<Synth>::new();
    /// assert_eq!(host.programs(), ["Init", "Bright"]);
    ///
    /// // The host's preset menu chooses Bright.
    /// host.select_program(1)?;
    /// assert_eq!(host.program(), Some(1));
    /// # Ok::<(), hapto_host::vst3::Refused>(())
    /// ```
    pub fn programs(&self) -> Vec<String> {
        let Some(units) = self.controller.cast::<IUnitInfo>() else {
            return Vec::new();
        };
        // SAFETY: all zeros is a valid info, which the call overwrites.
        let mut unit: UnitInfo = unsafe { std::mem::zeroed() };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `unit` is valid for writing one `UnitInfo` during
        // the call.
        if unsafe { units.getUnitInfo(0, &mut unit) } != kResultOk {
            return Vec::new();
        }
        // SAFETY: as above, for one `ProgramListInfo`.
        let mut list: ProgramListInfo = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        let listed = unsafe { units.getProgramListInfo(0, &mut list) } == kResultOk;
        if !listed || list.id != unit.programListId {
            return Vec::new();
        }
        (0..list.programCount)
            .map(|program| {
                let mut name: String128 = [0; 128];
                // SAFETY: as above, for one `String128`.
                unsafe { units.getProgramName(list.id, program, &mut name) };
                wide(&name)
            })
            .collect()
    }

    /// Returns the program that the program parameter shows, as a host reads
    /// it, or `None` for a plugin without one.
    pub fn program(&self) -> Option<usize> {
        let (id, steps) = self.program_parameter()?;
        let normalized = self.normalized(id);
        // In range, so the cast is exact.
        Some((normalized * f64::from(steps)).round() as usize)
    }

    /// Chooses the program at `index` of the program list, as a host's
    /// preset menu does, through `setParamNormalized`.
    ///
    /// # Errors
    ///
    /// [`Refused`] with `kInvalidArgument` for a plugin without a program
    /// parameter, and otherwise the answer that `setParamNormalized` gave.
    pub fn select_program(&self, index: usize) -> Result<(), Refused> {
        let (id, steps) = self.program_parameter().ok_or(Refused(kInvalidArgument))?;
        let normalized = if steps == 0 {
            0.0
        } else {
            index as f64 / f64::from(steps)
        };
        self.set_normalized(id, normalized)
    }

    /// Returns the program parameter's id and its step count.
    fn program_parameter(&self) -> Option<(u32, i32)> {
        (0..self.parameter_count())
            .rev()
            .filter_map(|index| self.listed(index))
            .find(|info| info.flags & ParameterFlags_::kIsProgramChange != 0)
            .map(|info| (info.id, info.stepCount))
    }

    /// Returns the unit that `getUnitByBus` gives the event input `bus`,
    /// which a host routes MIDI Program Change through, or `None` when it
    /// gives none.
    #[cfg(test)]
    pub(crate) fn unit_of_event_input(&self, bus: i32) -> Option<i32> {
        let units = self.controller.cast::<IUnitInfo>()?;
        let mut unit = -1;
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `unit` is valid for writing one `UnitID` during the
        // call.
        let result = unsafe {
            units.getUnitByBus(
                MediaTypes_::kEvent as MediaType,
                BusDirections_::kInput as BusDirection,
                bus,
                0,
                &mut unit,
            )
        };
        (result == kResultTrue).then_some(unit)
    }

    /// Returns the text the plugin shows for a 0..1 value.
    pub fn text(&self, id: u32, normalized: f64) -> Option<String> {
        let mut text: String128 = [0; 128];
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `text` is valid for writing one `String128` during
        // the call.
        let result = unsafe {
            self.controller
                .getParamStringByValue(id, normalized, &mut text)
        };
        (result == kResultOk).then(|| wide(&text))
    }

    /// Returns the 0..1 value the plugin reads from text.
    pub fn parse(&self, id: u32, text: &str) -> Option<f64> {
        let mut wide_text: String128 = [0; 128];
        copy_utf16(text, &mut wide_text);
        let mut normalized = 0.0;
        // SAFETY: the component is alive while this host holds its interfaces;
        // `wide_text` is a terminated `String128` and `normalized` is valid
        // for writing one value, both during the call.
        let result = unsafe {
            self.controller
                .getParamValueByString(id, wide_text.as_mut_ptr(), &mut normalized)
        };
        (result == kResultOk).then_some(normalized)
    }

    /// Returns the real value for the plugin's 0..1.
    pub fn plain(&self, id: u32, normalized: f64) -> f64 {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe { self.controller.normalizedParamToPlain(id, normalized) }
    }

    /// Returns the plugin's 0..1 for a real value.
    pub fn normalize(&self, id: u32, plain: f64) -> f64 {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe { self.controller.plainParamToNormalized(id, plain) }
    }

    /// Returns the parameter's current 0..1.
    pub fn normalized(&self, id: u32) -> f64 {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe { self.controller.getParamNormalized(id) }
    }

    /// Sets a parameter as a host's own controller would, through
    /// `setParamNormalized`.
    ///
    /// The write lands at once, because this host's song never plays. While a
    /// host's song does, the exporter ignores such a write, because the host
    /// sends the value with a block too, as a test does with
    /// [`process_in_place`](Self::process_in_place).
    ///
    /// The exporter also ignores the write, and the call still returns `Ok`,
    /// while Hapto tells the host of a change that the plugin made to the
    /// parameter itself, because a VST3 host sends each value that it is told
    /// back.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer, for an id the plugin does not list say.
    pub fn set_normalized(&self, id: u32, normalized: f64) -> Result<(), Refused> {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        Refused::check(unsafe { self.controller.setParamNormalized(id, normalized) })
    }

    /// Asks for a main bus layout through `setBusArrangements`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer, for a layout the plugin does not declare, or
    /// for another than it has while it is active.
    pub fn arrange(&self, layout: Width) -> Result<(), Refused> {
        let mut input = arrangement(layout.inputs);
        let mut output = arrangement(layout.outputs);
        let input_count = int32::from(layout.inputs > 0);
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `input` and `output` are one arrangement each, as
        // the counts say.
        Refused::check(unsafe {
            self.processor
                .setBusArrangements(&mut input, input_count, &mut output, 1)
        })
    }

    /// Returns the main bus layout, read through `getBusArrangement`.
    pub fn layout(&self) -> Width {
        let count = |direction| {
            let mut arrangement: SpeakerArrangement = 0;
            // SAFETY: the component is alive while this host holds its
            // interfaces, and `arrangement` is valid for writing one
            // arrangement.
            let result = unsafe {
                self.processor
                    .getBusArrangement(direction, 0, &mut arrangement)
            };
            if result == kResultOk {
                arrangement.count_ones() as usize
            } else {
                0
            }
        };
        Width::new(
            count(BusDirections_::kInput as BusDirection),
            count(BusDirections_::kOutput as BusDirection),
        )
    }

    /// Calls `setupProcessing`, realtime and 32-bit. While the plugin is
    /// active, the setup counts at the next activation.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer, for a rate that is not a positive number, say.
    pub fn setup(&self, sample_rate: f64, max_frames: usize) -> Result<(), Refused> {
        let mut setup = VstSetup {
            processMode: ProcessModes_::kRealtime as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            maxSamplesPerBlock: int32::try_from(max_frames).unwrap_or(int32::MAX),
            sampleRate: sample_rate,
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `setup` is valid for reading during the call.
        Refused::check(unsafe { self.processor.setupProcessing(&mut setup) })
    }

    /// Calls `setActive(true)`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer.
    pub fn activate(&self) -> Result<(), Refused> {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        Refused::check(unsafe { self.plugin.setActive(1) })
    }

    /// Calls `setActive(false)`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer.
    pub fn deactivate(&self) -> Result<(), Refused> {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        Refused::check(unsafe { self.plugin.setActive(0) })
    }

    /// Calls `setProcessing(true)`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer.
    pub fn start(&self) -> Result<(), Refused> {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        Refused::check(unsafe { self.processor.setProcessing(1) })
    }

    /// Calls `setProcessing(false)`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer.
    pub fn stop(&self) -> Result<(), Refused> {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        Refused::check(unsafe { self.processor.setProcessing(0) })
    }

    /// Says in every later block whether the host's song plays. It doesn't
    /// until this is called.
    #[cfg(test)]
    pub(crate) fn play_song(&mut self, plays: bool) {
        self.blocks.song_plays = plays;
    }

    /// Says in every later block of this host's own that it renders offline.
    #[cfg(test)]
    pub(crate) fn render_offline(&mut self) {
        self.blocks.offline = true;
    }

    /// Processes `frames` frames from separate input buffers into separate
    /// output buffers, after `changes`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
    ) -> Result<(), Refused> {
        self.blocks.process(inputs, outputs, frames, changes)
    }

    /// Processes `frames` frames in place: the same buffers in and out, as
    /// many hosts hand them.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process_in_place(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
    ) -> Result<(), Refused> {
        self.blocks.process_in_place(channels, frames, changes)
    }

    /// Processes `frames` frames in place after `queues`, each a host id
    /// and its points as `(sample offset, 0..1)`, sent as the host sends
    /// automation.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// let mut host = TestHost::<Gain>::new();
    /// let id = host.parameter(0).expect("listed").id;
    /// host.setup(48_000.0, 4)?;
    /// host.activate()?;
    /// host.start()?;
    /// let (mut left, mut right) = ([1.0_f32; 4], [1.0_f32; 4]);
    /// // Two points in the block: the processor sees the last for the whole
    /// // block.
    /// let queues: [(u32, &[(i32, f64)]); 1] = [(id, &[(0, 0.5), (2, 0.0)])];
    /// let block = &mut [&mut left[..], &mut right[..]];
    /// host.process_queues(block, 4, &queues)?;
    /// let first = left[0];
    /// assert!((first - 0.0631).abs() < 1e-4, "-24 dB from the first sample");
    /// assert_eq!(host.normalized(id), 0.0);
    /// # Ok::<(), hapto_host::vst3::Refused>(())
    /// ```
    pub fn process_queues(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        self.blocks.process_queues(channels, frames, queues)
    }

    /// Processes `frames` frames in place with `events` on the first event
    /// bus, after `queues`, which it sends as
    /// [`process_queues`](Self::process_queues) does, with a MIDI controller
    /// sent through the proxy that [`midi_mapping`](Self::midi_mapping)
    /// returns.
    ///
    /// # Errors
    ///
    /// The [`Refused`] code that `process` returns.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process_events(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        events: &[BusEvent<'_>],
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        let on_first = events.iter().map(|event| (0, *event));
        self.blocks
            .process_events(channels, frames, on_first, queues)
    }

    /// Processes one block as [`process_events`](Self::process_events)
    /// does, with each event on the bus that it names.
    #[cfg(test)]
    pub(crate) fn process_bus_events(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        events: &[(i32, BusEvent<'_>)],
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        let events = events.iter().copied();
        self.blocks.process_events(channels, frames, events, queues)
    }

    /// Flushes `events` and `queues` with no audio, as a host does while it
    /// does not process: a `process` call of no samples and no buses.
    ///
    /// # Errors
    ///
    /// The [`Refused`] code that `process` returns.
    pub fn flush(
        &mut self,
        events: &[BusEvent<'_>],
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        self.blocks.flush(events, queues)
    }

    /// Processes `frames` frames in place with only `queue`, which reports
    /// `claimed` points whatever it holds, as a broken host's does, and
    /// returns how many points the plugin requested.
    ///
    /// A read past the held points fails.
    ///
    /// # Errors
    ///
    /// The [`Refused`] code that `process` returns.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    #[cfg(test)]
    pub(crate) fn process_claiming(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        queue: (u32, &[(i32, f64)]),
        claimed: i32,
    ) -> Result<usize, Refused> {
        self.blocks
            .process_claiming(channels, frames, queue, claimed)
    }

    /// Returns the proxy that carries `controller` on `channel` (0 to 15) of
    /// the first event bus, found through `IMidiMapping` as a host does, or
    /// `None` for a plugin that takes no MIDI.
    ///
    /// `controller` is a MIDI 1.0 controller (0 to 127), channel pressure
    /// (128) or the pitch bend (129), as VST3 numbers them.
    pub fn midi_mapping(&self, channel: i16, controller: i16) -> Option<u32> {
        self.midi_mapping_on(0, channel, controller)
    }

    /// Returns the VST3 types of the note expressions that the plugin lists
    /// on `channel` (0 to 15) of event bus `bus`, in the plugin's order, as a
    /// host reads them through `INoteExpressionController`.
    ///
    /// The plugin's per-note controllers and its MIDI-CI profiles make the
    /// list, as [`Plugin::profiles`](crate::Plugin::profiles) says.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/synth.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// let host = TestHost::<Synth>::new();
    /// // VST3's own six: volume, pan, tuning, vibrato, expression and
    /// // brightness.
    /// assert_eq!(host.note_expression_types(0, 0), [0, 1, 2, 3, 4, 5]);
    /// // The synth takes one group, so the second bus lists none.
    /// assert!(host.note_expression_types(1, 0).is_empty());
    /// ```
    pub fn note_expression_types(&self, bus: i32, channel: i16) -> Vec<u32> {
        self.expression_infos(bus, channel)
            .iter()
            .map(|info| info.typeId)
            .collect()
    }

    /// Returns the note expressions that the plugin lists on `channel` (0 to
    /// 15) of event bus `bus`, in the plugin's order, each with its title and
    /// with what MIDI 2.0 names it, as a host reads them through
    /// `INoteExpressionController`.
    /// [`note_expression_types`](Self::note_expression_types) returns their
    /// types alone.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/synth.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// let host = TestHost::<Synth>::new();
    /// let listed = host.listed_note_expressions(0, 0);
    /// // VST3's own six come first, and VST3 gives each a type of its own
    /// // rather than MIDI 2.0's controller.
    /// assert_eq!((listed[0].kind, listed[0].title.as_str()), (0, "Volume"));
    /// assert_eq!(listed[0].registered, None);
    /// ```
    pub fn listed_note_expressions(&self, bus: i32, channel: i16) -> Vec<NoteExpression> {
        self.expression_infos(bus, channel)
            .iter()
            .map(NoteExpression::new)
            .collect()
    }

    /// Returns the orchestral articulations that the plugin plays on
    /// `channel` (0 to 15) of event bus `bus`, as a host reads them through
    /// `NoteOnOrchestralArticulation::IInfo`: the number of variations of
    /// each subclass in each of VST3's 17 classifications, whose first is
    /// attribute type 0x10. Returns `None` if the plugin refuses the call,
    /// as it does for a channel that plays none.
    ///
    /// The plugin's [`articulations`](crate::Plugin::articulations) and its
    /// MIDI-CI profiles make the table, as
    /// [`Plugin::profiles`](crate::Plugin::profiles) says.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/synth.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// let host = TestHost::<Synth>::new();
    /// // The synth plays no orchestral articulations.
    /// assert_eq!(host.articulation_table(0, 0), None);
    /// // It has no second event bus.
    /// assert_eq!(host.articulation_table(1, 0), None);
    /// ```
    pub fn articulation_table(&self, bus: i32, channel: i16) -> Option<[[u8; 16]; 17]> {
        let (answer, table) = self.articulation_info(bus, channel, true);
        (answer == kResultOk).then_some(table)
    }

    /// Returns the MIDI 2.0 controllers that the plugin maps to its
    /// parameters on its event input buses, in the plugin's order, as a host
    /// reads them through `IMidiMapping2`.
    ///
    /// The registered controllers in the plugin's
    /// [`registered_controllers`](crate::PluginInfo::registered_controllers)
    /// and its MIDI-CI profiles make the list, as
    /// [`Plugin::profiles`](crate::Plugin::profiles) says, with the
    /// assignable controllers that learn listens to.
    ///
    /// # Panics
    ///
    /// If the plugin counts more controllers than it lists.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/synth.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// // The synth ties no registered controller to a parameter.
    /// let host = TestHost::<Synth>::new();
    /// assert_eq!(host.midi2_controllers(), []);
    /// ```
    pub fn midi2_controllers(&self) -> Vec<MappedController> {
        self.midi2_assignments(BusDirections_::kInput)
            .iter()
            .map(MappedController::new)
            .collect()
    }

    /// Returns how many event input buses the plugin has, one for each group
    /// of MIDI that it takes.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/synth.rs")]
    /// use hapto_host::vst3::TestHost;
    ///
    /// let host = TestHost::<Synth>::new();
    /// assert_eq!((host.event_inputs(), host.event_outputs()), (1, 0));
    /// ```
    pub fn event_inputs(&self) -> usize {
        self.event_bus_count(BusDirections_::kInput as BusDirection)
    }

    /// Returns how many event output buses the plugin has, one for each group
    /// of MIDI that it sends.
    ///
    /// A plugin that sends no MIDI has one all the same while it replies to
    /// MIDI-CI in-band, as [`Options::midi_ci_in_band`] says.
    pub fn event_outputs(&self) -> usize {
        self.event_bus_count(BusDirections_::kOutput as BusDirection)
    }

    fn event_bus_count(&self, direction: BusDirection) -> usize {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        let count = unsafe {
            self.plugin
                .getBusCount(MediaTypes_::kEvent as int32, direction)
        };
        usize::try_from(count).unwrap_or(0)
    }

    /// Returns what the host's parameter menus saw.
    #[cfg(test)]
    pub(crate) fn host_menu(&self) -> HostMenuSeen {
        let log = self.handler.menus.borrow();
        let added = log
            .added
            .iter()
            .map(|(text, flags, ..)| (text.clone(), *flags))
            .collect();
        HostMenuSeen {
            param: log.param,
            added,
            popped: log.popped,
        }
    }

    /// Gives each parameter's menu `items` as the host's own, in place of
    /// the test host's usual ones: a label, its flags and its tag each.
    #[cfg(test)]
    pub(crate) fn offer_menu_items(&self, items: &[(&'static str, int32, int32)]) {
        self.handler.menus.borrow_mut().own = items.to_vec();
    }

    /// Chooses the plugin's item `text` in the last menu, as a user does,
    /// and returns whether a target ran it. As JUCE's host does, it runs the
    /// target of the first entry whose tag is the chosen item's, which may
    /// be one of the host's own.
    #[cfg(test)]
    pub(crate) fn choose_in_host_menu(&self, text: &str) -> bool {
        let chosen = {
            let mut log = self.handler.menus.borrow_mut();
            let tag = log
                .added
                .iter()
                .find(|(label, ..)| label == text)
                .map(|&(_, _, tag, _)| tag);
            let Some(tag) = tag else {
                return false;
            };
            if log.own.iter().any(|&(_, _, own)| own == tag) {
                log.ran.push(tag);
                return true;
            }
            let first = log.added.iter().find(|&&(_, _, first, _)| first == tag);
            first.and_then(|(.., target)| Some((tag, target.clone()?)))
        };
        let Some((tag, target)) = chosen else {
            return false;
        };
        // SAFETY: the plugin's target is alive while the menu holds it.
        unsafe { target.executeMenuItem(tag) == kResultOk }
    }

    /// Returns the tags of the host's own menu items that ran.
    #[cfg(test)]
    pub(crate) fn host_items_ran(&self) -> Vec<i32> {
        self.handler.menus.borrow().ran.clone()
    }

    /// Returns `IMidiMapping2`'s list of MIDI 1.0 controllers in
    /// `direction`, read as a host reads it: each proxy's id, channel and
    /// controller.
    #[cfg(test)]
    pub(crate) fn midi1_mappings(&self, direction: BusDirections) -> Vec<(u32, u8, i16)> {
        self.midi1_assignments(direction)
            .iter()
            .map(|assigned| (assigned.pId, assigned.channel, assigned.controller))
            .collect()
    }

    /// Returns each proxy's id and bus in `IMidiMapping2`'s list of MIDI 1.0
    /// controllers in `direction`.
    #[cfg(test)]
    pub(crate) fn midi1_buses(&self, direction: BusDirections) -> Vec<(u32, i32)> {
        self.midi1_assignments(direction)
            .iter()
            .map(|assigned| (assigned.pId, assigned.busIndex))
            .collect()
    }

    /// Returns `IMidiMapping2`'s list of MIDI 1.0 controllers in `direction`,
    /// read as a host reads it.
    #[cfg(test)]
    fn midi1_assignments(&self, direction: BusDirections) -> Vec<Midi1ControllerParamIDAssignment> {
        let Some(mapping) = self.controller.cast::<IMidiMapping2>() else {
            return Vec::new();
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces.
        let count = unsafe { mapping.getNumMidi1ControllerAssignments(direction) };
        let blank = Midi1ControllerParamIDAssignment {
            pId: 0,
            busIndex: 0,
            channel: 0,
            controller: 0,
        };
        let mut map = vec![blank; count as usize];
        let list = Midi1ControllerParamIDAssignmentList {
            count,
            map: map.as_mut_ptr(),
        };
        // SAFETY: as above, and `list` has room for `count` assignments.
        let filled = unsafe { mapping.getMidi1ControllerAssignments(direction, &list) };
        assert_eq!(filled, kResultTrue, "a list as long as its count");
        map
    }

    /// Returns the assignable controllers in `IMidiMapping2`'s list of
    /// MIDI 2.0 controllers in `direction`, read as a host reads it, each as
    /// its proxy's id, its channel and its controller, numbered bank × 128 +
    /// index. [`midi2_registered`](Self::midi2_registered) returns the rest.
    #[cfg(test)]
    pub(crate) fn midi2_mappings(&self, direction: BusDirections) -> Vec<(u32, u8, u16)> {
        self.midi2_assignments(direction)
            .iter()
            .filter(|assigned| !is_registered(assigned.controller))
            .map(|assigned| {
                let Midi2Controller { byte1, byte2 } = assigned.controller;
                let number = (u16::from(byte1) << 7) | u16::from(byte2 & 0x7F);
                (assigned.pId, assigned.channel, number)
            })
            .collect()
    }

    /// Returns the registered controllers in `IMidiMapping2`'s list of
    /// MIDI 2.0 controllers in `direction`, read as a host reads it, in the
    /// list's order.
    #[cfg(test)]
    pub(crate) fn midi2_registered(&self, direction: BusDirections) -> Vec<MappedController> {
        self.midi2_assignments(direction)
            .iter()
            .map(MappedController::new)
            .filter(|mapped| mapped.registered)
            .collect()
    }

    /// Returns each proxy's id and bus in `IMidiMapping2`'s list of MIDI 2.0
    /// controllers in `direction`.
    #[cfg(test)]
    pub(crate) fn midi2_buses(&self, direction: BusDirections) -> Vec<(u32, i32)> {
        self.midi2_assignments(direction)
            .iter()
            .map(|assigned| (assigned.pId, assigned.busIndex))
            .collect()
    }

    /// Returns `IMidiMapping2`'s list of MIDI 2.0 controllers in `direction`,
    /// read as a host reads it.
    fn midi2_assignments(&self, direction: BusDirections) -> Vec<Midi2ControllerParamIDAssignment> {
        let Some(mapping) = self.controller.cast::<IMidiMapping2>() else {
            return Vec::new();
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces.
        let count = unsafe { mapping.getNumMidi2ControllerAssignments(direction) };
        let mut map = vec![blank_midi2(); count as usize];
        let list = Midi2ControllerParamIDAssignmentList {
            count,
            map: map.as_mut_ptr(),
        };
        // SAFETY: as above, and `list` has room for `count` assignments.
        let filled = unsafe { mapping.getMidi2ControllerAssignments(direction, &list) };
        assert_eq!(filled, kResultTrue, "a list as long as its count");
        map
    }

    /// Reads `IMidiMapping2`'s list of MIDI 2.0 controllers on the input into
    /// a list of `count`, as a host that counted it earlier does, with no
    /// room at all when `room` is false, and returns what the plugin
    /// answered.
    #[cfg(test)]
    pub(crate) fn read_midi2_list(&self, count: u32, room: bool) -> tresult {
        let Some(mapping) = self.controller.cast::<IMidiMapping2>() else {
            return kResultFalse;
        };
        let mut map = vec![blank_midi2(); count as usize];
        let list = Midi2ControllerParamIDAssignmentList {
            count,
            map: if room {
                map.as_mut_ptr()
            } else {
                std::ptr::null_mut()
            },
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `list` has room for `count` assignments or none.
        unsafe { mapping.getMidi2ControllerAssignments(BusDirections_::kInput, &list) }
    }

    /// Reports `controller` on `channel` of event bus `bus` as live MIDI 2.0
    /// input through `IMidiLearn2`, as a host does while it plays, and
    /// returns what the plugin answered.
    #[cfg(test)]
    pub(crate) fn live_midi2(&self, bus: i32, channel: u8, controller: Midi2Controller) -> tresult {
        let Some(learn) = self.controller.cast::<IMidiLearn2>() else {
            return kResultFalse;
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces.
        unsafe { learn.onLiveMidi2ControllerInput(bus, channel, controller) }
    }

    /// Returns what the plugin sent in the last block, as the host's output
    /// event list received it.
    ///
    /// The host copied each SysEx message's bytes as the plugin added it, as
    /// a host does, so a block on an audio side since changes none of them.
    #[cfg(test)]
    pub(crate) fn sent(&mut self) -> Vec<BusEvent<'_>> {
        self.sent_on_buses()
            .into_iter()
            .map(|(_, event)| event)
            .collect()
    }

    /// Returns what the plugin sent in the last block, as
    /// [`sent`](Self::sent) does, each with the bus that it went out on.
    #[cfg(test)]
    pub(crate) fn sent_on_buses(&mut self) -> Vec<(i32, BusEvent<'_>)> {
        let Blocks {
            sent, sent_sysex, ..
        } = &mut self.blocks;
        sent_sysex.clone_from(&sent.sysex.borrow());
        let list = sent.list.borrow().clone();
        let mut sysex: &[u8] = sent_sysex;
        list.iter()
            .filter_map(|event| Some((event.busIndex, BusEvent::from_vst(event, &mut sysex)?)))
            .collect()
    }

    /// Returns the proxy's id for `controller` on `channel` of event bus
    /// `bus`, as [`midi_mapping`](Self::midi_mapping) does for the first.
    pub(crate) fn midi_mapping_on(&self, bus: i32, channel: i16, controller: i16) -> Option<u32> {
        let mapping = self.controller.cast::<IMidiMapping>()?;
        assignment(&mapping, bus, channel, controller)
    }

    /// Returns the name and type of each event bus in `direction`, as a host
    /// reads them.
    #[cfg(test)]
    pub(crate) fn event_buses(&self, direction: BusDirection) -> Vec<(String, BusType)> {
        (0..)
            .take(self.event_bus_count(direction))
            .filter_map(|index| self.event_bus(direction, index).ok())
            .collect()
    }

    /// Returns the name and type of event bus `index` in `direction`, or the
    /// code that `getBusInfo` refuses it with.
    #[cfg(test)]
    pub(crate) fn event_bus(
        &self,
        direction: BusDirection,
        index: i32,
    ) -> Result<(String, BusType), tresult> {
        let event = MediaTypes_::kEvent as MediaType;
        // SAFETY: all zeros is a valid bus info, which the call overwrites.
        let mut info: BusInfo = unsafe { std::mem::zeroed() };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `info` is valid for writing one bus info during
        // the call.
        let found = unsafe { self.plugin.getBusInfo(event, direction, index, &mut info) };
        if found == kResultOk {
            Ok((wide(&info.name), info.busType))
        } else {
            Err(found)
        }
    }

    /// Activates event bus `index` in `direction`, or deactivates it, as a
    /// host does before it processes, and returns what `activateBus`
    /// answers.
    #[cfg(test)]
    pub(crate) fn activate_event_bus(
        &self,
        direction: BusDirection,
        index: i32,
        active: bool,
    ) -> tresult {
        let event = MediaTypes_::kEvent as MediaType;
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe {
            self.plugin
                .activateBus(event, direction, index, u8::from(active))
        }
    }

    /// Returns the note expressions that the plugin offers on `channel`, as
    /// VST3 type and title.
    #[cfg(test)]
    pub(crate) fn note_expressions(&self, channel: i16) -> Vec<(u32, String)> {
        self.expression_infos(0, channel)
            .iter()
            .map(|info| (info.typeId, wide(&info.title)))
            .collect()
    }

    /// Returns where each note expression that the plugin offers on
    /// `channel` rests, as VST3 type, default value and whether it is
    /// bipolar.
    #[cfg(test)]
    pub(crate) fn note_expression_rests(&self, channel: i16) -> Vec<(u32, f64, bool)> {
        let bipolar = NoteExpressionTypeFlags_::kIsBipolar as int32;
        self.expression_infos(0, channel)
            .iter()
            .map(|info| {
                let centred = info.flags & bipolar != 0;
                (info.typeId, info.valueDesc.defaultValue, centred)
            })
            .collect()
    }

    /// Returns what the plugin returns when the host calls
    /// `getVariationsInfo` on `bus` and `channel`, with room for the table
    /// if `room` and a null pointer if not, and the number of variations of
    /// each subclass in each of VST3's 17 classifications.
    pub(crate) fn articulation_info(
        &self,
        bus: i32,
        channel: i16,
        room: bool,
    ) -> (tresult, [[u8; 16]; 17]) {
        let Some(info) = self.controller.cast::<IInfo>() else {
            return (kNoInterface, [[0; 16]; 17]);
        };
        let empty = Variations { variation: [0; 16] };
        let mut table = ClassificationVariations {
            classification: [empty; 17],
        };
        let pointer = if room {
            &raw mut table
        } else {
            std::ptr::null_mut()
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `pointer` is null or valid for writing one table
        // during the call.
        let answer = unsafe { info.getVariationsInfo(bus, channel, pointer) };
        (answer, table.classification.map(|class| class.variation))
    }

    /// Returns the plugin's answer when the host asks for the info of note
    /// expression `index` on `bus` and `channel`, with room for the info or,
    /// without `room`, a null pointer. The room holds nothing yet, as a C++
    /// host's may, so Miri reports a plugin that reads it.
    #[cfg(test)]
    pub(crate) fn note_expression_answer(
        &self,
        bus: i32,
        channel: i16,
        index: i32,
        room: bool,
    ) -> tresult {
        let Some(expressions) = self.controller.cast::<INoteExpressionController>() else {
            return kNoInterface;
        };
        let mut info = MaybeUninit::<NoteExpressionTypeInfo>::uninit();
        let pointer = if room {
            info.as_mut_ptr()
        } else {
            std::ptr::null_mut()
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `pointer` is null or valid for writing one info
        // during the call.
        unsafe { expressions.getNoteExpressionInfo(bus, channel, index, pointer) }
    }

    /// Returns the info of each note expression that the plugin offers on
    /// `channel` of event bus `bus`.
    pub(crate) fn expression_infos(&self, bus: i32, channel: i16) -> Vec<NoteExpressionTypeInfo> {
        let Some(expressions) = self.controller.cast::<INoteExpressionController>() else {
            return Vec::new();
        };
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        let count = unsafe { expressions.getNoteExpressionCount(bus, channel) };
        (0..count)
            .filter_map(|index| {
                // SAFETY: all zeros is a valid info, which the call
                // overwrites.
                let mut info: NoteExpressionTypeInfo = unsafe { std::mem::zeroed() };
                // SAFETY: as above, and `info` is valid for writing one info
                // during the call.
                let read =
                    unsafe { expressions.getNoteExpressionInfo(bus, channel, index, &mut info) };
                (read == kResultOk).then_some(info)
            })
            .collect()
    }

    /// Returns the plugin's text for note expression `kind`'s `value` on
    /// `channel`, or `None` if it rejects the call.
    #[cfg(test)]
    pub(crate) fn expression_text(&self, channel: i16, kind: u32, value: f64) -> Option<String> {
        let expressions = self.controller.cast::<INoteExpressionController>()?;
        let mut text: String128 = [0; 128];
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `text` is valid for writing one `String128` during
        // the call.
        let result = unsafe {
            expressions.getNoteExpressionStringByValue(0, channel, kind, value, &mut text)
        };
        (result == kResultOk).then(|| wide(&text))
    }

    /// Returns the value that the plugin reads from `text` for note
    /// expression `kind` on `channel`, or `None` if it rejects the call.
    #[cfg(test)]
    pub(crate) fn expression_value(&self, channel: i16, kind: u32, text: &str) -> Option<f64> {
        let expressions = self.controller.cast::<INoteExpressionController>()?;
        let mut wide_text: String128 = [0; 128];
        copy_utf16(text, &mut wide_text);
        let mut value = 0.0;
        // SAFETY: the component is alive while this host holds its
        // interfaces, and during the call `wide_text` is a terminated
        // `String128` and `value` is valid for writing one value.
        let result = unsafe {
            expressions.getNoteExpressionValueByString(
                0,
                channel,
                kind,
                wide_text.as_ptr(),
                &mut value,
            )
        };
        (result == kResultOk).then_some(value)
    }

    /// Returns the output bus's silence flags after the last block: a bit per
    /// channel the plugin says is silent.
    pub fn silence_flags(&self) -> u64 {
        self.blocks.silence
    }

    /// Returns a side of this host for its audio thread, which processes
    /// blocks on a thread of its own while this one goes on.
    pub fn audio_side(&self) -> AudioSide<'_> {
        let mapping = self.controller.cast::<IMidiMapping>();
        AudioSide {
            blocks: Blocks::new(
                self.plugin.clone(),
                self.processor.clone(),
                self.component.may_reply(),
            ),
            midi: HostMidi::new(
                P::INFO.midi_groups,
                P::INFO.note_controllers,
                |channel, controller| assignment(mapping.as_ref()?, 0, channel, controller),
                P::INFO.registered_controllers,
                sent_events(self.component.may_reply()),
            ),
            host: PhantomData,
        }
    }

    /// Returns the saved block, through `getState`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer `getState` gave.
    #[expect(
        clippy::missing_panics_doc,
        reason = "the stream's class lists `IBStream`, so asking it for one cannot fail"
    )]
    pub fn save(&self) -> Result<Vec<u8>, Refused> {
        let stream = ComWrapper::new(Stream::default());
        let pointer = stream.as_com_ref::<IBStream>().expect("a stream").as_ptr();
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `pointer` is a live `IBStream` until `stream`
        // drops, after the call.
        let result = unsafe { self.plugin.getState(pointer) };
        Refused::check(result).map(|()| stream.bytes.borrow().clone())
    }

    /// Loads a block through `setState`, then hands the controller the same
    /// block, as a host does.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer of the first of the two calls that refused,
    /// for a block that is not a saved one say.
    #[expect(
        clippy::missing_panics_doc,
        reason = "the stream's class lists `IBStream`, so asking it for one cannot fail"
    )]
    pub fn load(&self, bytes: &[u8]) -> Result<(), Refused> {
        let stream = ComWrapper::new(Stream::default());
        stream.bytes.borrow_mut().extend_from_slice(bytes);
        let pointer = stream.as_com_ref::<IBStream>().expect("a stream").as_ptr();
        // SAFETY: the component is alive while this host holds its
        // interfaces, and `pointer` is a live `IBStream` until `stream`
        // drops, after both calls.
        unsafe {
            Refused::check(self.plugin.setState(pointer))?;
            stream.position.set(0);
            Refused::check(self.controller.setComponentState(pointer))
        }
    }

    /// Runs one main-thread tick, as the exporter's timer runs it.
    pub fn tick(&self) {
        self.component.tick();
    }

    /// Returns what the plugin told the host since the last call.
    pub fn calls(&self) -> Vec<HostCall> {
        std::mem::take(&mut *self.handler.calls.borrow_mut())
    }

    /// Returns `getLatencySamples`.
    pub fn latency(&self) -> u32 {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe { self.processor.getLatencySamples() }
    }

    /// Returns `getTailSamples`.
    pub fn tail(&self) -> u32 {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe { self.processor.getTailSamples() }
    }
}

impl<P: Plugin> Drop for TestHost<P> {
    fn drop(&mut self) {
        // SAFETY: the component is alive while this host holds its
        // interfaces, and the call passes no pointer.
        unsafe { self.plugin.terminate() };
        if !std::thread::panicking() {
            assert_eq!(
                self.faults(),
                self.provoked.get(),
                "faults at the boundary that the test did not provoke"
            );
        }
    }
}

/// One side's way to send blocks: its own parameter changes and pointer
/// lists, so the host's main thread and its audio side each have theirs.
struct Blocks {
    plugin: ComPtr<IComponent>,
    processor: ComPtr<IAudioProcessor>,
    changes: ComWrapper<Changes>,
    events: ComWrapper<Events>,
    /// What the plugin sent in the last block.
    sent: ComWrapper<Events>,
    /// The bytes of the SysEx that the plugin sent, copied out of `sent` for
    /// [`TestHost::sent`] to lend.
    #[cfg(test)]
    sent_sysex: Vec<u8>,
    inputs: Vec<*mut f32>,
    outputs: Vec<*mut f32>,
    /// The output bus's silence flags after the last block.
    silence: u64,
    /// What each block says of the host's song: whether it plays.
    song_plays: bool,
    /// Whether each block says that the host renders offline.
    offline: bool,
}

impl Blocks {
    /// Makes the lists, with room for MIDI-CI's replies among what the plugin
    /// sends if it `replies` in-band.
    fn new(plugin: ComPtr<IComponent>, processor: ComPtr<IAudioProcessor>, replies: bool) -> Self {
        Blocks {
            plugin,
            processor,
            changes: ComWrapper::new(Changes::new()),
            events: ComWrapper::new(Events::new(EVENTS, hapto_midi::BLOCK_SYSEX_BYTES)),
            sent: ComWrapper::new(Events::new(sent_events(replies), sent_sysex(replies))),
            #[cfg(test)]
            sent_sysex: Vec::new(),
            inputs: Vec::with_capacity(16),
            outputs: Vec::with_capacity(16),
            silence: 0,
            song_plays: false,
            offline: false,
        }
    }

    fn process(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
    ) -> Result<(), Refused> {
        self.apart(inputs, outputs, frames);
        self.fill(changes);
        self.send(frames, inputs.len())
    }

    /// Processes a block from `inputs` into `outputs` with what `midi` read
    /// of the block's MIDI and changes, then reads what the plugin sent into
    /// `out`, and returns how many packets reached the plugin in no form.
    fn process_midi(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        frames: usize,
        midi: &mut HostMidi,
        out: &mut crate::EventList,
    ) -> Result<u32, Refused> {
        self.apart(inputs, outputs, frames);
        self.changes.fill(midi.queues());
        self.events.fill_with(midi.events());
        let processed = self.send(frames, inputs.len());
        // The data events point at `midi`'s room, which the next block
        // fills again.
        self.events.clear();
        self.sent.lend_copies();
        let sent = self.sent.as_com_ref::<IEventList>().expect("events");
        // SAFETY: the list and the copies that it lends are this side's own,
        // and alive until the call returns.
        unsafe { midi.read_sent(sent, out) };
        processed.map(|()| midi.take_dropped())
    }

    /// Points the lists at `inputs` and `outputs`, each of at least
    /// `frames` frames.
    fn apart(&mut self, inputs: &[&[f32]], outputs: &mut [&mut [f32]], frames: usize) {
        assert!(inputs.iter().all(|channel| channel.len() >= frames));
        assert!(outputs.iter().all(|channel| channel.len() >= frames));
        self.inputs.clear();
        self.inputs
            .extend(inputs.iter().map(|channel| channel.as_ptr().cast_mut()));
        self.outputs.clear();
        self.outputs
            .extend(outputs.iter_mut().map(|channel| channel.as_mut_ptr()));
    }

    fn process_in_place(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
    ) -> Result<(), Refused> {
        let inputs = self.in_place(channels, frames);
        self.fill(changes);
        self.send(frames, inputs)
    }

    fn process_queues(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        let inputs = self.in_place(channels, frames);
        self.changes.fill(queues.iter().copied());
        self.send(frames, inputs)
    }

    #[cfg(test)]
    fn process_claiming(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        queue: (u32, &[(i32, f64)]),
        claimed: int32,
    ) -> Result<usize, Refused> {
        let inputs = self.in_place(channels, frames);
        self.changes.fill([queue].into_iter());
        if let Some(first) = self.changes.queues.borrow().first() {
            first.claimed.set(Some(claimed));
        }
        self.events.clear();
        self.send(frames, inputs)?;
        let queues = self.changes.queues.borrow();
        Ok(queues.first().map_or(0, |queue| queue.reads.get()))
    }

    fn process_events<'e>(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        events: impl Iterator<Item = (i32, BusEvent<'e>)>,
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        let inputs = self.in_place(channels, frames);
        self.changes.fill(queues.iter().copied());
        self.events.fill(events);
        let sent = self.send(frames, inputs);
        // The caller lends a SysEx message's bytes only for this call.
        self.events.clear();
        sent
    }

    fn flush(
        &mut self,
        events: &[BusEvent<'_>],
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        self.changes.fill(queues.iter().copied());
        self.events.fill(events.iter().map(|event| (0, *event)));
        let sent = self.send_with(0, None);
        // The caller lends a SysEx message's bytes only for this call.
        self.events.clear();
        sent
    }

    /// Points both lists at `channels`, the inputs only as many as the
    /// input bus has, and answers how many that is.
    fn in_place(&mut self, channels: &mut [&mut [f32]], frames: usize) -> usize {
        assert!(channels.iter().all(|channel| channel.len() >= frames));
        self.outputs.clear();
        self.outputs
            .extend(channels.iter_mut().map(|channel| channel.as_mut_ptr()));
        self.inputs.clear();
        self.inputs.extend_from_slice(&self.outputs);
        let mut arrangement: SpeakerArrangement = 0;
        // SAFETY: the component is alive while this side holds its
        // interfaces, and `arrangement` is valid for writing one arrangement.
        let result = unsafe {
            self.processor.getBusArrangement(
                BusDirections_::kInput as BusDirection,
                0,
                &mut arrangement,
            )
        };
        let inputs = if result == kResultOk {
            arrangement.count_ones() as usize
        } else {
            0
        };
        let count = self.inputs.len().min(inputs);
        self.inputs.truncate(count);
        count
    }

    fn fill(&self, changes: &[(u32, f64)]) {
        self.changes.fill(
            changes
                .iter()
                .map(|(id, value)| Queued(*id, Values::Start(std::slice::from_ref(value)))),
        );
    }

    fn send(&mut self, frames: usize, input_channels: usize) -> Result<(), Refused> {
        self.send_with(frames, Some(input_channels))
    }

    /// Sends one `process` call of `frames` frames, with the buses that hold
    /// `input_channels` inputs, or with none for `None`, as a flush has.
    fn send_with(&mut self, frames: usize, input_channels: Option<usize>) -> Result<(), Refused> {
        let buses = input_channels.is_some();
        let input_channels = input_channels.unwrap_or(0);
        // SAFETY: the component is alive while this side holds its
        // interfaces, and the call passes no pointer.
        let input_buses = unsafe {
            self.plugin.getBusCount(
                MediaTypes_::kAudio as int32,
                BusDirections_::kInput as int32,
            )
        };
        let mut input = AudioBusBuffers {
            numChannels: int32::try_from(input_channels).unwrap_or(0),
            silenceFlags: 0,
            __field0: AudioBusBuffers__type0 {
                channelBuffers32: self.inputs.as_mut_ptr(),
            },
        };
        let mut output = AudioBusBuffers {
            numChannels: int32::try_from(self.outputs.len()).unwrap_or(0),
            silenceFlags: 0,
            __field0: AudioBusBuffers__type0 {
                channelBuffers32: self.outputs.as_mut_ptr(),
            },
        };
        let changes = self
            .changes
            .as_com_ref::<IParameterChanges>()
            .expect("parameter changes")
            .as_ptr();
        let events = self
            .events
            .as_com_ref::<IEventList>()
            .expect("events")
            .as_ptr();
        self.sent.clear();
        let sent = self
            .sent
            .as_com_ref::<IEventList>()
            .expect("events")
            .as_ptr();
        // SAFETY: every field is a number or a struct of numbers, for which
        // zero is a value.
        let mut context: ProcessContext = unsafe { std::mem::zeroed() };
        if self.song_plays {
            context.state = StatesAndFlags_::kPlaying as uint32;
        }
        let mode = if self.offline {
            ProcessModes_::kOffline
        } else {
            ProcessModes_::kRealtime
        };
        let mut data = ProcessData {
            processMode: mode as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            numSamples: int32::try_from(frames).unwrap_or(int32::MAX),
            numInputs: if buses { input_buses } else { 0 },
            numOutputs: i32::from(buses),
            inputs: if buses {
                &raw mut input
            } else {
                std::ptr::null_mut()
            },
            outputs: if buses {
                &raw mut output
            } else {
                std::ptr::null_mut()
            },
            inputParameterChanges: changes,
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: events,
            outputEvents: sent,
            processContext: &raw mut context,
        };
        // SAFETY: the component is alive while this side holds its
        // interfaces. `data`, its context and its two buses, or none for a
        // flush, live through the call. Each bus's channel list holds
        // `numChannels` pointers into buffers that the callers above borrow for
        // at least `frames` floats. The changes, their queues and the events
        // are this side's objects, alive throughout, and the caller lends each
        // SysEx message's bytes for the call.
        let processed = unsafe { self.processor.process(&mut data) };
        self.silence = output.silenceFlags;
        Refused::check(processed)
    }
}

/// A test host's audio thread: it sends blocks, on a thread of its own,
/// while the host's main thread goes on. Made by
/// [`TestHost::audio_side`], and no longer-lived than the host.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::TestHost;
///
/// let host = TestHost::<Gain>::new();
/// let id = host.parameter(0).expect("listed").id;
/// host.setup(48_000.0, 4)?;
/// host.activate()?;
/// host.start()?;
///
/// // The host's audio thread gets a side of its own and sends blocks on it.
/// let mut audio = host.audio_side();
/// std::thread::scope(|scope| {
///     scope.spawn(move || {
///         let (mut left, mut right) = ([1.0_f32; 4], [1.0_f32; 4]);
///         let block = &mut [&mut left[..], &mut right[..]];
///         assert_eq!(audio.process_in_place(block, 4, &[(id, 0.0)]), Ok(()));
///         assert!(left[0] < 0.1);
///     });
/// });
/// # Ok::<(), hapto_host::vst3::Refused>(())
/// ```
pub struct AudioSide<'a> {
    blocks: Blocks,
    /// What it makes of MIDI for the plugin, and of what the plugin sends.
    midi: HostMidi,
    host: PhantomData<&'a ()>,
}

// SAFETY: its changes object, its queues and the pool of points they share
// are its own, and no other reference reaches them. The component sees them
// only during a `process` call that this side makes, and every `Rc` of the
// pool is inside the changes object, so moving the side moves all access to
// them. Its pointer lists and its MIDI's data events are refilled at each
// block and read only during it. Its interfaces are `ComPtr`s to a
// component that is `Send` and `Sync`.
unsafe impl Send for AudioSide<'_> {}

impl AudioSide<'_> {
    /// Says in every later block of this side that the host renders offline.
    #[cfg(test)]
    pub(crate) fn render_offline(&mut self) {
        self.blocks.offline = true;
    }

    /// As [`TestHost::process_events`], on this side's thread.
    #[cfg(test)]
    pub(crate) fn process_events(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        events: &[BusEvent<'_>],
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        let on_first = events.iter().map(|event| (0, *event));
        self.blocks
            .process_events(channels, frames, on_first, queues)
    }

    /// As [`TestHost::process`], on this side's thread.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
    ) -> Result<(), Refused> {
        self.blocks.process(inputs, outputs, frames, changes)
    }

    /// As [`TestHost::process_in_place`], on this side's thread.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process_in_place(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
    ) -> Result<(), Refused> {
        self.blocks.process_in_place(channels, frames, changes)
    }

    /// As [`TestHost::process_queues`], on this side's thread.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process_queues(
        &mut self,
        channels: &mut [&mut [f32]],
        frames: usize,
        queues: &[(u32, &[(i32, f64)])],
    ) -> Result<(), Refused> {
        self.blocks.process_queues(channels, frames, queues)
    }

    /// Processes `frames` frames from `inputs` into `outputs`, with
    /// `changes`, each a parameter's id and value, at the block's start, and
    /// `midi` played into the plugin as a VST3 host plays it. The plugin's
    /// MIDI goes into `out` as packets, and `out` counts what finds no room
    /// there.
    ///
    /// A host turns MIDI into VST3's note and data events, into points on
    /// the proxies that [`TestHost::midi_mapping`] returns, and into points
    /// on the parameters that the plugin's
    /// [`registered_controllers`](crate::PluginInfo::registered_controllers)
    /// are tied to. The test host takes those controllers from the plugin's
    /// info, as the exporter lists them, so making an audio side calls
    /// nothing of the plugin's. It turns the plugin's events back into
    /// packets as Hapto's VST3 exporter reads a host's. The test host's module
    /// docs say what each message becomes.
    ///
    /// Returns how many of `midi`'s packets reached the plugin in no form,
    /// because VST3 has none for them, the plugin maps no proxy to their
    /// controller, or the block had no room. An attribute that is left off
    /// a note that plays counts too. It allocates nothing.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer to `process`.
    ///
    /// # Panics
    ///
    /// If a buffer is shorter than `frames`.
    pub fn process_midi(
        &mut self,
        inputs: &[&[f32]],
        outputs: &mut [&mut [f32]],
        frames: usize,
        changes: &[(u32, f64)],
        midi: &[crate::Event],
        out: &mut crate::EventList,
    ) -> Result<u32, Refused> {
        self.midi.read(midi, changes);
        self.blocks
            .process_midi(inputs, outputs, frames, &mut self.midi, out)
    }

    /// Returns the output bus's silence flags after this side's last block.
    pub fn silence_flags(&self) -> u64 {
        self.blocks.silence
    }
}

impl std::fmt::Debug for AudioSide<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioSide").finish_non_exhaustive()
    }
}

fn arrangement(channels: usize) -> SpeakerArrangement {
    match channels {
        0 => SpeakerArr::kEmpty,
        1 => SpeakerArr::kMono,
        2 => SpeakerArr::kStereo,
        _ => SpeakerArr::k51,
    }
}

/// Returns the id of the parameter that `mapping` gives `controller` on
/// `channel` of event bus `bus`.
fn assignment(
    mapping: &ComPtr<IMidiMapping>,
    bus: i32,
    channel: i16,
    controller: i16,
) -> Option<u32> {
    let mut id = 0;
    // SAFETY: `mapping` holds a reference to the component, which keeps it
    // alive, and `id` is valid for writing one id during the call.
    let found = unsafe { mapping.getMidiControllerAssignment(bus, channel, controller, &mut id) };
    (found == kResultTrue).then_some(id)
}

fn wide(text: &[u16]) -> String {
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

/// The host's component handler: records each call, and offers a menu for
/// each parameter, as `IComponentHandler3` does.
#[derive(Default)]
pub(super) struct Recorder {
    pub(super) calls: RefCell<Vec<HostCall>>,
    /// What its parameter menus saw.
    pub(super) menus: Rc<RefCell<MenuLog>>,
}

impl Class for Recorder {
    type Interfaces = (IComponentHandler, IComponentHandler2, IComponentHandler3);
}

impl IComponentHandler2Trait for Recorder {
    unsafe fn setDirty(&self, state: TBool) -> tresult {
        self.calls.borrow_mut().push(HostCall::Dirty(state != 0));
        kResultOk
    }

    unsafe fn requestOpenEditor(&self, _: FIDString) -> tresult {
        kNotImplemented
    }

    unsafe fn startGroupEdit(&self) -> tresult {
        kNotImplemented
    }

    unsafe fn finishGroupEdit(&self) -> tresult {
        kNotImplemented
    }
}

impl IComponentHandlerTrait for Recorder {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.calls.borrow_mut().push(HostCall::Begin(id));
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, normalized: ParamValue) -> tresult {
        self.calls
            .borrow_mut()
            .push(HostCall::Perform(id, normalized));
        kResultOk
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.calls.borrow_mut().push(HostCall::End(id));
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.calls.borrow_mut().push(HostCall::Restart(flags));
        kResultOk
    }
}

/// The test host's usual items in each parameter's menu: a label, its flags
/// and its tag. The last is in a group.
const HOST_ITEMS: [(&str, int32, int32); 5] = [
    ("Edit Automation", 0, 1),
    ("", kIsSeparator as int32, 0),
    ("Quick Controls", kIsGroupStart as int32, 0),
    ("Assign to QC 1", 0, 2),
    ("Quick Controls", kIsGroupEnd as int32, 0),
];

/// What the host's parameter menus saw, as a test reads it.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct HostMenuSeen {
    /// The last menu's parameter.
    pub(crate) param: Option<u32>,
    /// The plugin's items in it, as each one's label and flags.
    pub(crate) added: Vec<(String, i32)>,
    /// Where it popped up.
    pub(crate) popped: Option<(i32, i32)>,
}

/// What the test host's parameter menus offer and saw: the host's own
/// items, the last menu's parameter, the plugin's items in it, where it
/// popped up, and the host's own items that ran in any menu.
pub(super) struct MenuLog {
    /// The host's own items in each menu: a label, its flags and its tag.
    pub(super) own: Vec<(&'static str, int32, int32)>,
    pub(super) param: Option<ParamID>,
    /// Each of the plugin's items as it added it: its label, flags and tag,
    /// and the target that runs it.
    pub(super) added: Vec<(String, int32, int32, Option<ComPtr<IContextMenuTarget>>)>,
    pub(super) popped: Option<(int32, int32)>,
    /// The tags of the host's own items that ran.
    pub(super) ran: Vec<int32>,
}

impl Default for MenuLog {
    fn default() -> Self {
        MenuLog {
            own: HOST_ITEMS.to_vec(),
            param: None,
            added: Vec::new(),
            popped: None,
            ran: Vec::new(),
        }
    }
}

/// One parameter's menu, as the test host offers it.
struct FakeMenu {
    log: Rc<RefCell<MenuLog>>,
    /// What runs the host's own items, which `getItem` lends without a
    /// reference, as JUCE's host does.
    host_target: Option<ComPtr<IContextMenuTarget>>,
}

impl Class for FakeMenu {
    type Interfaces = (IContextMenu,);
}

impl IContextMenuTrait for FakeMenu {
    unsafe fn getItemCount(&self) -> int32 {
        let log = self.log.borrow();
        let count = log.own.len() + log.added.len();
        int32::try_from(count).unwrap_or(int32::MAX)
    }

    unsafe fn getItem(
        &self,
        index: int32,
        item: *mut IContextMenuItem,
        target: *mut *mut IContextMenuTarget,
    ) -> tresult {
        let Ok(index) = usize::try_from(index) else {
            return kInvalidArgument;
        };
        // SAFETY: the SDK's contract: both are valid for writing one value.
        let (Some(item), Some(target)) = (unsafe { item.as_mut() }, unsafe { target.as_mut() })
        else {
            return kInvalidArgument;
        };
        let log = self.log.borrow();
        let (text, flags, tag, runs) = if let Some(&(text, flags, tag)) = log.own.get(index) {
            let runs = self.host_target.as_ref().filter(|_| flags == 0);
            (text.to_owned(), flags, tag, runs.map(ComPtr::as_ptr))
        } else if let Some((text, flags, tag, runs)) = log.added.get(index - log.own.len()) {
            (
                text.clone(),
                *flags,
                *tag,
                runs.as_ref().map(ComPtr::as_ptr),
            )
        } else {
            return kInvalidArgument;
        };
        item.name = [0; 128];
        copy_utf16(&text, &mut item.name);
        item.flags = flags;
        item.tag = tag;
        // Lent, with no reference of the caller's, as JUCE's host lends it.
        *target = runs.unwrap_or(std::ptr::null_mut());
        kResultOk
    }

    unsafe fn addItem(
        &self,
        item: *const IContextMenuItem,
        target: *mut IContextMenuTarget,
    ) -> tresult {
        // SAFETY: the SDK's contract: `item` is valid for reading one item.
        let Some(item) = (unsafe { item.as_ref() }) else {
            return kInvalidArgument;
        };
        // SAFETY: the name is NUL-terminated within its 128 units.
        let text = unsafe { read_utf16(item.name.as_ptr(), item.name.len()) }.unwrap_or_default();
        // SAFETY: a target is null or one the plugin keeps alive, and the
        // menu takes a reference to it, as a host does.
        let runs = unsafe { ComRef::from_raw(target) }.map(|target| target.to_com_ptr());
        self.log
            .borrow_mut()
            .added
            .push((text, item.flags, item.tag, runs));
        kResultOk
    }

    unsafe fn removeItem(
        &self,
        _item: *const IContextMenuItem,
        _target: *mut IContextMenuTarget,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn popup(&self, x: int32, y: int32) -> tresult {
        self.log.borrow_mut().popped = Some((x, y));
        kResultOk
    }
}

/// What runs the test host's own menu items. It records the tag of each one
/// that runs.
struct HostTarget {
    log: Rc<RefCell<MenuLog>>,
}

impl Class for HostTarget {
    type Interfaces = (IContextMenuTarget,);
}

impl IContextMenuTargetTrait for HostTarget {
    unsafe fn executeMenuItem(&self, tag: int32) -> tresult {
        self.log.borrow_mut().ran.push(tag);
        kResultOk
    }
}

impl IComponentHandler3Trait for Recorder {
    unsafe fn createContextMenu(
        &self,
        _view: *mut IPlugView,
        param: *const ParamID,
    ) -> *mut IContextMenu {
        {
            let mut log = self.menus.borrow_mut();
            // SAFETY: the SDK's contract: `param` is null or valid for reading.
            log.param = unsafe { param.as_ref() }.copied();
            log.added.clear();
            log.popped = None;
        }
        let host_target = ComWrapper::new(HostTarget {
            log: Rc::clone(&self.menus),
        });
        let menu = ComWrapper::new(FakeMenu {
            log: Rc::clone(&self.menus),
            host_target: host_target.to_com_ptr::<IContextMenuTarget>(),
        });
        menu.to_com_ptr::<IContextMenu>()
            .map_or(std::ptr::null_mut(), ComPtr::into_raw)
    }
}

/// The most queues that one block holds without allocating. Every host makes
/// them all, so it makes fewer under Miri.
const QUEUES: usize = if cfg!(miri) { 16 } else { 256 };
/// The most points that one block's queues hold between them without
/// allocating. [`AudioSide::process_midi`] puts each MIDI controller's values
/// on a queue, so a fast sweep puts many points on one queue, and MPE puts
/// points on many queues at once. Fewer under Miri, which takes seconds to
/// fill them.
const POINTS: usize = if cfg!(miri) { 512 } else { 4096 };

/// A block's points, which its queues share.
type Pool = Rc<RefCell<Vec<(i32, f64)>>>;

/// One parameter's points for a block.
struct Queue {
    id: Cell<u32>,
    pool: Pool,
    /// Where its points start and end in the pool.
    points: Cell<(usize, usize)>,
    /// How many points it reports, if a broken host claims more.
    claimed: Cell<Option<int32>>,
    /// How many points the plugin requested.
    reads: Cell<usize>,
}

impl Queue {
    fn new(pool: Pool) -> Self {
        Queue {
            id: Cell::new(0),
            pool,
            points: Cell::new((0, 0)),
            claimed: Cell::new(None),
            reads: Cell::new(0),
        }
    }
}

/// A queue to send: a host id and its points, as `(offset, 0..1)`.
struct Queued<'a>(u32, Values<'a>);

/// A queue's points: given with offsets, or one value at the block's start.
enum Values<'a> {
    Placed(&'a [(i32, f64)]),
    Start(&'a [f64]),
}

impl<'a> From<(u32, &'a [(i32, f64)])> for Queued<'a> {
    fn from((id, points): (u32, &'a [(i32, f64)])) -> Self {
        Queued(id, Values::Placed(points))
    }
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> int32 {
        let (start, end) = self.points.get();
        self.claimed
            .get()
            .unwrap_or_else(|| int32::try_from(end - start).unwrap_or(int32::MAX))
    }

    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        self.reads.set(self.reads.get().saturating_add(1));
        let (start, end) = self.points.get();
        let pool = self.pool.borrow();
        let point = usize::try_from(index)
            .ok()
            .filter(|&index| index < end - start)
            .and_then(|index| pool.get(start + index));
        let (Some(&(at, normalized)), false, false) = (point, offset.is_null(), value.is_null())
        else {
            return kInvalidArgument;
        };
        // SAFETY: the exporter passes room for the point; both pointers are
        // non-null here.
        unsafe {
            *offset = at;
            *value = normalized;
        }
        kResultOk
    }

    unsafe fn addPoint(&self, _offset: int32, _value: ParamValue, _index: *mut int32) -> tresult {
        kResultFalse
    }
}

/// A block's parameter changes, one queue each.
struct Changes {
    queues: RefCell<Vec<ComWrapper<Queue>>>,
    pool: Pool,
    count: Cell<usize>,
}

impl Changes {
    /// Room for [`QUEUES`] changes a block with [`POINTS`] points between
    /// them, so a block within that allocates nothing.
    fn new() -> Self {
        let pool = Rc::new(RefCell::new(Vec::with_capacity(POINTS)));
        Changes {
            queues: RefCell::new(
                (0..QUEUES)
                    .map(|_| ComWrapper::new(Queue::new(Rc::clone(&pool))))
                    .collect(),
            ),
            pool,
            count: Cell::new(0),
        }
    }

    fn fill<'a, S: Into<Queued<'a>>>(&self, sends: impl ExactSizeIterator<Item = S>) {
        let count = sends.len();
        let mut queues = self.queues.borrow_mut();
        while queues.len() < count {
            queues.push(ComWrapper::new(Queue::new(Rc::clone(&self.pool))));
        }
        let mut pool = self.pool.borrow_mut();
        pool.clear();
        for (queue, send) in queues.iter().zip(sends) {
            let Queued(id, points) = send.into();
            queue.id.set(id);
            queue.claimed.set(None);
            queue.reads.set(0);
            let start = pool.len();
            match points {
                Values::Placed(points) => pool.extend_from_slice(points),
                Values::Start(values) => pool.extend(values.iter().map(|&value| (0, value))),
            }
            queue.points.set((start, pool.len()));
        }
        self.count.set(count);
    }
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        int32::try_from(self.count.get()).unwrap_or(int32::MAX)
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        let queues = self.queues.borrow();
        usize::try_from(index)
            .ok()
            .filter(|&index| index < self.count.get())
            .and_then(|index| queues.get(index))
            .and_then(ComWrapper::as_com_ref::<IParamValueQueue>)
            .map_or(std::ptr::null_mut(), |queue| queue.as_ptr())
    }

    unsafe fn addParameterData(
        &self,
        _id: *const ParamID,
        _index: *mut int32,
    ) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

/// An event that a host sends on the plugin's event bus, as VST3 carries
/// it, for [`TestHost::process_events`].
///
/// A note's events carry the host's `id`, or -1 for none. Velocity and
/// pressure run from 0 to 1, and tuning is in cents.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::vst3::{BusEvent, TestHost};
///
/// let mut host = TestHost::<Gain>::new();
/// host.setup(48_000.0, 4)?;
/// host.activate()?;
/// host.start()?;
/// // Middle C at frame 1 with the host's note id 7, and a SysEx message.
/// let events = [
///     BusEvent::NoteOn { offset: 1, channel: 0, pitch: 60, velocity: 1.0, tuning: 0.0, id: 7 },
///     BusEvent::SysEx { offset: 2, bytes: &[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7] },
/// ];
/// let (mut left, mut right) = ([1.0_f32; 4], [1.0_f32; 4]);
/// host.process_events(&mut [&mut left[..], &mut right[..]], 4, &events, &[])?;
/// // The gain takes no MIDI, so its output is unchanged.
/// assert_eq!(left, [1.0; 4]);
/// # Ok::<(), hapto_host::vst3::Refused>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BusEvent<'a> {
    /// A note starting.
    NoteOn {
        /// The frame of the block.
        offset: i32,
        /// The channel, 0 to 15.
        channel: i16,
        /// The key, 0 to 127.
        pitch: i16,
        /// From 0 to 1.
        velocity: f32,
        /// In cents from the key.
        tuning: f32,
        /// The host's id for the note.
        id: i32,
    },
    /// A note ending.
    NoteOff {
        /// The frame of the block.
        offset: i32,
        /// The channel, 0 to 15.
        channel: i16,
        /// The key, 0 to 127.
        pitch: i16,
        /// From 0 to 1.
        velocity: f32,
        /// The host's id for the note.
        id: i32,
    },
    /// A note's pressure.
    Pressure {
        /// The frame of the block.
        offset: i32,
        /// The channel, 0 to 15.
        channel: i16,
        /// The key, 0 to 127.
        pitch: i16,
        /// From 0 to 1.
        pressure: f32,
        /// The host's id for the note.
        id: i32,
    },
    /// A note expression of one of VST3's types, for a note with a host id.
    Expression {
        /// The frame of the block.
        offset: i32,
        /// The host's id for the note.
        id: i32,
        /// VST3's type, such as 0 (volume), 2 (tuning) or 5 (brightness).
        kind: u32,
        /// From 0 to 1, as VST3 normalizes it.
        value: f64,
    },
    /// A note expression with an integer value, which VST 3.8 uses for a
    /// note's MIDI 2.0 attribute.
    IntExpression {
        /// The frame of the block.
        offset: i32,
        /// The host's id for the note.
        id: i32,
        /// VST3's type, such as 203016 for a note-on's attribute of type
        /// 0x10.
        kind: u32,
        /// Its value, whose low 16 bits hold an attribute's data.
        value: u64,
    },
    /// A whole SysEx message.
    SysEx {
        /// The frame of the block.
        offset: i32,
        /// Its bytes, F0 to F7.
        bytes: &'a [u8],
    },
    /// A MIDI 1.0 controller, channel pressure, pitch bend or program
    /// change, as VST3 carries the plugin's output, and as a host built on
    /// JUCE sends a program change. A host sends the rest through the
    /// proxies.
    Controller {
        /// The frame of the block.
        offset: i32,
        /// The channel, 0 to 15.
        channel: i16,
        /// The controller (0 to 127), or VST3's number for channel pressure
        /// (128), the pitch bend (129) or a program change (130).
        controller: u8,
        /// The value (0 to 127), or the pitch bend's low 7 bits.
        value: int8,
        /// The pitch bend's high 7 bits, or 0 for the rest.
        value2: int8,
    },
}

impl<'a> BusEvent<'a> {
    /// Converts a VST3 event that the plugin added, if it is one of these,
    /// with a SysEx message's bytes taken from the front of `sysex`, where
    /// the host copied them.
    #[cfg(test)]
    fn from_vst(event: &Event, sysex: &mut &'a [u8]) -> Option<BusEvent<'a>> {
        let offset = event.sampleOffset;
        Some(match event.r#type {
            NOTE_ON => {
                // SAFETY: the type says which of the union's fields is set.
                let on = unsafe { event.__field0.noteOn };
                BusEvent::NoteOn {
                    offset,
                    channel: on.channel,
                    pitch: on.pitch,
                    velocity: on.velocity,
                    tuning: on.tuning,
                    id: on.noteId,
                }
            }
            NOTE_OFF => {
                // SAFETY: the type says which of the union's fields is set.
                let off = unsafe { event.__field0.noteOff };
                BusEvent::NoteOff {
                    offset,
                    channel: off.channel,
                    pitch: off.pitch,
                    velocity: off.velocity,
                    id: off.noteId,
                }
            }
            POLY_PRESSURE => {
                // SAFETY: the type says which of the union's fields is set.
                let pressure = unsafe { event.__field0.polyPressure };
                BusEvent::Pressure {
                    offset,
                    channel: pressure.channel,
                    pitch: pressure.pitch,
                    pressure: pressure.pressure,
                    id: pressure.noteId,
                }
            }
            EXPRESSION => {
                // SAFETY: the type says which of the union's fields is set.
                let value = unsafe { event.__field0.noteExpressionValue };
                BusEvent::Expression {
                    offset,
                    id: value.noteId,
                    kind: value.typeId,
                    value: value.value,
                }
            }
            INT_EXPRESSION => {
                // SAFETY: the type says which of the union's fields is set.
                let value = unsafe { event.__field0.noteExpressionIntValue };
                BusEvent::IntExpression {
                    offset,
                    id: value.noteId,
                    kind: value.typeId,
                    value: value.value,
                }
            }
            DATA => {
                // SAFETY: the type says which of the union's fields is set.
                let size = unsafe { event.__field0.data }.size as usize;
                let (bytes, rest) = sysex.split_at_checked(size)?;
                *sysex = rest;
                BusEvent::SysEx { offset, bytes }
            }
            LEGACY_CC_OUT => {
                // SAFETY: the type says which of the union's fields is set.
                let out = unsafe { event.__field0.midiCCOut };
                BusEvent::Controller {
                    offset,
                    channel: i16::from(out.channel),
                    controller: out.controlNumber,
                    value: out.value,
                    value2: out.value2,
                }
            }
            _ => return None,
        })
    }

    /// Converts the event to VST3's form, with its bytes borrowed for as long
    /// as `self`'s are.
    #[expect(
        clippy::too_many_lines,
        reason = "each arm builds one of VST3's event structs"
    )]
    fn to_vst(self) -> Event {
        let mut event = blank(0, 0);
        match self {
            BusEvent::NoteOn {
                offset,
                channel,
                pitch,
                velocity,
                tuning,
                id,
            } => {
                event.sampleOffset = offset;
                event.r#type = NOTE_ON;
                event.__field0.noteOn = NoteOnEvent {
                    channel,
                    pitch,
                    tuning,
                    velocity,
                    length: 0,
                    noteId: id,
                };
            }
            BusEvent::NoteOff {
                offset,
                channel,
                pitch,
                velocity,
                id,
            } => {
                event.sampleOffset = offset;
                event.r#type = NOTE_OFF;
                event.__field0.noteOff = NoteOffEvent {
                    channel,
                    pitch,
                    velocity,
                    noteId: id,
                    tuning: 0.0,
                };
            }
            BusEvent::Pressure {
                offset,
                channel,
                pitch,
                pressure,
                id,
            } => {
                event.sampleOffset = offset;
                event.r#type = POLY_PRESSURE;
                event.__field0.polyPressure = PolyPressureEvent {
                    channel,
                    pitch,
                    pressure,
                    noteId: id,
                };
            }
            BusEvent::Expression {
                offset,
                id,
                kind,
                value,
            } => {
                event.sampleOffset = offset;
                event.r#type = EXPRESSION;
                event.__field0.noteExpressionValue = NoteExpressionValueEvent {
                    typeId: kind,
                    noteId: id,
                    value,
                };
            }
            BusEvent::IntExpression {
                offset,
                id,
                kind,
                value,
            } => {
                event.sampleOffset = offset;
                event.r#type = INT_EXPRESSION;
                event.__field0.noteExpressionIntValue = NoteExpressionIntValueEvent {
                    typeId: kind,
                    noteId: id,
                    value,
                };
            }
            BusEvent::SysEx { offset, bytes } => {
                event.sampleOffset = offset;
                event.r#type = DATA;
                event.__field0.data = DataEvent {
                    size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                    r#type: SYSEX,
                    bytes: bytes.as_ptr(),
                };
            }
            BusEvent::Controller {
                offset,
                channel,
                controller,
                value,
                value2,
            } => {
                event.sampleOffset = offset;
                event.r#type = LEGACY_CC_OUT;
                event.__field0.midiCCOut = LegacyMIDICCOutEvent {
                    controlNumber: controller,
                    channel: int8::try_from(channel).unwrap_or(0),
                    value,
                    value2,
                };
            }
        }
        event
    }
}

/// The most events one block's list holds without allocating, which is as
/// many as the engine takes in a block and as many as it sends.
const EVENTS: usize = crate::engine::EVENTS;

/// Returns the most events that a plugin sends in a block, with MIDI-CI's
/// replies beside its own if it `replies` in-band.
fn sent_events(replies: bool) -> usize {
    EVENTS + if replies { REPLY_ROOM } else { 0 }
}

/// Returns the most bytes of SysEx that a plugin sends in a block, with
/// MIDI-CI's replies beside its own if it `replies` in-band.
fn sent_sysex(replies: bool) -> usize {
    hapto_midi::BLOCK_SYSEX_BYTES + if replies { REPLY_BYTES } else { 0 }
}

/// A block's events on the event bus.
struct Events {
    list: RefCell<Vec<Event>>,
    /// The bytes of each SysEx message the plugin added, in order. A host
    /// copies them, because the plugin writes its next block's SysEx into
    /// the same room. The data events in `list` point at none of them until
    /// [`lend_copies`](Self::lend_copies) points them there.
    sysex: RefCell<Vec<u8>>,
}

impl Events {
    /// Makes a list with room for `events` events and copies of `sysex` bytes
    /// of SysEx, which is as much as the plugin's out path holds a block, so
    /// a copy allocates nothing.
    fn new(events: usize, sysex: usize) -> Self {
        Events {
            list: RefCell::new(Vec::with_capacity(events)),
            sysex: RefCell::new(Vec::with_capacity(sysex)),
        }
    }

    fn clear(&self) {
        self.list.borrow_mut().clear();
        self.sysex.borrow_mut().clear();
    }

    /// Fills the list with `events`, each on the bus that it names.
    fn fill<'e>(&self, events: impl Iterator<Item = (i32, BusEvent<'e>)>) {
        self.fill_with(events.map(|(bus, event)| {
            let mut event = event.to_vst();
            event.busIndex = bus;
            event
        }));
    }

    /// Fills the list with `events`, which are in VST3's form already.
    fn fill_with(&self, events: impl Iterator<Item = Event>) {
        let mut list = self.list.borrow_mut();
        list.clear();
        list.extend(events);
    }

    /// Points each data event that the plugin added at its bytes among the
    /// copies, so the list reads as a host's list does until the next block.
    fn lend_copies(&self) {
        let mut list = self.list.borrow_mut();
        let sysex = self.sysex.borrow();
        let mut rest: &[u8] = &sysex;
        for event in list.iter_mut().filter(|event| event.r#type == DATA) {
            // SAFETY: the type says which of the union's fields is set.
            let data = unsafe { &mut event.__field0.data };
            data.bytes = match rest.split_at_checked(data.size as usize) {
                Some((bytes, after)) => {
                    rest = after;
                    bytes.as_ptr()
                }
                None => std::ptr::null(),
            };
        }
    }
}

impl Class for Events {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for Events {
    unsafe fn getEventCount(&self) -> int32 {
        int32::try_from(self.list.borrow().len()).unwrap_or(int32::MAX)
    }

    unsafe fn getEvent(&self, index: int32, event: *mut Event) -> tresult {
        let list = self.list.borrow();
        let found = usize::try_from(index)
            .ok()
            .and_then(|index| list.get(index));
        // SAFETY: the exporter passes room for one event, or null.
        match (found, unsafe { event.as_mut() }) {
            (Some(found), Some(event)) => {
                *event = *found;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn addEvent(&self, event: *mut Event) -> tresult {
        // SAFETY: the plugin passes one event to copy, or null.
        let Some(&event) = (unsafe { event.as_ref() }) else {
            return kInvalidArgument;
        };
        let mut event = event;
        if event.r#type == DATA {
            // SAFETY: the type says which of the union's fields is set.
            let data = unsafe { &mut event.__field0.data };
            if data.bytes.is_null() {
                return kInvalidArgument;
            }
            // SAFETY: the plugin's bytes are valid for reading `size` bytes
            // until this call returns, as the SDK promises an added event's.
            let bytes = unsafe { std::slice::from_raw_parts(data.bytes, data.size as usize) };
            self.sysex.borrow_mut().extend_from_slice(bytes);
            data.bytes = std::ptr::null();
        }
        self.list.borrow_mut().push(event);
        kResultOk
    }
}

/// A memory stream.
#[derive(Default)]
pub(super) struct Stream {
    pub(super) bytes: RefCell<Vec<u8>>,
    pub(super) position: Cell<usize>,
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, count: int32, read: *mut int32) -> tresult {
        let bytes = self.bytes.borrow();
        let start = self.position.get().min(bytes.len());
        let length = usize::try_from(count).unwrap_or(0).min(bytes.len() - start);
        if length > 0 && buffer.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller passes room for `count` bytes; `length` is at
        // most that.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes[start..].as_ptr(), buffer.cast::<u8>(), length);
        }
        self.position.set(start + length);
        if !read.is_null() {
            // SAFETY: the caller passes room for the count.
            unsafe { *read = length as int32 };
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, count: int32, written: *mut int32) -> tresult {
        let length = usize::try_from(count).unwrap_or(0);
        if length > 0 && buffer.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the caller passes `count` bytes.
        let source =
            unsafe { std::slice::from_raw_parts(buffer.cast::<u8>().cast_const(), length) };
        let mut bytes = self.bytes.borrow_mut();
        let start = self.position.get().min(bytes.len());
        bytes.truncate(start);
        bytes.extend_from_slice(source);
        self.position.set(start + length);
        if !written.is_null() {
            // SAFETY: the caller passes room for the count.
            unsafe { *written = length as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, position: int64, mode: int32, result: *mut int64) -> tresult {
        let length = self.bytes.borrow().len() as int64;
        let base = match mode {
            0 => 0,
            1 => self.position.get() as int64,
            2 => length,
            _ => return kInvalidArgument,
        };
        let target = (base + position).clamp(0, length);
        self.position.set(target as usize);
        if !result.is_null() {
            // SAFETY: the caller passes room for the position.
            unsafe { *result = target };
        }
        kResultOk
    }

    unsafe fn tell(&self, position: *mut int64) -> tresult {
        if position.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: as above.
        unsafe { *position = self.position.get() as int64 };
        kResultOk
    }
}

/// Returns whether `controller` is a registered one, which bit 7 of its
/// first byte marks.
fn is_registered(controller: Midi2Controller) -> bool {
    controller.byte1 & 0x80 != 0
}

/// A blank MIDI 2.0 assignment, as a host's list holds before the plugin
/// fills it.
fn blank_midi2() -> Midi2ControllerParamIDAssignment {
    Midi2ControllerParamIDAssignment {
        pId: 0,
        busIndex: 0,
        channel: 0,
        controller: Midi2Controller { byte1: 0, byte2: 0 },
    }
}
