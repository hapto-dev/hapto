//! A host of Audio Units inside the test's own process. It registers a
//! plugin's component with `AudioComponentRegister`, opens an instance with
//! `AudioComponentInstanceNew` and calls it through AudioToolbox, with the
//! listeners that a host adds to hear what the plugin tells it.
//!
//! AudioToolbox calls an in-process component on the calling thread, so an
//! instance's plugin, its processor and its editor run on the thread that
//! opened it, unless a test renders on another thread through a [`Handle`].

mod midi;

use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSBackingStoreType, NSView, NSWindow, NSWindowStyleMask};
use objc2_audio_toolbox::{
    AUEventListenerRef, AUListenerDispose, AudioComponentDescription, AudioComponentFindNext,
    AudioComponentInstance, AudioComponentInstanceDispose, AudioComponentInstanceNew,
    AudioComponentPlugInInterface, AudioComponentRegister, AudioUnitAddPropertyListener,
    AudioUnitEventType, AudioUnitGetParameter, AudioUnitGetProperty, AudioUnitGetPropertyInfo,
    AudioUnitInitialize, AudioUnitParameter, AudioUnitRender, AudioUnitRenderActionFlags,
    AudioUnitReset, AudioUnitSetParameter, AudioUnitSetProperty, AudioUnitUninitialize,
    MusicDeviceMIDIEvent, MusicDeviceSysEx, kAudioUnitErr_CannotDoInCurrentContext,
    kAudioUnitErr_FailedInitialization, kAudioUnitErr_FormatNotSupported,
    kAudioUnitErr_Initialized, kAudioUnitErr_InvalidElement, kAudioUnitErr_InvalidParameter,
    kAudioUnitErr_InvalidParameterValue, kAudioUnitErr_InvalidProperty,
    kAudioUnitErr_InvalidPropertyValue, kAudioUnitErr_InvalidScope, kAudioUnitErr_NoConnection,
    kAudioUnitErr_PropertyNotWritable, kAudioUnitErr_TooManyFramesToProcess,
    kAudioUnitErr_Uninitialized, kAudioUnitProperty_ClassInfo, kAudioUnitProperty_CocoaUI,
    kAudioUnitProperty_Latency, kAudioUnitProperty_MaximumFramesPerSlice,
    kAudioUnitProperty_ParameterList, kAudioUnitProperty_ParameterStringFromValue,
    kAudioUnitProperty_ParameterValueFromString, kAudioUnitProperty_PresentPreset,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat,
    kAudioUnitProperty_TailTime, kAudioUnitScope_Global, kAudioUnitScope_Input,
    kAudioUnitScope_Output,
};
use objc2_core_audio_types::{
    AudioBuffer, AudioBufferList, AudioTimeStamp, kAudio_ParamError, kAudio_UnimplementedError,
};
use objc2_core_foundation::{
    CFData, CFDictionary, CFMutableDictionary, CFNumber, CFRetained, CFString, CFType, CFURL,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::buses::{Format, RenderCallback, has_input};
use super::data::AnyBitPattern;
use super::host::{AUEventListenerNotify, AudioUnitEvent, Host};
use super::instance::{Instance, OK};
use super::render::{BufferList, buffers_of};
#[cfg(test)]
use super::selectors::ParameterEvent;
use super::view::instance_of;
use super::{code, params, type_code};
use crate::Plugin;
use crate::engine::Engine;
use crate::engine::timer::pump;
use midi::Recorder;
pub use midi::{MidiOut, MidiOutCallback};

/// The global scope.
pub(in crate::au) const GLOBAL: u32 = kAudioUnitScope_Global;
/// The input scope.
pub(in crate::au) const INPUT: u32 = kAudioUnitScope_Input;
/// The output scope.
pub(in crate::au) const OUTPUT: u32 = kAudioUnitScope_Output;

/// How long the host waits for something it expects, before it fails.
const PATIENCE: Duration = Duration::from_secs(10);

/// The run loop mode that the event listener runs in. It is a mode of the
/// host's own, so running the loop in it runs nothing else, and the
/// instance's timer, which runs in the common modes, never fires there.
const MODE: &str = "dev.hapto.au-test.listener";

/// A parameter that no plugin has. [`TestHost::told`] sends a gesture of it
/// after everything else and waits for that gesture to arrive.
const MARK: u32 = 0xFFFF_FFFE;

/// What the host's listeners heard of an instance. The event listener hears
/// a parameter's gestures and values, and a property listener hears a
/// property's change.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::au::{TestHost, Told};
/// use hapto_params::host_id;
///
/// let host = TestHost::<Gain>::new();
///
/// // The plugin's UI drags the gain to +6 dB.
/// EDIT.store(true, Ordering::Relaxed);
/// host.tick();
/// // The host hears the whole gesture, by the parameter's host id.
/// let gain = host_id("gain");
/// let gesture = [Told::Begin(gain), Told::Value(gain), Told::End(gain)];
/// assert_eq!(host.told(), gesture);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// A gesture's begin, with the parameter's host id.
    Begin(u32),
    /// A value that the plugin wrote, with the parameter's host id.
    Value(u32),
    /// A gesture's end, with the parameter's host id.
    End(u32),
    /// A property's change, with the property's id, such as
    /// `kAudioUnitProperty_PresentPreset`.
    Property(u32),
}

/// A call that the component or AudioToolbox refused, and the status it
/// returned: anything but 0.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::au::{Refused, TestHost};
///
/// let host = TestHost::<Gain>::new();
/// // The host hasn't initialized the instance, so it renders nothing.
/// let refused: Refused = host.render(64, 2).expect_err("refused");
/// assert_eq!(refused, Refused(-10_867));
/// let shown = "the component returned kAudioUnitErr_Uninitialized";
/// assert_eq!(refused.to_string(), shown);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused(pub i32);

impl Refused {
    /// Returns `Ok` for a status of 0, and the refusal for any other.
    fn check(status: i32) -> Result<(), Refused> {
        if status == OK {
            Ok(())
        } else {
            Err(Refused(status))
        }
    }
}

/// The headers' names for the statuses that a component refuses a call
/// with.
const REFUSALS: [(i32, &str); 16] = [
    (kAudio_ParamError, "kAudio_ParamError"),
    (kAudio_UnimplementedError, "kAudio_UnimplementedError"),
    (
        kAudioUnitErr_CannotDoInCurrentContext,
        "kAudioUnitErr_CannotDoInCurrentContext",
    ),
    (
        kAudioUnitErr_FailedInitialization,
        "kAudioUnitErr_FailedInitialization",
    ),
    (
        kAudioUnitErr_FormatNotSupported,
        "kAudioUnitErr_FormatNotSupported",
    ),
    (kAudioUnitErr_Initialized, "kAudioUnitErr_Initialized"),
    (kAudioUnitErr_InvalidElement, "kAudioUnitErr_InvalidElement"),
    (
        kAudioUnitErr_InvalidParameter,
        "kAudioUnitErr_InvalidParameter",
    ),
    (
        kAudioUnitErr_InvalidParameterValue,
        "kAudioUnitErr_InvalidParameterValue",
    ),
    (
        kAudioUnitErr_InvalidProperty,
        "kAudioUnitErr_InvalidProperty",
    ),
    (
        kAudioUnitErr_InvalidPropertyValue,
        "kAudioUnitErr_InvalidPropertyValue",
    ),
    (kAudioUnitErr_InvalidScope, "kAudioUnitErr_InvalidScope"),
    (kAudioUnitErr_NoConnection, "kAudioUnitErr_NoConnection"),
    (
        kAudioUnitErr_PropertyNotWritable,
        "kAudioUnitErr_PropertyNotWritable",
    ),
    (
        kAudioUnitErr_TooManyFramesToProcess,
        "kAudioUnitErr_TooManyFramesToProcess",
    ),
    (kAudioUnitErr_Uninitialized, "kAudioUnitErr_Uninitialized"),
];

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match REFUSALS.iter().find(|(status, _)| *status == self.0) {
            Some((_, name)) => write!(f, "the component returned {name}"),
            None => write!(f, "the component returned the status {}", self.0),
        }
    }
}

impl std::error::Error for Refused {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
}

/// An event listener's callback, as `AudioUnitUtilities.h` declares it.
type EventProc =
    unsafe extern "C-unwind" fn(*mut c_void, *mut c_void, *const AudioUnitEvent, u64, f32);

// The calls that objc2-audio-toolbox 0.3.2 leaves out, because each one
// takes a struct with a union.
#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C-unwind" {
    fn AUEventListenerCreate(
        proc_: EventProc,
        data: *mut c_void,
        run_loop: *mut c_void,
        mode: &CFString,
        interval: f32,
        granularity: f32,
        listener: *mut AUEventListenerRef,
    ) -> i32;
    fn AUEventListenerAddEventType(
        listener: AUEventListenerRef,
        object: *mut c_void,
        event: *const AudioUnitEvent,
    ) -> i32;
    #[cfg(test)]
    fn AudioUnitScheduleParameters(
        unit: AudioComponentInstance,
        events: *const ParameterEvent,
        count: u32,
    ) -> i32;
}

/// Makes an instance of `P`'s component, as the bundle's factory does.
unsafe extern "C-unwind" fn make<P: Plugin>(
    _description: NonNull<AudioComponentDescription>,
) -> *mut AudioComponentPlugInInterface {
    crate::au::factory::<P>().cast()
}

/// Returns the description that finds `P`'s component, which is registered in
/// this process the first time.
///
/// Each plugin type is registered under a subtype of its own, because test
/// plugins often share their codes, and AudioToolbox would otherwise open the
/// first one registered for each of them.
fn description<P: Plugin>() -> AudioComponentDescription {
    static REGISTERED: Mutex<Vec<TypeId>> = Mutex::new(Vec::new());
    let mut registered = REGISTERED.lock().unwrap_or_else(PoisonError::into_inner);
    let index = match registered.iter().position(|&id| id == TypeId::of::<P>()) {
        Some(index) => index,
        None => {
            registered.push(TypeId::of::<P>());
            registered.len() - 1
        }
    };
    let mut description = AudioComponentDescription {
        componentType: code(type_code::<P>()),
        componentSubType: code(*b"T000") + u32::try_from(index).expect("few plugins"),
        componentManufacturer: code(P::INFO.au_codes.manufacturer),
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    // SAFETY: a description that lives through the call.
    let found =
        unsafe { AudioComponentFindNext(std::ptr::null_mut(), NonNull::from(&description)) };
    if found.is_null() {
        let name = CFString::from_str(P::INFO.name);
        // SAFETY: the description and the name live through the call, and the
        // factory makes `P`'s instances.
        let registered = unsafe {
            AudioComponentRegister(NonNull::from(&mut description), &name, 1, Some(make::<P>))
        };
        assert!(!registered.is_null(), "registered");
    }
    description
}

/// A host of Audio Units for tests, holding one open instance of `P`'s
/// component.
///
/// The first host of each plugin type registers the plugin's component in
/// this process, under a subtype of its own, so plugins that share their
/// codes stay apart. The thread that makes the host opens the instance,
/// which binds the plugin to it as its main thread. Every call goes through
/// AudioToolbox, as a host makes it, and the host's listeners record what
/// the plugin tells it ([`told`](Self::told)).
///
/// The input comes from a render callback of the host's
/// ([`feed`](Self::feed)), which fills each channel with one sample. A
/// render into an [`Output`] made beforehand allocates nothing in the host.
///
/// Its instance must have no fault, on any thread, when it closes. The host
/// checks that when it is dropped, and allows only the faults that a test
/// provokes on purpose and declares with
/// [`expect_faults`](Self::expect_faults).
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::au::TestHost;
/// use hapto_params::host_id;
///
/// let host = TestHost::<Gain>::new();
/// host.feed()?; // 0.25 in every channel
/// host.set_parameter(host_id("gain"), -24.0)?; // in the parameter's own units
/// host.initialize()?;
/// let channels = host.render(4, 2)?;
/// assert!((channels[0][0] - 0.25 * 0.0631).abs() < 1e-4);
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
pub struct TestHost<P: Plugin> {
    unit: AudioComponentInstance,
    /// What the listeners heard, in a box whose address they hold.
    told: Box<RefCell<Vec<Told>>>,
    listener: AUEventListenerRef,
    /// The sample that the host's render callback fills the input with, as
    /// its bits, in a box whose address the callback holds.
    input: Box<AtomicU32>,
    /// The faults that the test provoked, which the instance must have
    /// counted when it closes.
    provoked: Cell<u64>,
    /// What the host's MIDI output callbacks received, in a box whose
    /// address they hold.
    recorder: Box<Recorder>,
    plugin: PhantomData<fn() -> P>,
}

impl<P: Plugin> std::fmt::Debug for TestHost<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestHost")
            .field("plugin", &P::INFO.name)
            .field("unit", &self.unit)
            .finish_non_exhaustive()
    }
}

impl<P: Plugin> Default for TestHost<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Plugin> TestHost<P> {
    /// Opens an instance of `P`'s component, registering the component
    /// first if this is its first host, and adds the listeners that a host
    /// adds.
    ///
    /// # Panics
    ///
    /// When AudioToolbox doesn't register or open the component.
    pub fn new() -> Self {
        let description = description::<P>();
        // SAFETY: a description that lives through the call.
        let component =
            unsafe { AudioComponentFindNext(std::ptr::null_mut(), NonNull::from(&description)) };
        assert!(!component.is_null(), "found");
        let mut unit = std::ptr::null_mut();
        // SAFETY: a registered component, and a place for the instance.
        let status = unsafe { AudioComponentInstanceNew(component, NonNull::from(&mut unit)) };
        assert_eq!(status, OK, "opened");
        let mut host = TestHost {
            unit,
            told: Box::default(),
            listener: std::ptr::null_mut(),
            input: Box::new(AtomicU32::new(0.25_f32.to_bits())),
            provoked: Cell::new(0),
            recorder: Box::new(Recorder::new()),
            plugin: PhantomData,
        };
        host.listen();
        host
    }

    /// Adds the listeners that a host adds: a property listener of the class
    /// info, the present preset and the latency, and an event listener on
    /// this thread's run loop of each listed parameter's gestures and values.
    fn listen(&mut self) {
        let data = NonNull::from(&*self.told).cast::<c_void>().as_ptr();
        for property in [
            kAudioUnitProperty_ClassInfo,
            kAudioUnitProperty_PresentPreset,
            kAudioUnitProperty_Latency,
        ] {
            // SAFETY: an open instance, and a list that outlives it.
            let status = unsafe {
                AudioUnitAddPropertyListener(self.unit, property, Some(heard_property), data)
            };
            assert_eq!(status, OK, "a property listener");
        }
        let mode = CFString::from_static_str(MODE);
        // SAFETY: this thread's run loop, a mode that lives through the call,
        // a list that outlives the listener, and a place for the listener.
        let status = unsafe {
            AUEventListenerCreate(
                heard_event,
                data,
                CFRunLoopGetCurrent(),
                &mode,
                0.001,
                0.0,
                &mut self.listener,
            )
        };
        assert_eq!(status, OK, "an event listener");
        let gestures = [
            AudioUnitEventType::BeginParameterChangeGesture,
            AudioUnitEventType::ParameterValueChange,
            AudioUnitEventType::EndParameterChangeGesture,
        ];
        for id in self.parameters() {
            for event_type in gestures {
                self.add_event(event_type, id);
            }
        }
        self.add_event(AudioUnitEventType::BeginParameterChangeGesture, MARK);
    }

    /// Registers the event listener for events of `event_type` of parameter
    /// `id`.
    fn add_event(&self, event_type: AudioUnitEventType, id: u32) {
        let event = self.event(event_type, id);
        // SAFETY: the listener that `listen` made, and an event that lives
        // through the call.
        let status =
            unsafe { AUEventListenerAddEventType(self.listener, std::ptr::null_mut(), &event) };
        assert_eq!(status, OK, "an event type");
    }

    /// An event of `event_type` for the instance's global parameter `id`.
    fn event(&self, event_type: AudioUnitEventType, id: u32) -> AudioUnitEvent {
        AudioUnitEvent {
            event_type,
            parameter: AudioUnitParameter {
                mAudioUnit: self.unit,
                mParameterID: id,
                mScope: GLOBAL,
                mElement: 0,
            },
        }
    }

    /// Returns the instance, for a test that calls AudioToolbox itself.
    pub fn unit(&self) -> AudioComponentInstance {
        self.unit
    }

    /// Returns the instance as the host's other threads reach it.
    pub fn handle(&self) -> Handle<'_> {
        Handle {
            unit: self.unit,
            host: PhantomData,
        }
    }

    /// Returns what the host's listeners heard since the last call. A
    /// property listener hears a change during the call that made it, and
    /// the event listener later, on this thread's run loop, so a property
    /// comes before the parameter events sent in the same call.
    ///
    /// # Panics
    ///
    /// When the event listener's events don't arrive within ten seconds.
    pub fn told(&self) -> Vec<Told> {
        // The event listener delivers events on this thread's run loop in
        // the order that they were sent. So this sends a gesture of `MARK`
        // last and runs the loop until it arrives, and then every event sent
        // before it has arrived too.
        let mark = self.event(AudioUnitEventType::BeginParameterChangeGesture, MARK);
        // SAFETY: an event of the open instance, which lives through the call.
        let status =
            unsafe { AUEventListenerNotify(std::ptr::null_mut(), std::ptr::null_mut(), &mark) };
        assert_eq!(status, OK, "the mark sent");
        let mode = CFString::from_static_str(MODE);
        let end = Instant::now() + PATIENCE;
        while !self.told.borrow().contains(&Told::Begin(MARK)) {
            assert!(Instant::now() < end, "the mark arrived within {PATIENCE:?}");
            // SAFETY: runs this thread's own run loop, in the listener's mode.
            let _ =
                unsafe { CFRunLoopRunInMode(CFRetained::as_ptr(&mode).as_ptr().cast(), 0.01, 1) };
        }
        let mut told = self.told.take();
        told.retain(|&told| told != Told::Begin(MARK));
        told
    }

    /// Returns the component's own instance behind the unit.
    pub(in crate::au) fn instance(&self) -> &Instance<P> {
        // SAFETY: an instance that this host holds open.
        unsafe { instance_of::<P>(self.unit) }.expect("P's own")
    }

    /// Returns a property's size and whether a host may set it.
    #[cfg(test)]
    pub(in crate::au) fn info(
        &self,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<(u32, bool), Refused> {
        self.handle().info(id, scope, element)
    }

    /// Reads a property of type `T`, which must fill it exactly.
    #[cfg(test)]
    pub(in crate::au) fn get<T: AnyBitPattern>(
        &self,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<T, Refused> {
        self.handle().get(id, scope, element)
    }

    /// Reads a property that holds a list of `T`, as long as its info says.
    #[cfg(test)]
    pub(in crate::au) fn get_list<T: AnyBitPattern + Default>(
        &self,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<Vec<T>, Refused> {
        self.handle().get_list(id, scope, element)
    }

    /// Sets a property to `value`, which is of the type that the property's
    /// header declares.
    #[cfg(test)]
    pub(in crate::au) fn set<T>(
        &self,
        id: u32,
        scope: u32,
        element: u32,
        value: &T,
    ) -> Result<(), Refused> {
        self.handle().set(id, scope, element, value)
    }

    /// Returns the instance's engine, which `Open` built.
    pub(crate) fn engine(&self) -> &Engine<P, Host> {
        self.instance().engine().expect("built at Open")
    }

    /// Returns how many faults the instance has had, on every thread.
    pub fn faults(&self) -> u64 {
        self.engine().faults()
    }

    /// Declares that the test provokes `count` more faults on purpose, which
    /// the check at drop then allows.
    pub fn expect_faults(&self, count: u64) {
        self.provoked.set(self.provoked.get() + count);
    }

    /// Returns whether the running processor came with learn's audio side,
    /// or `None` with no processor.
    #[cfg(test)]
    pub(crate) fn holds_learn_audio(&self) -> Option<bool> {
        self.engine().holds_learn_audio()
    }

    /// Runs one tick, as the instance's own timer runs it.
    pub fn tick(&self) {
        self.engine().idle();
    }

    /// Runs this thread's run loop, as a host's would, until `done` holds or
    /// ten seconds pass, and returns whether it holds. Meanwhile the
    /// instance's own timer ticks the plugin, about 60 times a second.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::au::TestHost;
    ///
    /// let host = TestHost::<Gain>::new();
    /// let start = TICKS.load(Ordering::Relaxed);
    /// assert!(host.pump_until(|| TICKS.load(Ordering::Relaxed) > start));
    /// ```
    pub fn pump_until(&self, mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end {
            if done() {
                return true;
            }
            pump(Duration::from_millis(10));
        }
        done()
    }

    /// Initializes the instance, which builds the plugin's processor for
    /// the buses' formats and the maximum frames per slice.
    ///
    /// # Errors
    ///
    /// What the component refused it with, such as
    /// `kAudioUnitErr_FormatNotSupported` for a layout that the plugin
    /// doesn't declare.
    pub fn initialize(&self) -> Result<(), Refused> {
        self.handle().initialize()
    }

    /// Uninitializes the instance, which takes the processor back.
    ///
    /// # Errors
    ///
    /// What the component refused it with.
    pub fn uninitialize(&self) -> Result<(), Refused> {
        self.handle().uninitialize()
    }

    /// Resets the instance, so the next render starts the processor afresh.
    ///
    /// # Errors
    ///
    /// What the component refused it with.
    pub fn reset(&self) -> Result<(), Refused> {
        // SAFETY: an open instance.
        Refused::check(unsafe { AudioUnitReset(self.unit, GLOBAL, 0) })
    }

    /// Sets the output bus, and the input bus if the component has one, to
    /// `channels` channels at `rate` hertz.
    ///
    /// # Errors
    ///
    /// What the component refused the first set with, such as
    /// `kAudioUnitErr_PropertyNotWritable` for a new format while the
    /// instance is initialized.
    pub fn set_buses(&self, channels: u32, rate: f64) -> Result<(), Refused> {
        let format = Format { channels, rate }.description();
        if has_input::<P>() {
            self.handle()
                .set(kAudioUnitProperty_StreamFormat, INPUT, 0, &format)?;
        }
        self.handle()
            .set(kAudioUnitProperty_StreamFormat, OUTPUT, 0, &format)
    }

    /// Sets the most frames that one render may take.
    ///
    /// # Errors
    ///
    /// What the component refused it with, such as
    /// `kAudioUnitErr_Initialized` for a new count while the instance is
    /// initialized.
    pub fn set_max_frames(&self, frames: u32) -> Result<(), Refused> {
        self.handle()
            .set(kAudioUnitProperty_MaximumFramesPerSlice, GLOBAL, 0, &frames)
    }

    /// Returns the plugin's latency, in seconds, as the component's latency
    /// property holds it.
    ///
    /// # Errors
    ///
    /// What the component refused the read with.
    pub fn latency(&self) -> Result<f64, Refused> {
        self.handle().get(kAudioUnitProperty_Latency, GLOBAL, 0)
    }

    /// Returns the plugin's tail, in seconds, as the component's tail
    /// property holds it: infinity for a tail that never ends.
    ///
    /// # Errors
    ///
    /// What the component refused the read with.
    pub fn tail(&self) -> Result<f64, Refused> {
        self.handle().get(kAudioUnitProperty_TailTime, GLOBAL, 0)
    }

    /// Returns the host ids of the parameters that the component lists, in
    /// its order.
    ///
    /// # Panics
    ///
    /// When the component refuses to list them.
    pub fn parameters(&self) -> Vec<u32> {
        self.handle()
            .get_list(kAudioUnitProperty_ParameterList, GLOBAL, 0)
            .expect("a parameter list")
    }

    /// Returns the value of the parameter with host id `id`, in its own
    /// units.
    ///
    /// # Errors
    ///
    /// What the component refused the read with, such as
    /// `kAudioUnitErr_InvalidParameter` for an id that it doesn't list.
    pub fn parameter(&self, id: u32) -> Result<f32, Refused> {
        let mut value = 0.0;
        // SAFETY: an open instance, and a place for the value.
        let status =
            unsafe { AudioUnitGetParameter(self.unit, id, GLOBAL, 0, NonNull::from(&mut value)) };
        Refused::check(status).map(|()| value)
    }

    /// Writes `value`, in its own units, to the parameter with host id `id`,
    /// as a host's write.
    ///
    /// # Errors
    ///
    /// What the component refused the write with, such as
    /// `kAudioUnitErr_InvalidParameterValue` for a value that is not finite.
    pub fn set_parameter(&self, id: u32, value: f32) -> Result<(), Refused> {
        // SAFETY: an open instance.
        Refused::check(unsafe { AudioUnitSetParameter(self.unit, id, GLOBAL, 0, value, 0) })
    }

    /// Writes the parameter with host id `id` at the normalized value
    /// `normalized`, as the plugin declares the parameter.
    ///
    /// # Errors
    ///
    /// As [`set_parameter`](Self::set_parameter).
    ///
    /// # Panics
    ///
    /// When the plugin declares no parameter with that id.
    pub fn set_normalized(&self, id: u32, normalized: f64) -> Result<(), Refused> {
        let value = self.declared(id).kind.denormalize(normalized);
        self.set_parameter(id, value)
    }

    /// Returns the parameter with host id `id`, normalized as the plugin
    /// declares it.
    ///
    /// # Panics
    ///
    /// When the plugin declares no parameter with that id.
    pub fn normalized(&self, id: u32) -> f64 {
        let value = self.parameter(id).expect("a parameter");
        self.declared(id).kind.normalize(value)
    }

    /// Returns the text of the parameter with host id `id` at `value`, in
    /// its own units, or at its current value for `None`, as the component
    /// answers a host's `ParameterStringFromValue`.
    ///
    /// # Errors
    ///
    /// What the component refused the request with, such as
    /// `kAudioUnitErr_InvalidParameter` for an id that it doesn't list.
    ///
    /// # Panics
    ///
    /// When the component answers with no string.
    pub fn text(&self, id: u32, value: Option<f32>) -> Result<String, Refused> {
        let request = params::StringFromValue {
            param: id,
            value: value.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
            string: std::ptr::null(),
        };
        let answer = self
            .handle()
            .ask(kAudioUnitProperty_ParameterStringFromValue, request)?;
        let string = NonNull::new(answer.string.cast_mut()).expect("a string");
        // SAFETY: the component handed the string to the host, which
        // releases it.
        Ok(unsafe { CFRetained::from_raw(string) }.to_string())
    }

    /// Returns the value, in its own units, that the component reads `text`
    /// as for the parameter with host id `id`, as it answers a host's
    /// `ParameterValueFromString`.
    ///
    /// # Errors
    ///
    /// What the component refused the request with, such as
    /// `kAudioUnitErr_InvalidPropertyValue` for text that names no value.
    pub fn parse(&self, id: u32, text: &str) -> Result<f32, Refused> {
        let text = CFString::from_str(text);
        let request = params::ValueFromString {
            param: id,
            string: CFRetained::as_ptr(&text).as_ptr(),
            value: f32::NAN,
        };
        Ok(self
            .handle()
            .ask(kAudioUnitProperty_ParameterValueFromString, request)?
            .value)
    }

    /// Returns the declaration of the parameter with host id `id`.
    fn declared(&self, id: u32) -> hapto_params::ParamDecl {
        *params::param(self.engine().set(), id)
            .expect("a parameter")
            .1
    }

    /// Applies the host's scheduled parameter events.
    #[cfg(test)]
    pub(in crate::au) fn schedule(&self, events: &[ParameterEvent]) -> Result<(), Refused> {
        let count = u32::try_from(events.len()).expect("few");
        // SAFETY: an open instance, and that many events.
        Refused::check(unsafe { AudioUnitScheduleParameters(self.unit, events.as_ptr(), count) })
    }

    /// Sends a MIDI 1.0 message of up to three bytes to be played at frame
    /// `frame` of the next render. The bytes past a shorter message's end are
    /// left out.
    ///
    /// # Errors
    ///
    /// What the component refused it with. An effect that takes no MIDI has
    /// no MIDI selectors, so AudioToolbox refuses it with
    /// `kAudio_UnimplementedError`.
    pub fn midi(&self, message: [u8; 3], frame: u32) -> Result<(), Refused> {
        let [status, data1, data2] = message.map(u32::from);
        // SAFETY: an open instance.
        Refused::check(unsafe { MusicDeviceMIDIEvent(self.unit, status, data1, data2, frame) })
    }

    /// Sends a whole SysEx, from its `F0` to its `F7`, to be played at the
    /// start of the next render.
    ///
    /// # Errors
    ///
    /// What the component or AudioToolbox refused it with, such as
    /// `kAudioUnitErr_Uninitialized` before the instance is initialized.
    ///
    /// # Panics
    ///
    /// For a SysEx of 4 GiB or more.
    pub fn sysex(&self, bytes: &[u8]) -> Result<(), Refused> {
        let length = u32::try_from(bytes.len()).expect("a SysEx shorter than 4 GiB");
        // SAFETY: an open instance, and the message's bytes.
        Refused::check(unsafe { MusicDeviceSysEx(self.unit, NonNull::from(bytes).cast(), length) })
    }

    /// Feeds the input from the host's render callback, which fills it with
    /// the sample that [`set_input`](Self::set_input) last set, 0.25 at
    /// first.
    ///
    /// # Errors
    ///
    /// What the component refused the callback with.
    pub fn feed(&self) -> Result<(), Refused> {
        let callback = RenderCallback {
            proc_: Some(fill),
            data: NonNull::from(&*self.input).cast().as_ptr(),
        };
        self.handle()
            .set(kAudioUnitProperty_SetRenderCallback, INPUT, 0, &callback)
    }

    /// Sets the sample that the host's render callback fills the input with.
    pub fn set_input(&self, sample: f32) {
        self.input.store(sample.to_bits(), Ordering::Relaxed);
    }

    /// Renders `frames` frames of `channels` channels into buffers that it
    /// makes, and returns them.
    ///
    /// # Errors
    ///
    /// What the component refused the render with.
    pub fn render(&self, frames: u32, channels: usize) -> Result<Vec<Vec<f32>>, Refused> {
        self.handle().render(frames, channels)
    }

    /// Renders `frames` frames into `output`, which allocates nothing.
    ///
    /// # Errors
    ///
    /// What the component refused the render with, such as
    /// `kAudioUnitErr_TooManyFramesToProcess` for more frames than the
    /// maximum per slice.
    ///
    /// # Panics
    ///
    /// When `output` has room for fewer than `frames` frames.
    pub fn render_into(&self, output: &mut Output, frames: u32) -> Result<(), Refused> {
        self.handle().render_into(output, frames)
    }

    /// Returns the class info, the state that a host saves, as the component
    /// makes it.
    ///
    /// # Errors
    ///
    /// What the component refused the read with.
    ///
    /// # Panics
    ///
    /// When the component returns no class info.
    pub fn class_info(&self) -> Result<CFRetained<CFMutableDictionary<CFString, CFType>>, Refused> {
        let info: *const CFType = self.handle().get(kAudioUnitProperty_ClassInfo, GLOBAL, 0)?;
        let info = NonNull::new(info.cast_mut()).expect("a class info");
        // SAFETY: the class info is the caller's to release, and the
        // component makes it as a mutable dictionary of strings to values.
        Ok(unsafe { CFRetained::from_raw(info.cast()) })
    }

    /// Returns Hapto's saved block from the class info.
    ///
    /// # Errors
    ///
    /// What the component refused the read of the class info with.
    ///
    /// # Panics
    ///
    /// When the class info holds no saved block of Hapto's.
    pub fn save(&self) -> Result<Vec<u8>, Refused> {
        let block = self
            .class_info()?
            .get(&CFString::from_static_str("hapto-state"))
            .expect("Hapto's block");
        Ok(block.downcast::<CFData>().expect("data").to_vec())
    }

    /// Restores a class info that holds `block` as Hapto's saved block,
    /// with the keys that name `P`'s component.
    ///
    /// # Errors
    ///
    /// What the component refused the restore with, such as
    /// `kAudioUnitErr_InvalidPropertyValue` for a block that doesn't load.
    ///
    /// # Panics
    ///
    /// As [`restore`](Self::restore).
    pub fn load(&self, block: &[u8]) -> Result<(), Refused> {
        let info = class_info_of::<P>();
        put(&info, "hapto-state", &CFData::from_bytes(block));
        self.restore(&info)
    }

    /// Restores the class info `info`.
    ///
    /// A restore notifies the present preset's listeners during the call, as
    /// Apple's base classes do. The host made that change itself, so the
    /// notification is checked here and left out of what
    /// [`told`](Self::told) returns.
    ///
    /// # Errors
    ///
    /// What the component refused the restore with, such as
    /// `kAudioUnitErr_InvalidPropertyValue` for another component's state.
    ///
    /// # Panics
    ///
    /// When a restore that went well doesn't notify the present preset's
    /// listeners once, or one that was refused notifies anything.
    pub fn restore(&self, info: &CFDictionary<CFString, CFType>) -> Result<(), Refused> {
        let before = self.told.borrow().len();
        let pointer = std::ptr::from_ref(info).cast::<CFType>();
        let restored = self
            .handle()
            .set(kAudioUnitProperty_ClassInfo, GLOBAL, 0, &pointer);
        let echo: Vec<Told> = self.told.borrow_mut().drain(before..).collect();
        let expected: &[Told] = if restored.is_ok() {
            &[Told::Property(kAudioUnitProperty_PresentPreset)]
        } else {
            &[]
        };
        assert_eq!(echo, expected, "what the restore told during the call");
        restored
    }

    /// Returns a view of the plugin's editor, as a host makes one. It reads
    /// the `CocoaUI` property, loads the view factory class from the bundle
    /// that the property names, makes an instance of it, and calls its
    /// `uiViewForAudioUnit:withSize:` with `size`, in points. The editor
    /// opens once the view is in a window, which [`show`](Self::show) puts
    /// it in, and closes when the view is freed.
    ///
    /// Returns `None` for a plugin that makes no editor, and on any thread
    /// but the main thread.
    ///
    /// Thread: main, because AppKit makes views only there.
    ///
    /// # Panics
    ///
    /// When the bundle that the property names doesn't load, or doesn't hold
    /// the class that it names.
    pub fn view(&self, size: NSSize) -> Option<Retained<NSView>> {
        MainThreadMarker::new()?;
        let (bundle, name) = self.handle().cocoa_view().ok()?;
        let class = class_in(&bundle, &name);
        autoreleasepool(|_| {
            // SAFETY: `new` on a subclass of `NSObject`, which returns a new
            // instance that the caller owns.
            let factory: Retained<AnyObject> = unsafe { msg_send![class, new] };
            // SAFETY: the factory's own method, with the prototype that the
            // protocol declares. The instance is open through the call, and
            // the method returns an autoreleased view or nil, which this
            // retains before the pool drains.
            unsafe { msg_send![&*factory, uiViewForAudioUnit: self.unit, withSize: size] }
        })
    }

    /// Puts `view` in a window of its size that is never shown, as a host
    /// puts the view that it gets in a window of its own, so the editor opens
    /// in it. The window closes when the [`Shown`] drops.
    ///
    /// Returns `None` on any thread but the main thread.
    ///
    /// Thread: main, because AppKit makes windows only there.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/editor.rs")]
    /// use hapto_host::au::TestHost;
    /// use objc2_foundation::NSSize;
    ///
    /// let host = TestHost::<Panel>::new();
    /// // A view needs the main thread, which a doc test doesn't run on.
    /// if let Some(view) = host.view(NSSize::new(320.0, 200.0)) {
    ///     // The editor waits for a window, as it does in a host.
    ///     let shown = host.show(&view).expect("on the main thread");
    ///     // The editor is open in the view now, and closes when the window
    ///     // and the view are both gone.
    ///     drop(shown);
    /// }
    /// ```
    pub fn show(&self, view: &NSView) -> Option<Shown> {
        let main = MainThreadMarker::new()?;
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), view.frame().size);
        // SAFETY: by default a window releases itself when it closes, so the
        // `Retained` that owns it would release it a second time.
        // `setReleasedWhenClosed(false)` turns that off before anything can
        // close the window.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                main.alloc(),
                frame,
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setContentView(Some(view));
        Some(Shown { window })
    }
}

/// A window that is never shown, which holds an editor's view as a host's
/// window holds it. Dropping it closes the window, which then lets the view
/// go. [`TestHost::show`] makes one.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/editor.rs")]
/// use hapto_host::au::TestHost;
/// use objc2_foundation::NSSize;
///
/// let host = TestHost::<Panel>::new();
/// if let Some(view) = host.view(NSSize::new(320.0, 200.0)) {
///     let shown = host.show(&view).expect("on the main thread");
///     // A view that moves to another window keeps its editor.
///     let moved = host.show(&view).expect("on the main thread");
///     drop(shown);
///     drop(moved);
/// }
/// ```
#[derive(Debug)]
pub struct Shown {
    window: Retained<NSWindow>,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.window.close();
    }
}

/// Returns the class named `name` in the bundle at `bundle`, as a host loads
/// a view factory, through `NSBundle`'s `bundleWithURL:` and `classNamed:`.
///
/// # Panics
///
/// When the bundle doesn't load, or doesn't hold the class.
fn class_in(bundle: &CFURL, name: &CFString) -> &'static AnyClass {
    let bundles = AnyClass::get(c"NSBundle").expect("Foundation's bundle class");
    autoreleasepool(|_| {
        // SAFETY: a `CFURL` is toll-free bridged with `NSURL`, and
        // `bundleWithURL:` returns an autoreleased bundle or nil, which the
        // pool keeps alive through the next call.
        let loaded: *mut AnyObject = unsafe {
            msg_send![bundles, bundleWithURL: std::ptr::from_ref(bundle).cast::<AnyObject>()]
        };
        // SAFETY: a bundle object, or null, which `as_ref` turns into `None`.
        let loaded = unsafe { loaded.as_ref() }.expect("the bundle that `CocoaUI` names");
        // SAFETY: a `CFString` is toll-free bridged with `NSString`, and
        // `classNamed:` returns a class, which lives as long as the process,
        // or nil.
        let class: *const AnyClass =
            unsafe { msg_send![loaded, classNamed: std::ptr::from_ref(name).cast::<AnyObject>()] };
        // SAFETY: a class, or null, which `as_ref` turns into `None`.
        unsafe { class.as_ref() }.expect("the view factory's class in its bundle")
    })
}

impl<P: Plugin> Drop for TestHost<P> {
    fn drop(&mut self) {
        let faults = self.faults();
        // SAFETY: an open instance, closed once.
        let _ = unsafe { AudioComponentInstanceDispose(self.unit) };
        // SAFETY: the listener that `listen` made, disposed once.
        let _ = unsafe { AUListenerDispose(self.listener) };
        if !std::thread::panicking() {
            assert_eq!(
                faults,
                self.provoked.get(),
                "the instance counted faults that the test did not provoke"
            );
        }
    }
}

/// Returns a class info with the keys that name `P`'s component, as a host
/// keeps one.
pub(in crate::au) fn class_info_of<P: Plugin>() -> CFRetained<CFMutableDictionary<CFString, CFType>>
{
    let info = CFMutableDictionary::empty();
    let number = |value: u32| CFNumber::new_i32(value.cast_signed());
    let codes = P::INFO.au_codes;
    put(&info, "version", &number(0));
    put(&info, "type", &number(code(type_code::<P>())));
    put(&info, "subtype", &number(code(codes.subtype)));
    put(&info, "manufacturer", &number(code(codes.manufacturer)));
    info
}

/// Puts `value` in the class info under `key`.
pub(in crate::au) fn put(
    info: &CFMutableDictionary<CFString, CFType>,
    key: &'static str,
    value: &CFType,
) {
    info.set(&CFString::from_static_str(key), value);
}

/// The instance as a host's other threads reach it, such as its audio
/// thread. It borrows the [`TestHost`], so the instance stays open while it
/// lives.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::au::TestHost;
///
/// let host = TestHost::<Gain>::new();
/// host.feed()?;
/// host.initialize()?;
/// let handle = host.handle();
/// // The host's audio thread renders, and this one stays the main thread.
/// let rendered = std::thread::scope(|scope| {
///     scope.spawn(move || handle.render(4, 2)).join()
/// });
/// assert_eq!(rendered.expect("the audio thread")?, [[0.25; 4]; 2]);
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Handle<'a> {
    unit: AudioComponentInstance,
    host: PhantomData<&'a ()>,
}

// SAFETY: AudioToolbox resolves an instance's handle on any thread, and the
// borrow of the host keeps the instance open while the handle lives.
unsafe impl Send for Handle<'_> {}
// SAFETY: as for `Send`, the handle is only copied and passed to AudioToolbox.
unsafe impl Sync for Handle<'_> {}

#[cfg(test)]
impl Handle<'static> {
    /// Returns a handle of `unit` that borrows no host, for a test that
    /// calls in from inside the plugin.
    ///
    /// # Safety
    ///
    /// The instance stays open while the handle is used.
    pub(in crate::au) unsafe fn of(unit: AudioComponentInstance) -> Handle<'static> {
        Handle {
            unit,
            host: PhantomData,
        }
    }
}

impl Handle<'_> {
    /// Initializes the instance, as [`TestHost::initialize`] does, on this
    /// thread.
    ///
    /// # Errors
    ///
    /// What the component refused it with, such as
    /// `kAudioUnitErr_FailedInitialization` on a thread other than the one
    /// that opened the instance, unless that thread is the process's main
    /// thread, which then runs the call.
    pub fn initialize(self) -> Result<(), Refused> {
        // SAFETY: an open instance.
        Refused::check(unsafe { AudioUnitInitialize(self.unit) })
    }

    /// Uninitializes the instance, as [`TestHost::uninitialize`] does, on
    /// this thread.
    ///
    /// # Errors
    ///
    /// What the component refused it with.
    pub fn uninitialize(self) -> Result<(), Refused> {
        // SAFETY: an open instance.
        Refused::check(unsafe { AudioUnitUninitialize(self.unit) })
    }

    /// Renders `frames` frames of `channels` channels into buffers that it
    /// makes, and returns them.
    ///
    /// # Errors
    ///
    /// What the component refused the render with.
    pub fn render(self, frames: u32, channels: usize) -> Result<Vec<Vec<f32>>, Refused> {
        let mut output = Output::new(channels, frames);
        self.render_into(&mut output, frames)?;
        Ok(output.channels)
    }

    /// Renders `frames` frames into `output`, which allocates nothing.
    ///
    /// # Errors
    ///
    /// What the component refused the render with.
    ///
    /// # Panics
    ///
    /// When `output` has room for fewer than `frames` frames.
    pub fn render_into(self, output: &mut Output, frames: u32) -> Result<(), Refused> {
        let list = output.list(frames);
        let mut flags = 0;
        // SAFETY: the list names the output's buffers, which hold at least
        // `frames` floats each, as `list` checked.
        unsafe { self.render_list(&mut flags, frames, list) }
    }

    /// Renders `frames` frames into the buffers that `list` names, with the
    /// render flags `flags`, which the component may change.
    ///
    /// # Safety
    ///
    /// `list` holds its count of buffers, each null or with room for its
    /// stated size, and nothing else reaches them during the render.
    pub(in crate::au) unsafe fn render_list(
        self,
        flags: &mut u32,
        frames: u32,
        list: NonNull<AudioBufferList>,
    ) -> Result<(), Refused> {
        // SAFETY: the caller's.
        unsafe { self.render_list_at(&time_stamp(), flags, frames, list) }
    }

    /// Renders as [`render_list`](Self::render_list) does, at the time stamp
    /// `time`.
    ///
    /// # Safety
    ///
    /// As [`render_list`](Self::render_list)'s.
    pub(in crate::au) unsafe fn render_list_at(
        self,
        time: &AudioTimeStamp,
        flags: &mut u32,
        frames: u32,
        list: NonNull<AudioBufferList>,
    ) -> Result<(), Refused> {
        let flags = std::ptr::from_mut(flags).cast::<AudioUnitRenderActionFlags>();
        // SAFETY: an open instance, and the caller's list.
        let status =
            unsafe { AudioUnitRender(self.unit, flags, NonNull::from(time), 0, frames, list) };
        Refused::check(status)
    }

    /// Returns a property's size and whether a host may set it.
    pub(in crate::au) fn info(
        self,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<(u32, bool), Refused> {
        let (mut size, mut writable) = (0, 0);
        // SAFETY: an open instance, and places for both values.
        let status = unsafe {
            AudioUnitGetPropertyInfo(self.unit, id, scope, element, &mut size, &mut writable)
        };
        Refused::check(status).map(|()| (size, writable != 0))
    }

    /// Reads a property of type `T`, which must fill it exactly.
    pub(in crate::au) fn get<T: AnyBitPattern>(
        self,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<T, Refused> {
        let mut value = MaybeUninit::<T>::zeroed();
        self.read_into(id, scope, element, &mut value)?;
        // SAFETY: zeroed, then written by the component, and any bytes make a
        // valid `T`.
        Ok(unsafe { value.assume_init() })
    }

    /// Reads a global property of type `T` that takes a request in the
    /// host's buffer, as the string and value conversions do, and returns
    /// the request as the component filled it in.
    pub(in crate::au) fn ask<T: AnyBitPattern>(self, id: u32, request: T) -> Result<T, Refused> {
        let mut value = MaybeUninit::new(request);
        self.read_into(id, GLOBAL, 0, &mut value)?;
        // SAFETY: the request, which the component wrote over, and any bytes
        // make a valid `T`.
        Ok(unsafe { value.assume_init() })
    }

    /// Reads a property into `value`, which the property must fill exactly.
    fn read_into<T>(
        self,
        id: u32,
        scope: u32,
        element: u32,
        value: &mut MaybeUninit<T>,
    ) -> Result<(), Refused> {
        let mut size = u32::try_from(size_of::<T>()).expect("a small value");
        // SAFETY: an open instance, and a place of that size.
        let status = unsafe {
            AudioUnitGetProperty(
                self.unit,
                id,
                scope,
                element,
                NonNull::from(value).cast(),
                NonNull::from(&mut size),
            )
        };
        Refused::check(status)?;
        assert_eq!(size as usize, size_of::<T>(), "the whole property");
        Ok(())
    }

    /// Reads a property that holds a list of `T`, as long as its info says.
    pub(in crate::au) fn get_list<T: AnyBitPattern + Default>(
        self,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<Vec<T>, Refused> {
        let (bytes, _) = self.info(id, scope, element)?;
        let mut list = vec![T::default(); bytes as usize / size_of::<T>()];
        let mut size = bytes;
        if size == 0 {
            return Ok(list);
        }
        // SAFETY: an open instance, and a place of that size, whose values
        // any bytes make valid.
        let status = unsafe {
            AudioUnitGetProperty(
                self.unit,
                id,
                scope,
                element,
                NonNull::from(list.as_mut_slice()).cast(),
                NonNull::from(&mut size),
            )
        };
        Refused::check(status)?;
        assert_eq!(size, bytes, "the whole list");
        Ok(list)
    }

    /// Sets a property to `value`, which is of the type that the property's
    /// header declares.
    pub(in crate::au) fn set<T>(
        self,
        id: u32,
        scope: u32,
        element: u32,
        value: &T,
    ) -> Result<(), Refused> {
        let size = u32::try_from(size_of::<T>()).expect("a small value");
        // SAFETY: an open instance, and a value of that size.
        Refused::check(unsafe {
            AudioUnitSetProperty(
                self.unit,
                id,
                scope,
                element,
                std::ptr::from_ref(value).cast(),
                size,
            )
        })
    }

    /// Sets a property to the `size` bytes at `data`, as a host passes them,
    /// either of which may be null or 0.
    ///
    /// # Safety
    ///
    /// `data` is null or valid for reading `size` bytes.
    #[cfg(test)]
    pub(in crate::au) unsafe fn set_raw(
        self,
        id: u32,
        scope: u32,
        element: u32,
        data: *const c_void,
        size: u32,
    ) -> Result<(), Refused> {
        // SAFETY: an open instance, and the caller's data.
        Refused::check(unsafe { AudioUnitSetProperty(self.unit, id, scope, element, data, size) })
    }

    /// Returns the `CocoaUI` property's bundle and the name of the view
    /// factory's class, which the host releases.
    pub(in crate::au) fn cocoa_view(
        self,
    ) -> Result<(CFRetained<CFURL>, CFRetained<CFString>), Refused> {
        let info: CocoaView = self.get(kAudioUnitProperty_CocoaUI, GLOBAL, 0)?;
        let bundle = NonNull::new(info.bundle.cast_mut()).expect("a bundle");
        let class = NonNull::new(info.class.cast_mut()).expect("a class name");
        // SAFETY: both are the caller's to release, as the property's copy
        // rule has it.
        Ok(unsafe { (CFRetained::from_raw(bundle), CFRetained::from_raw(class)) })
    }
}

/// `AudioUnitCocoaViewInfo` with one class name, with pointers that any
/// bytes are a value of.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct CocoaView {
    bundle: *const CFURL,
    class: *const CFString,
}

const _: () =
    assert!(size_of::<CocoaView>() == size_of::<objc2_audio_toolbox::AudioUnitCocoaViewInfo>());

// SAFETY: raw pointers, which have no invalid bit pattern.
unsafe impl AnyBitPattern for CocoaView {}

/// A host's render callback that fills each of the component's input
/// buffers with the sample whose bits `data` holds.
unsafe extern "C-unwind" fn fill(
    data: *mut c_void,
    _flags: *mut u32,
    _time: *const AudioTimeStamp,
    _bus: u32,
    frames: u32,
    list: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the host's own sample, which outlives the instance.
    let sample = f32::from_bits(unsafe { &*data.cast::<AtomicU32>() }.load(Ordering::Relaxed));
    let list = NonNull::new(list).expect("a list");
    // SAFETY: the component's list, which holds its count of buffers.
    for buffer in unsafe { buffers_of(list) } {
        // SAFETY: each buffer has room for `frames` floats.
        unsafe { std::slice::from_raw_parts_mut(buffer.mData.cast::<f32>(), frames as usize) }
            .fill(sample);
    }
    OK
}

/// Records a parameter event that the event listener delivers.
unsafe extern "C-unwind" fn heard_event(
    data: *mut c_void,
    _object: *mut c_void,
    event: *const AudioUnitEvent,
    _time: u64,
    _value: f32,
) {
    // SAFETY: AudioToolbox's event for the call. Each event type that the
    // listener hears is a parameter's, so the event holds a parameter.
    let event = unsafe { &*event };
    let id = event.parameter.mParameterID;
    let told = match event.event_type {
        AudioUnitEventType::BeginParameterChangeGesture => Told::Begin(id),
        AudioUnitEventType::EndParameterChangeGesture => Told::End(id),
        _ => Told::Value(id),
    };
    // SAFETY: the host's own list, which outlives the listener.
    unsafe { &*data.cast::<RefCell<Vec<Told>>>() }
        .borrow_mut()
        .push(told);
}

/// Records a property's change that a property listener hears.
unsafe extern "C-unwind" fn heard_property(
    data: NonNull<c_void>,
    _unit: AudioComponentInstance,
    id: u32,
    _scope: u32,
    _element: u32,
) {
    // SAFETY: the host's own list, which outlives the instance.
    unsafe { data.cast::<RefCell<Vec<Told>>>().as_ref() }
        .borrow_mut()
        .push(Told::Property(id));
}

/// The host's buffers for renders, made once, so a render into them
/// allocates nothing: one buffer of floats for each channel.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::au::{Output, TestHost};
///
/// let host = TestHost::<Gain>::new();
/// host.feed()?;
/// host.initialize()?;
/// // Made once, for blocks of up to 512 frames.
/// let mut output = Output::new(2, 512);
/// for frames in [512, 64, 1] {
///     host.render_into(&mut output, frames)?;
///     assert_eq!(output.channel(0).len(), frames as usize);
/// }
/// assert_eq!(output.channel(1), [0.25]);
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
pub struct Output {
    channels: Vec<Vec<f32>>,
    list: BufferList,
    /// The frames of the last render.
    frames: usize,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Output")
            .field("channels", &self.channels.len())
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl Output {
    /// Buffers for `channels` channels of up to `frames` frames each. They
    /// hold NaN, so a frame that a render didn't write shows.
    pub fn new(channels: usize, frames: u32) -> Output {
        Output {
            channels: vec![vec![f32::NAN; frames as usize]; channels],
            list: BufferList::new(channels),
            frames: 0,
        }
    }

    /// Returns channel `index` of the last render, as long as the render
    /// was, or empty before the first.
    ///
    /// # Panics
    ///
    /// When the output has no channel `index`.
    pub fn channel(&self, index: usize) -> &[f32] {
        &self.channels[index][..self.frames]
    }

    /// Returns the list for a render of `frames` frames, naming each
    /// channel's buffer with its whole size.
    ///
    /// # Panics
    ///
    /// When a channel has room for fewer than `frames` frames.
    pub(in crate::au) fn list(&mut self, frames: u32) -> NonNull<AudioBufferList> {
        let frames = frames as usize;
        for (buffer, channel) in self.list.buffers().iter_mut().zip(&mut self.channels) {
            assert!(channel.len() >= frames, "room for {frames} frames");
            *buffer = AudioBuffer {
                mNumberChannels: 1,
                mDataByteSize: u32::try_from(size_of_val(channel.as_slice())).expect("small"),
                mData: channel.as_mut_ptr().cast(),
            };
        }
        self.frames = frames;
        self.list.as_ptr()
    }

    /// The list's buffers, as the host or the component left them.
    #[cfg(test)]
    pub(in crate::au) fn buffers(&mut self) -> &mut [AudioBuffer] {
        self.list.buffers()
    }
}

/// A time stamp at sample 0.
pub(in crate::au) fn time_stamp() -> AudioTimeStamp {
    // SAFETY: a time stamp is numbers, which zero is a valid value of.
    let mut time: AudioTimeStamp = unsafe { MaybeUninit::zeroed().assume_init() };
    time.mFlags.0 = 1; // kAudioTimeStampSampleTimeValid
    time
}
