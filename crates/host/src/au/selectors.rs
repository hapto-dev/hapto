//! The selectors: each one an `extern "C-unwind"` function with its exact
//! prototype, and the lookup that hands AudioToolbox the ones that the
//! component's type has.
//!
//! The lookup returns null for a selector that the type has no use for,
//! because AudioToolbox and `auval` treat an offered one as supported.
//! AudioToolbox calls each selector through its own prototype, so each is
//! handed over as the variadic type that the lookup returns. Every selector
//! takes the instance as a reference, which has the pointer's ABI, because
//! AudioToolbox passes the factory's pointer, which stays valid through each
//! call.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::Ordering;

use hapto_params::audio_thread;
use objc2_audio_toolbox::{
    AUParameterEventType, AudioComponentMethod, kAudioUnitAddPropertyListenerSelect,
    kAudioUnitAddRenderNotifySelect, kAudioUnitErr_CannotDoInCurrentContext,
    kAudioUnitErr_FailedInitialization, kAudioUnitErr_FormatNotSupported,
    kAudioUnitErr_InvalidParameter, kAudioUnitErr_InvalidParameterValue,
    kAudioUnitErr_InvalidScope, kAudioUnitErr_Uninitialized, kAudioUnitGetParameterSelect,
    kAudioUnitGetPropertyInfoSelect, kAudioUnitGetPropertySelect, kAudioUnitInitializeSelect,
    kAudioUnitRemovePropertyListenerSelect, kAudioUnitRemovePropertyListenerWithUserDataSelect,
    kAudioUnitRemoveRenderNotifySelect, kAudioUnitRenderSelect, kAudioUnitResetSelect,
    kAudioUnitScheduleParametersSelect, kAudioUnitScope_Global, kAudioUnitSetParameterSelect,
    kAudioUnitSetPropertySelect, kAudioUnitUninitializeSelect, kMusicDeviceMIDIEventListSelect,
    kMusicDeviceMIDIEventSelect, kMusicDeviceSysExSelect,
};
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};

use super::buses::{self, RenderProc};
use super::data::{InData, OutData};
use super::host::Host;
use super::instance::{Instance, OK, PARAM_ERROR};
use super::listeners::ListenerProc;
use super::midi::{midi_event, midi_event_list, sysex};
use super::midi_out::{Lists, sends_midi};
use super::params;
use super::properties::Property;
use super::render::{self, Buffers, Notify};
use super::takes_midi;
use crate::Plugin;
use crate::engine::{Engine, Setup};

// AudioToolbox's selectors, under upper-case names, because Rust warns about
// a lower-case constant in a pattern.
const INITIALIZE: u32 = kAudioUnitInitializeSelect;
const UNINITIALIZE: u32 = kAudioUnitUninitializeSelect;
const GET_PROPERTY_INFO: u32 = kAudioUnitGetPropertyInfoSelect;
const GET_PROPERTY: u32 = kAudioUnitGetPropertySelect;
const SET_PROPERTY: u32 = kAudioUnitSetPropertySelect;
const GET_PARAMETER: u32 = kAudioUnitGetParameterSelect;
const SET_PARAMETER: u32 = kAudioUnitSetParameterSelect;
const RESET: u32 = kAudioUnitResetSelect;
const ADD_PROPERTY_LISTENER: u32 = kAudioUnitAddPropertyListenerSelect;
const REMOVE_PROPERTY_LISTENER: u32 = kAudioUnitRemovePropertyListenerSelect;
const RENDER: u32 = kAudioUnitRenderSelect;
const ADD_RENDER_NOTIFY: u32 = kAudioUnitAddRenderNotifySelect;
const REMOVE_RENDER_NOTIFY: u32 = kAudioUnitRemoveRenderNotifySelect;
const SCHEDULE_PARAMETERS: u32 = kAudioUnitScheduleParametersSelect;
const REMOVE_PROPERTY_LISTENER_WITH_USER_DATA: u32 =
    kAudioUnitRemovePropertyListenerWithUserDataSelect;
const MIDI_EVENT: u32 = kMusicDeviceMIDIEventSelect;
const SYSEX: u32 = kMusicDeviceSysExSelect;
const MIDI_EVENT_LIST: u32 = kMusicDeviceMIDIEventListSelect;

/// The type that the lookup returns every selector's function as.
type Method = unsafe extern "C-unwind" fn(NonNull<c_void>, ...) -> i32;

// Each selector's prototype, under the name of its typedef in the headers,
// with the instance as a reference and nullable pointers where a host may
// pass null.
type AudioUnitInitializeProc<P> = unsafe extern "C-unwind" fn(&Instance<P>) -> i32;
type AudioUnitUninitializeProc<P> = unsafe extern "C-unwind" fn(&Instance<P>) -> i32;
type AudioUnitGetPropertyInfoProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, u32, u32, *mut u32, *mut u8) -> i32;
type AudioUnitGetPropertyProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, u32, u32, *mut c_void, *mut u32) -> i32;
type AudioUnitSetPropertyProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, u32, u32, *const c_void, u32) -> i32;
type AudioUnitAddPropertyListenerProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, Option<ListenerProc>, *mut c_void) -> i32;
type AudioUnitRemovePropertyListenerProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, Option<ListenerProc>) -> i32;
type AudioUnitRemovePropertyListenerWithUserDataProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, Option<ListenerProc>, *mut c_void) -> i32;
type AudioUnitAddRenderNotifyProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, Option<RenderProc>, *mut c_void) -> i32;
type AudioUnitRemoveRenderNotifyProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, Option<RenderProc>, *mut c_void) -> i32;
type AudioUnitGetParameterProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, u32, u32, *mut f32) -> i32;
type AudioUnitSetParameterProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, u32, u32, f32, u32) -> i32;
type AudioUnitScheduleParametersProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, *const ParameterEvent, u32) -> i32;
type AudioUnitRenderProc<P> = unsafe extern "C-unwind" fn(
    &Instance<P>,
    *mut u32,
    *const AudioTimeStamp,
    u32,
    u32,
    *mut AudioBufferList,
) -> i32;
type AudioUnitResetProc<P> = unsafe extern "C-unwind" fn(&Instance<P>, u32, u32) -> i32;
type MusicDeviceMIDIEventProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, u32, u32, u32) -> i32;
type MusicDeviceSysExProc<P> = unsafe extern "C-unwind" fn(&Instance<P>, *const u8, u32) -> i32;
/// The event list's selector, which the headers declare no typedef for.
type MusicDeviceMIDIEventListProc<P> =
    unsafe extern "C-unwind" fn(&Instance<P>, u32, *const c_void) -> i32;

/// `AudioUnitParameterEvent`, as `AUComponent.h` lays it out, which
/// objc2-audio-toolbox leaves out because it holds a union. Its last four
/// words are an immediate event's frame and value, or a ramp's start frame,
/// length, start value and end value, and the event's type says which of
/// them the host wrote.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct ParameterEvent {
    pub(super) scope: u32,
    /// Never read, because Hapto's parameters are global.
    pub(super) element: u32,
    pub(super) parameter: u32,
    pub(super) event_type: u32,
    pub(super) values: [u32; 4],
}

impl ParameterEvent {
    /// The word of `values` that holds an immediate event's value.
    const IMMEDIATE_VALUE: usize = 1;
    /// The word of `values` that holds a ramp's end value.
    const RAMP_END: usize = 3;
}

/// Hands a selector's function to AudioToolbox as the lookup's type, once
/// the compiler has checked that it has the selector's prototype.
macro_rules! method {
    ($function:expr, $prototype:ty) => {
        // SAFETY: AudioToolbox calls the function through the selector's
        // prototype, which the function has, and not through the variadic
        // type that the lookup returns. The prototype's first argument is
        // the factory's pointer, which a reference to the instance shares
        // its ABI with.
        Some(unsafe { std::mem::transmute::<$prototype, Method>($function) })
    };
}

/// Returns the function of `selector`, or null for one that the component
/// doesn't have.
pub(super) unsafe extern "C-unwind" fn lookup<P: Plugin>(selector: i16) -> AudioComponentMethod {
    let midi = takes_midi::<P>();
    match u32::from(selector.cast_unsigned()) {
        INITIALIZE => method!(initialize::<P>, AudioUnitInitializeProc<P>),
        UNINITIALIZE => method!(uninitialize::<P>, AudioUnitUninitializeProc<P>),
        GET_PROPERTY_INFO => method!(get_property_info::<P>, AudioUnitGetPropertyInfoProc<P>),
        GET_PROPERTY => method!(get_property::<P>, AudioUnitGetPropertyProc<P>),
        SET_PROPERTY => method!(set_property::<P>, AudioUnitSetPropertyProc<P>),
        ADD_PROPERTY_LISTENER => {
            method!(
                add_property_listener::<P>,
                AudioUnitAddPropertyListenerProc<P>
            )
        }
        REMOVE_PROPERTY_LISTENER => {
            method!(
                remove_property_listener::<P>,
                AudioUnitRemovePropertyListenerProc<P>
            )
        }
        REMOVE_PROPERTY_LISTENER_WITH_USER_DATA => method!(
            remove_property_listener_with_user_data::<P>,
            AudioUnitRemovePropertyListenerWithUserDataProc<P>
        ),
        ADD_RENDER_NOTIFY => method!(add_render_notify::<P>, AudioUnitAddRenderNotifyProc<P>),
        REMOVE_RENDER_NOTIFY => {
            method!(
                remove_render_notify::<P>,
                AudioUnitRemoveRenderNotifyProc<P>
            )
        }
        GET_PARAMETER => method!(get_parameter::<P>, AudioUnitGetParameterProc<P>),
        SET_PARAMETER => method!(set_parameter::<P>, AudioUnitSetParameterProc<P>),
        SCHEDULE_PARAMETERS => {
            method!(schedule_parameters::<P>, AudioUnitScheduleParametersProc<P>)
        }
        RENDER => method!(render::<P>, AudioUnitRenderProc<P>),
        RESET => method!(reset::<P>, AudioUnitResetProc<P>),
        MIDI_EVENT if midi => method!(midi_event::<P>, MusicDeviceMIDIEventProc<P>),
        SYSEX if midi => method!(sysex::<P>, MusicDeviceSysExProc<P>),
        MIDI_EVENT_LIST if midi => {
            method!(midi_event_list::<P>, MusicDeviceMIDIEventListProc<P>)
        }
        _ => None,
    }
}

/// Builds the processor for the buses' formats and the maximum frames per
/// slice, and the render's buffers.
extern "C-unwind" fn initialize<P: Plugin>(instance: &Instance<P>) -> i32 {
    let _entered = instance.enter();
    let mut reports_another = false;
    let status = instance.call_main(kAudioUnitErr_FailedInitialization, |engine| {
        if instance.is_initialized() {
            return Ok(());
        }
        let (input, output) = {
            let state = instance.state();
            (state.input.format, state.output.format)
        };
        let layout = buses::layout::<P>(input, output).ok_or(kAudioUnitErr_FormatNotSupported)?;
        let max_frames = instance.shared.max_frames.load(Ordering::Acquire);
        let setup =
            Setup::new(output.rate, max_frames as usize).ok_or(kAudioUnitErr_FormatNotSupported)?;
        let main = engine.main().ok_or(kAudioUnitErr_FailedInitialization)?;
        if !engine.activate(&main, setup, layout) {
            return Err(kAudioUnitErr_FailedInitialization);
        }
        // Made whether or not the host has set a MIDI output callback yet, so
        // one that it sets later finds room.
        let midi_out =
            sends_midi::<P>().then(|| Lists::new(engine.midi_out_room(), P::INFO.midi_groups));
        // A render refuses a block until the instance is initialized, so it
        // holds no buffers now and this doesn't wait.
        *instance.shared.buffers.hold() = Some(Buffers::new(
            layout.inputs,
            layout.outputs,
            max_frames,
            midi_out,
        ));
        reports_another = instance.mark_initialized();
        Ok(())
    });
    if reports_another {
        // Notified here and not in the body, which can run on the main thread
        // while this thread waits for it. A listener there that needed a lock
        // of this thread's would never get it.
        instance.notify(Property::MidiProtocol, kAudioUnitScope_Global, 0);
    }
    status
}

/// Takes the processor back, and frees the render's buffers and the MIDI
/// that waits for a render.
extern "C-unwind" fn uninitialize<P: Plugin>(instance: &Instance<P>) -> i32 {
    // A callback of the instance's own render that uninitialized it would
    // wait for that render forever. This is checked on the calling thread,
    // before the body may move to the main thread.
    if instance.shared.render_thread.load(Ordering::Acquire) == render::this_thread() {
        return kAudioUnitErr_CannotDoInCurrentContext;
    }
    let _entered = instance.enter();
    let mut reports_another = false;
    let status = instance.call_main(OK, |engine| {
        let Some(another) = instance.mark_uninitialized() else {
            return Ok(());
        };
        reports_another = another;
        // A render that runs holds the buffers, and this waits for it with no
        // lock held, because its notifications may call back in.
        let mut buffers = instance.shared.buffers.hold();
        buffers.take();
        instance.shared.midi.clear();
        drop(buffers);
        if let Some(main) = engine.main() {
            engine.deactivate(&main);
        }
        Ok(())
    });
    if reports_another {
        // Notified here for the reason that `initialize` gives, and because a
        // listener may initialize the instance again, which needs the body to
        // have taken the processor back.
        instance.notify(Property::MidiProtocol, kAudioUnitScope_Global, 0);
    }
    status
}

/// Returns a property's size and whether a host may set it. Both are written
/// on an error too, as `auval` expects.
///
/// # Safety
///
/// `size` and `writable` are each null or valid for a write.
unsafe extern "C-unwind" fn get_property_info<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    scope: u32,
    element: u32,
    size: *mut u32,
    writable: *mut u8,
) -> i32 {
    instance.call(kAudioUnitErr_FailedInitialization, |engine| {
        let found = instance.property_info(engine, id, scope, element);
        let info = found.unwrap_or_default();
        // SAFETY: the caller's.
        if let Some(size) = unsafe { size.as_mut() } {
            *size = info.size;
        }
        // SAFETY: the caller's.
        if let Some(writable) = unsafe { writable.as_mut() } {
            *writable = u8::from(info.writable);
        }
        found.map(drop)
    })
}

/// Copies a property into the host's buffer. It follows the size rules of
/// Apple's base classes. With no buffer, the host gets only the size, and a
/// buffer smaller than the property gets the property's first bytes.
///
/// # Safety
///
/// `size` is null or valid for reading and writing, and `data` is null or
/// valid for reading and writing `*size` bytes.
unsafe extern "C-unwind" fn get_property<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    scope: u32,
    element: u32,
    data: *mut c_void,
    size: *mut u32,
) -> i32 {
    // SAFETY: the caller's.
    let Some(size) = (unsafe { size.as_mut() }) else {
        return PARAM_ERROR;
    };
    instance.call(kAudioUnitErr_FailedInitialization, |engine| {
        let Some(data) = NonNull::new(data) else {
            let found = instance.property_info(engine, id, scope, element);
            *size = found.map_or(0, |info| info.size);
            return found.map(drop);
        };
        if *size == 0 {
            return Err(PARAM_ERROR);
        }
        // SAFETY: the caller's: `data` holds `*size` bytes.
        let mut out = unsafe { OutData::new(data, *size) };
        let result = instance.get_property(engine, id, scope, element, &mut out);
        *size = if result.is_ok() { out.size() } else { 0 };
        result
    })
}

/// Sets a property, and then notifies the listeners of what changed,
/// outside any lock.
///
/// # Safety
///
/// `data` is null or valid for reading `size` bytes.
unsafe extern "C-unwind" fn set_property<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    scope: u32,
    element: u32,
    data: *const c_void,
    size: u32,
) -> i32 {
    if data.is_null() != (size == 0) {
        return PARAM_ERROR;
    }
    // SAFETY: the caller's.
    let data = unsafe { InData::new(data, size) };
    instance.call(kAudioUnitErr_FailedInitialization, |engine| {
        if let Some(changed) = instance.set_property(engine, id, scope, element, data)? {
            instance.notify(changed, scope, element);
        }
        Ok(())
    })
}

extern "C-unwind" fn add_property_listener<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    proc_: Option<ListenerProc>,
    data: *mut c_void,
) -> i32 {
    let Some(proc_) = proc_ else {
        return PARAM_ERROR;
    };
    instance.call(PARAM_ERROR, |_| {
        instance.listeners.add(id, proc_, data);
        Ok(())
    })
}

extern "C-unwind" fn remove_property_listener<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    proc_: Option<ListenerProc>,
) -> i32 {
    let Some(proc_) = proc_ else {
        return PARAM_ERROR;
    };
    instance.call(PARAM_ERROR, |_| {
        instance.listeners.remove(id, proc_, None);
        Ok(())
    })
}

extern "C-unwind" fn remove_property_listener_with_user_data<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    proc_: Option<ListenerProc>,
    data: *mut c_void,
) -> i32 {
    let Some(proc_) = proc_ else {
        return PARAM_ERROR;
    };
    instance.call(PARAM_ERROR, |_| {
        instance.listeners.remove(id, proc_, Some(data));
        Ok(())
    })
}

/// Adds a render notification, once, as Apple's base classes add it.
extern "C-unwind" fn add_render_notify<P: Plugin>(
    instance: &Instance<P>,
    proc_: Option<RenderProc>,
    data: *mut c_void,
) -> i32 {
    let Some(proc_) = proc_ else {
        return PARAM_ERROR;
    };
    instance.call(PARAM_ERROR, |_| {
        instance.shared.notifies.update(|notifies| {
            let added = !notifies.iter().any(|notify| notify.is(proc_, data));
            added.then(|| {
                let mut notifies = notifies.clone();
                notifies.push(Notify { proc_, data });
                notifies
            })
        });
        Ok(())
    })
}

extern "C-unwind" fn remove_render_notify<P: Plugin>(
    instance: &Instance<P>,
    proc_: Option<RenderProc>,
    data: *mut c_void,
) -> i32 {
    let Some(proc_) = proc_ else {
        return PARAM_ERROR;
    };
    instance.call(PARAM_ERROR, |_| {
        instance.shared.notifies.update(|notifies| {
            let found = notifies.iter().any(|notify| notify.is(proc_, data));
            found.then(|| {
                let mut notifies = notifies.clone();
                notifies.retain(|notify| !notify.is(proc_, data));
                notifies
            })
        });
        Ok(())
    })
}

/// Returns a parameter's value, in its own units. Any thread, without
/// waiting.
///
/// # Safety
///
/// `value` is null or valid for a write.
unsafe extern "C-unwind" fn get_parameter<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    scope: u32,
    _element: u32,
    value: *mut f32,
) -> i32 {
    let _audio = audio_thread::enter();
    // SAFETY: the caller's.
    let Some(value) = (unsafe { value.as_mut() }) else {
        return PARAM_ERROR;
    };
    instance.call(kAudioUnitErr_InvalidParameter, |engine| {
        if scope != kAudioUnitScope_Global {
            return Err(kAudioUnitErr_InvalidScope);
        }
        let (param, _) = params::param(engine.set(), id).ok_or(kAudioUnitErr_InvalidParameter)?;
        *value = engine.set().value(param);
        Ok(())
    })
}

/// Writes a parameter, in its own units, as a host's write: at once, so a
/// read returns it. Any thread, without waiting.
extern "C-unwind" fn set_parameter<P: Plugin>(
    instance: &Instance<P>,
    id: u32,
    scope: u32,
    _element: u32,
    value: f32,
    _offset: u32,
) -> i32 {
    let _audio = audio_thread::enter();
    instance.call(kAudioUnitErr_InvalidParameter, |engine| {
        write(engine, id, scope, value)
    })
}

/// Applies the host's scheduled parameter events, each at once, as a host's
/// write. A ramp lands at its end value, and an event that names no
/// parameter leaves the others to apply, as Apple's base classes have it.
///
/// # Safety
///
/// `events` is null or holds `count` events.
unsafe extern "C-unwind" fn schedule_parameters<P: Plugin>(
    instance: &Instance<P>,
    events: *const ParameterEvent,
    count: u32,
) -> i32 {
    let _audio = audio_thread::enter();
    if events.is_null() {
        return PARAM_ERROR;
    }
    instance.call(kAudioUnitErr_InvalidParameter, |engine| {
        for index in 0..count as usize {
            // SAFETY: the caller's: `events` holds more than `index` events.
            // Each field is read on its own, and the value from the word that
            // the event's type says the host wrote.
            let (scope, parameter, value) = unsafe {
                let event = events.add(index);
                let ramped = (&raw const (*event).event_type).read()
                    == AUParameterEventType::ParameterEvent_Ramped.0;
                let word = if ramped {
                    ParameterEvent::RAMP_END
                } else {
                    ParameterEvent::IMMEDIATE_VALUE
                };
                (
                    (&raw const (*event).scope).read(),
                    (&raw const (*event).parameter).read(),
                    f32::from_bits((&raw const (*event).values[word]).read()),
                )
            };
            let _skipped = write(engine, parameter, scope, value);
        }
        Ok(())
    })
}

/// Writes a parameter, in its own units, as a host's write.
fn write<P: Plugin>(engine: &Engine<P, Host>, id: u32, scope: u32, value: f32) -> Result<(), i32> {
    if !value.is_finite() {
        return Err(kAudioUnitErr_InvalidParameterValue);
    }
    if scope != kAudioUnitScope_Global {
        return Err(kAudioUnitErr_InvalidScope);
    }
    let (param, decl) = params::param(engine.set(), id).ok_or(kAudioUnitErr_InvalidParameter)?;
    engine.host_write(param, decl.kind.normalize(value));
    Ok(())
}

/// Renders a block.
///
/// # Safety
///
/// AudioToolbox's contract for `AudioUnitRender`, as [`render::render`]
/// takes it.
unsafe extern "C-unwind" fn render<P: Plugin>(
    instance: &Instance<P>,
    flags: *mut u32,
    time: *const AudioTimeStamp,
    bus: u32,
    frames: u32,
    io: *mut AudioBufferList,
) -> i32 {
    let _entered = instance.enter();
    let Some(engine) = instance.engine() else {
        return kAudioUnitErr_Uninitialized;
    };
    let status = engine.guard(kAudioUnitErr_Uninitialized, || {
        // SAFETY: the caller's, passed on.
        unsafe { render::render(instance, engine, flags, time, bus, frames, io) }
    });
    if instance.shared.offline.load(Ordering::Acquire) {
        engine.await_program();
    }
    status
}

/// Has the next render reset the processor first, and forget what the MIDI
/// out keeps from block to block.
extern "C-unwind" fn reset<P: Plugin>(instance: &Instance<P>, _scope: u32, _element: u32) -> i32 {
    instance.call(OK, |engine| {
        engine.request_reset();
        instance
            .shared
            .reset_midi_out
            .store(true, Ordering::Release);
        Ok(())
    })
}
