//! The render's checks and flags, its input pulled from a source that
//! fails or marks its output as silence, and the calls that a host makes from
//! inside a render.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_audio_toolbox::{
    AudioComponentInstance, AudioUnitAddRenderNotify, AudioUnitRenderActionFlags,
    AudioUnitUninitialize, kAudioUnitErr_CannotDoInCurrentContext, kAudioUnitErr_InvalidElement,
    kAudioUnitErr_NoConnection, kAudioUnitErr_TooManyFramesToProcess, kAudioUnitErr_Uninitialized,
    kAudioUnitProperty_LastRenderError, kAudioUnitProperty_MaximumFramesPerSlice,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_StreamFormat,
};
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};

use super::listeners::{POST_RENDER, PRE_RENDER, notify_renders};
use super::{
    Effect, GAIN, GLOBAL, INPUT, MidiEffect, NOTE, NOTE_ON, OK, OUTPUT, Output, PARAM_ERROR,
    Refused, RenderCallback, Synth, TestHost, during_activate, filled, render_into_its_own, seen,
};
use crate::Plugin;
use crate::au::buses::RenderProc;
use crate::au::render::buffers_of;
use crate::au::test_host::{Handle, time_stamp};

/// The flag that says a buffer holds silence.
const OUTPUT_IS_SILENCE: u32 = AudioUnitRenderActionFlags::UnitRenderAction_OutputIsSilence.0;
/// The flag of a notification after a render that failed.
const POST_RENDER_ERROR: u32 = AudioUnitRenderActionFlags::UnitRenderAction_PostRenderError.0;

/// The status that [`fail`] returns, which no call of the component's
/// returns.
const PULL_FAILED: i32 = -1;

/// A host's render callback that fails, as one whose own source has
/// nothing to give.
unsafe extern "C-unwind" fn fail(
    _data: *mut c_void,
    _flags: *mut u32,
    _time: *const AudioTimeStamp,
    _bus: u32,
    _frames: u32,
    _list: *mut AudioBufferList,
) -> i32 {
    PULL_FAILED
}

/// A host's render callback that fills the input with 0.5 and marks it as
/// silence, as a source may do without clearing its buffers.
unsafe extern "C-unwind" fn fill_and_call_it_silence(
    _data: *mut c_void,
    flags: *mut u32,
    _time: *const AudioTimeStamp,
    _bus: u32,
    frames: u32,
    list: *mut AudioBufferList,
) -> i32 {
    let list = NonNull::new(list).expect("a list");
    // SAFETY: the component's list, which holds its count of buffers.
    for buffer in unsafe { buffers_of(list) } {
        // SAFETY: each buffer has room for `frames` floats.
        unsafe { std::slice::from_raw_parts_mut(buffer.mData.cast::<f32>(), frames as usize) }
            .fill(0.5);
    }
    // SAFETY: the render's flags, valid for the call.
    unsafe { *flags |= OUTPUT_IS_SILENCE };
    OK
}

/// Feeds the input from the host's callback `proc_`, with no data.
fn feed_from<P: Plugin>(unit: &TestHost<P>, proc_: RenderProc) {
    let callback = RenderCallback {
        proc_: Some(proc_),
        data: std::ptr::null_mut(),
    };
    assert_eq!(
        unit.set(kAudioUnitProperty_SetRenderCallback, INPUT, 0, &callback),
        Ok(())
    );
}

#[test]
fn a_render_takes_no_more_frames_than_the_buffers_that_initialize_built() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    let frames = kAudioUnitProperty_MaximumFramesPerSlice;
    // SAFETY: the instance stays open until the end of the test, and the
    // handle is used only inside `Initialize`.
    let handle = unsafe { Handle::of(unit.unit()) };
    // A host's other thread sets a new maximum while `Initialize` builds the
    // processor and the buffers for the one before it.
    during_activate(move || {
        let _set = std::thread::scope(|scope| {
            scope
                .spawn(move || handle.set(frames, GLOBAL, 0, &4_096_u32))
                .join()
        });
    });
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(
        unit.get::<u32>(frames, GLOBAL, 0),
        Ok(4_096),
        "the other thread's maximum"
    );
    assert_eq!(seen(|seen| seen.setups[0].max_frames), 1156);
    assert_eq!(
        unit.render(4_096, 2),
        Err(Refused(kAudioUnitErr_TooManyFramesToProcess)),
        "more than the buffers hold"
    );
    assert_eq!(unit.render(1156, 2), Ok(filled(2, 1156, 0.25)));
    assert_eq!(seen(|seen| seen.blocks.clone()), [1156]);
}

#[test]
fn a_render_whose_input_pull_fails_still_plays_the_block_on_silent_input() {
    let renders = RefCell::new(Vec::new());
    let unit = TestHost::<MidiEffect>::new();
    feed_from(&unit, fail);
    notify_renders(&unit, &renders);
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi(NOTE_ON, 5), Ok(()));
    let (rendered, _, channels) = render_into_its_own(&unit, 0);
    assert_eq!(rendered, Err(Refused(PULL_FAILED)), "the pull's error");
    assert_eq!(
        channels,
        filled(2, 32, 1.0),
        "the block played on silent input"
    );
    assert_eq!(
        seen(|seen| seen.heard.clone()),
        [(5, NOTE.to_owned())],
        "its MIDI reached the plugin"
    );
    assert_eq!(
        *renders.borrow(),
        [PRE_RENDER, POST_RENDER | POST_RENDER_ERROR]
    );
    assert_eq!(
        unit.get::<i32>(kAudioUnitProperty_LastRenderError, GLOBAL, 0),
        Ok(PULL_FAILED)
    );
    drop(unit);
}

#[test]
fn an_effect_that_nothing_feeds_plays_silent_input_and_returns_no_connection() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    let (rendered, _, channels) = render_into_its_own(&unit, 0);
    assert_eq!(
        (rendered, channels),
        (Err(Refused(kAudioUnitErr_NoConnection)), filled(2, 32, 1.0))
    );
}

#[test]
fn a_render_of_another_bus_or_with_no_time_or_buffers_is_refused() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    let instance = unit.instance();
    let engine = instance.engine().expect("open");
    let mut output = Output::new(2, 32);
    let list = output.list(32).as_ptr();
    let time = time_stamp();
    let render = |time: *const AudioTimeStamp, bus, list| {
        let mut flags = 0;
        // SAFETY: the time and the list are null or live through the call,
        // and the list's two buffers hold 32 floats each.
        unsafe { crate::au::render::render(instance, engine, &mut flags, time, bus, 32, list) }
    };
    assert_eq!(render(&time, 1, list), kAudioUnitErr_InvalidElement);
    assert_eq!(render(std::ptr::null(), 0, list), PARAM_ERROR, "no time");
    assert_eq!(
        render(&time, 0, std::ptr::null_mut()),
        PARAM_ERROR,
        "no buffers"
    );
    assert_eq!(render(&time, 0, list), OK);
    assert_eq!(
        seen(|seen| seen.blocks.clone()),
        [32],
        "only the last played"
    );
}

#[test]
fn a_block_that_did_not_play_is_marked_as_silence_and_one_that_played_is_not() {
    let renders = RefCell::new(Vec::new());
    let unit = TestHost::<Synth>::new();
    notify_renders(&unit, &renders);
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    let (rendered, flags, channels) = render_into_its_own(&unit, OUTPUT_IS_SILENCE);
    assert_eq!(
        (rendered, flags & OUTPUT_IS_SILENCE, channels),
        (Ok(()), 0, filled(2, 32, 1.0)),
        "a flag that the host left set is cleared"
    );
    assert_eq!(renders.take()[1], POST_RENDER);

    unit.expect_faults(1);
    seen(|seen| seen.panic_in_process = true);
    let (rendered, flags, channels) = render_into_its_own(&unit, 0);
    seen(|seen| seen.panic_in_process = false);
    assert_eq!(
        (rendered, flags & OUTPUT_IS_SILENCE, channels),
        (Ok(()), OUTPUT_IS_SILENCE, filled(2, 32, 0.0)),
        "a processor that panicked plays nothing"
    );
    assert_eq!(renders.take()[1], POST_RENDER | OUTPUT_IS_SILENCE);
    drop(unit);
}

#[test]
fn an_input_that_its_source_marks_as_silence_is_silence() {
    let unit = TestHost::<Effect>::new();
    feed_from(&unit, fill_and_call_it_silence);
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(
        unit.render(32, 2),
        Ok(filled(2, 32, 1.0)),
        "the gain alone, not what the source left in its buffers"
    );
}

/// The instance that a call from inside its render uninitializes, and the
/// status that the call returned.
struct Inside {
    unit: AudioComponentInstance,
    status: Cell<Option<i32>>,
}

impl Inside {
    /// Uninitializes the instance from inside its own render, once, and
    /// keeps the status.
    fn uninitialize(&self) {
        if self.status.get().is_none() {
            // SAFETY: the open instance, whose render calls this.
            self.status
                .set(Some(unsafe { AudioUnitUninitialize(self.unit) }));
        }
    }
}

/// A render notification that uninitializes the instance that its data
/// names.
unsafe extern "C-unwind" fn uninitialize_in_notification(
    data: NonNull<c_void>,
    _flags: NonNull<AudioUnitRenderActionFlags>,
    _time: NonNull<AudioTimeStamp>,
    _bus: u32,
    _frames: u32,
    _list: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the test's own data, which outlives the instance.
    unsafe { data.cast::<Inside>().as_ref() }.uninitialize();
    OK
}

/// A host's render callback that uninitializes the instance that its data
/// names, and leaves the input as the component gave it.
unsafe extern "C-unwind" fn uninitialize_in_callback(
    data: *mut c_void,
    _flags: *mut u32,
    _time: *const AudioTimeStamp,
    _bus: u32,
    _frames: u32,
    _list: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the test's own data, which outlives the instance.
    unsafe { &*data.cast::<Inside>() }.uninitialize();
    OK
}

/// Renders once with `inside` uninitializing the instance from inside the
/// render, and checks that the call was refused and the instance stayed
/// initialized.
fn uninitialized_inside(unit: &TestHost<Effect>, inside: &Inside) {
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.render(32, 2).map(drop), Ok(()));
    assert_eq!(
        inside.status.get(),
        Some(kAudioUnitErr_CannotDoInCurrentContext)
    );
    let format = kAudioUnitProperty_StreamFormat;
    assert_eq!(unit.info(format, OUTPUT, 0), Ok((40, false)), "initialized");
    assert_eq!(unit.render(32, 2).map(drop), Ok(()), "and renders");
    assert_eq!(unit.uninitialize(), Ok(()), "outside a render");
    assert_eq!(
        unit.render(32, 2),
        Err(Refused(kAudioUnitErr_Uninitialized))
    );
}

#[test]
fn uninitialize_from_a_render_notification_is_refused_and_leaves_the_instance_initialized() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    let inside = Inside {
        unit: unit.unit(),
        status: Cell::new(None),
    };
    let data = NonNull::from(&inside).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and data that outlives it.
    let status =
        unsafe { AudioUnitAddRenderNotify(unit.unit(), Some(uninitialize_in_notification), data) };
    assert_eq!(status, OK);
    uninitialized_inside(&unit, &inside);
    drop(unit);
}

#[test]
fn uninitialize_from_the_input_callback_is_refused_and_leaves_the_instance_initialized() {
    let unit = TestHost::<Effect>::new();
    let inside = Inside {
        unit: unit.unit(),
        status: Cell::new(None),
    };
    let callback = RenderCallback {
        proc_: Some(uninitialize_in_callback),
        data: NonNull::from(&inside).cast().as_ptr(),
    };
    assert_eq!(
        unit.set(kAudioUnitProperty_SetRenderCallback, INPUT, 0, &callback),
        Ok(())
    );
    uninitialized_inside(&unit, &inside);
    drop(unit);
}
