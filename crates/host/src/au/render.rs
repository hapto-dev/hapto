//! The render call, in the order that Apple's base classes keep: the checks,
//! the notifications before, the input pulled from its source, the block,
//! and the notifications after.
//!
//! A render whose input can't be pulled still plays its block, on silent
//! input, and returns the pull's error. The MIDI that waited for the block
//! reaches the plugin on time, so no note-off is lost, and the host's
//! buffers hold this block's output.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{Ordering, fence};

use hapto_params::audio_thread;
use objc2_audio_toolbox::{
    AudioUnitRender, AudioUnitRenderActionFlags, kAudioUnitErr_InvalidElement,
    kAudioUnitErr_NoConnection, kAudioUnitErr_TooManyFramesToProcess, kAudioUnitErr_Uninitialized,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList, AudioTimeStamp};

use super::buses::{RenderProc, SAMPLE_BYTES, Source};
use super::host::{Host, Unit};
use super::instance::{Instance, PARAM_ERROR, Shared, check, status};
use super::is_instrument;
use super::midi_out::Lists;
use crate::boundary::queue::Timed;
use crate::engine::{Engine, HostBlock, MidiIn, Outcome};
use crate::{Event, Plugin};

/// The flag of a notification before the render.
const PRE_RENDER: u32 = AudioUnitRenderActionFlags::UnitRenderAction_PreRender.0;
/// The flag of a notification after the render.
const POST_RENDER: u32 = AudioUnitRenderActionFlags::UnitRenderAction_PostRender.0;
/// The flag that says a buffer holds silence.
const OUTPUT_IS_SILENCE: u32 = AudioUnitRenderActionFlags::UnitRenderAction_OutputIsSilence.0;
/// The flag of a notification after a render that failed.
const POST_RENDER_ERROR: u32 = AudioUnitRenderActionFlags::UnitRenderAction_PostRenderError.0;

/// A render notification that the host added: its callback and its data.
#[derive(Debug, Clone, Copy)]
pub(super) struct Notify {
    pub(super) proc_: RenderProc,
    pub(super) data: *mut c_void,
}

// SAFETY: the host's callback and its data, which the host lets the component
// call on its render thread.
unsafe impl Send for Notify {}
// SAFETY: as for `Send`, a notification is only copied and called through.
unsafe impl Sync for Notify {}

impl Notify {
    /// Whether this is the host's callback `proc_` with its data `data`.
    pub(super) fn is(&self, proc_: RenderProc, data: *mut c_void) -> bool {
        std::ptr::fn_addr_eq(self.proc_, proc_) && self.data == data
    }
}

/// An `AudioBufferList` in memory of its own, for a number of buffers fixed
/// when it is made.
pub(super) struct BufferList {
    /// The list's buffer count, padded to a word, then two words for each
    /// buffer: its channel count and size, then its data pointer. It is
    /// stored as `u64` words so that the list is aligned for its pointers.
    words: Vec<u64>,
    count: u32,
}

impl BufferList {
    pub(super) fn new(count: usize) -> BufferList {
        BufferList {
            words: vec![0; count.saturating_mul(2).saturating_add(1)],
            count: u32::try_from(count).unwrap_or(u32::MAX),
        }
    }

    /// The list, as AudioToolbox takes it.
    pub(super) fn as_ptr(&mut self) -> NonNull<AudioBufferList> {
        let list = self.words.as_mut_ptr().cast::<AudioBufferList>();
        // SAFETY: the words hold the list's header, and nothing else holds a
        // reference into them.
        unsafe { (*list).mNumberBuffers = self.count };
        // SAFETY: a vector's pointer is never null.
        unsafe { NonNull::new_unchecked(list) }
    }

    /// The list's buffers.
    pub(super) fn buffers(&mut self) -> &mut [AudioBuffer] {
        let list = self.as_ptr();
        // SAFETY: the words hold the header and `count` buffers, aligned for
        // their pointers, and the borrow of `self` keeps them while the slice
        // lives.
        unsafe { buffers_of(list) }
    }
}

/// Returns the buffers of the list at `list`.
///
/// # Safety
///
/// `list` is valid for the borrow and holds its count of buffers, one after
/// another, which nothing else reaches while the borrow lasts.
pub(super) unsafe fn buffers_of<'a>(list: NonNull<AudioBufferList>) -> &'a mut [AudioBuffer] {
    let list = list.as_ptr();
    // SAFETY: the caller's.
    unsafe {
        let count = (*list).mNumberBuffers as usize;
        let first = (&raw mut (*list).mBuffers).cast::<AudioBuffer>();
        std::slice::from_raw_parts_mut(first, count)
    }
}

/// The render's buffers, made at `Initialize` for the maximum frames per
/// slice, so a render allocates nothing.
pub(super) struct Buffers {
    /// The lists for the plugin's MIDI out, for a plugin that sends MIDI.
    midi_out: Option<Lists>,
    /// The frames that each channel holds.
    frames: u32,
    /// The input's channels, which a callback fills, and which hold silence
    /// for an input that has none.
    input: Vec<Vec<f32>>,
    /// The output's channels, for a host that passes no buffers of its own.
    output: Vec<Vec<f32>>,
    /// The list that the input is pulled into.
    input_list: BufferList,
    inputs: Vec<*mut f32>,
    outputs: Vec<*mut f32>,
}

// SAFETY: the pointers point into the buffers' own channels or the host's,
// and only the render thread that holds the buffers follows them.
unsafe impl Send for Buffers {}

impl Buffers {
    /// Buffers for `inputs` and `outputs` channels of `frames` frames, with
    /// `midi_out`'s lists for a plugin that sends MIDI.
    pub(super) fn new(
        inputs: usize,
        outputs: usize,
        frames: u32,
        midi_out: Option<Lists>,
    ) -> Buffers {
        let channels = |count: usize| -> Vec<Vec<f32>> {
            (0..count).map(|_| vec![0.0; frames as usize]).collect()
        };
        Buffers {
            midi_out,
            frames,
            input: channels(inputs),
            output: channels(outputs),
            input_list: BufferList::new(inputs),
            inputs: Vec::with_capacity(inputs),
            outputs: Vec::with_capacity(outputs),
        }
    }

    /// Points the inputs at the buffers' own channels, as silence.
    fn silent_input(&mut self, frames: usize) {
        self.inputs.clear();
        for channel in &mut self.input {
            channel
                .iter_mut()
                .take(frames)
                .for_each(|sample| *sample = 0.0);
            self.inputs.push(channel.as_mut_ptr());
        }
    }

    /// Points the outputs at the host's buffers in `io`, or at the buffers'
    /// own channels where the host passes none, and sets each buffer's size
    /// to the frames'.
    ///
    /// # Safety
    ///
    /// `io` is valid for the render and holds its count of buffers, which
    /// nothing else reaches during the render.
    unsafe fn use_outputs(&mut self, io: NonNull<AudioBufferList>, frames: u32) -> Result<(), i32> {
        let bytes = frames.saturating_mul(SAMPLE_BYTES);
        // SAFETY: the caller's.
        let outputs = unsafe { buffers_of(io) };
        let fits = |buffer: &AudioBuffer| buffer.mData.is_null() || buffer.mDataByteSize >= bytes;
        if outputs.len() != self.output.len() || !outputs.iter().all(fits) {
            return Err(PARAM_ERROR);
        }
        self.outputs.clear();
        for (buffer, own) in outputs.iter_mut().zip(&mut self.output) {
            if buffer.mData.is_null() {
                buffer.mData = own.as_mut_ptr().cast();
            }
            buffer.mDataByteSize = bytes;
            self.outputs.push(buffer.mData.cast());
        }
        Ok(())
    }

    /// Has the source unit render `frames` frames of its output `output`
    /// into the input list. A source supplies its own buffers when the data
    /// pointers are null.
    ///
    /// # Safety
    ///
    /// `time` is valid for the call.
    unsafe fn render_from(
        &mut self,
        unit: Unit,
        output: u32,
        flags: &mut u32,
        time: NonNull<AudioTimeStamp>,
        frames: u32,
    ) -> Result<(), i32> {
        let bytes = frames.saturating_mul(SAMPLE_BYTES);
        for buffer in self.input_list.buffers() {
            *buffer = AudioBuffer {
                mNumberChannels: 1,
                mDataByteSize: bytes,
                mData: std::ptr::null_mut(),
            };
        }
        let list = self.input_list.as_ptr();
        // SAFETY: the source unit renders into the list for the same time
        // and frames, on this render thread.
        check(unsafe {
            AudioUnitRender(
                unit.get(),
                std::ptr::from_mut(flags).cast::<AudioUnitRenderActionFlags>(),
                time,
                output,
                frames,
                list,
            )
        })
    }

    /// Has the host's callback fill the buffers' own input channels with
    /// `frames` frames.
    ///
    /// # Safety
    ///
    /// `time` is valid for the call, and `proc_` and `data` are the
    /// callback that the host set.
    unsafe fn call_back(
        &mut self,
        proc_: RenderProc,
        data: *mut c_void,
        flags: &mut u32,
        time: NonNull<AudioTimeStamp>,
        frames: u32,
    ) -> Result<(), i32> {
        let bytes = frames.saturating_mul(SAMPLE_BYTES);
        let own = self.input.iter_mut();
        for (buffer, channel) in self.input_list.buffers().iter_mut().zip(own) {
            *buffer = AudioBuffer {
                mNumberChannels: 1,
                mDataByteSize: bytes,
                mData: channel.as_mut_ptr().cast(),
            };
        }
        let list = self.input_list.as_ptr();
        // SAFETY: the host's own callback and data, with the render's time
        // and frames and the component's buffers.
        check(unsafe { proc_(data, flags, time.as_ptr(), 0, frames, list.as_ptr()) })
    }

    /// Points the inputs at what the source put in the input list, once
    /// each buffer is checked to hold `frames` frames.
    fn take_inputs(&mut self, frames: u32) -> Result<(), i32> {
        let bytes = frames.saturating_mul(SAMPLE_BYTES);
        for buffer in self.input_list.buffers().iter() {
            if buffer.mData.is_null() || buffer.mDataByteSize < bytes {
                return Err(PARAM_ERROR);
            }
            self.inputs.push(buffer.mData.cast());
        }
        Ok(())
    }
}

thread_local! {
    /// A byte whose address differs on each thread.
    static THREAD: u8 = const { 0 };
}

/// Returns a number that names the calling thread among the threads that
/// run.
pub(super) fn this_thread() -> usize {
    THREAD.with(|mark| std::ptr::from_ref(mark).addr())
}

/// Marks the instance's buffers as held by this thread's render until it
/// drops, so a call that the render's callbacks make can tell.
///
/// It also counts the render as started, then as finished when it drops, for
/// a set of a MIDI output callback that waits for a render under way. The
/// fence orders the count before the render reads the callbacks.
struct Rendering<'a>(&'a Shared);

impl<'a> Rendering<'a> {
    fn mark(shared: &'a Shared) -> Rendering<'a> {
        shared.render_thread.store(this_thread(), Ordering::Release);
        shared.renders_started.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::SeqCst);
        Rendering(shared)
    }
}

impl Drop for Rendering<'_> {
    fn drop(&mut self) {
        self.0.renders_finished.fetch_add(1, Ordering::Release);
        self.0.render_thread.store(0, Ordering::Release);
    }
}

/// Renders `frames` frames of output bus `bus` into `io`, and keeps an error
/// as the last render error.
///
/// # Safety
///
/// AudioToolbox's contract for `AudioUnitRender`: `flags` is null or valid,
/// `time` and `io` are valid for the call, and `io` holds `mNumberBuffers`
/// buffers, each with room for its stated size where its data is not null.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(super) unsafe fn render<P: Plugin>(
    instance: &Instance<P>,
    engine: &Engine<P, Host>,
    flags: *mut u32,
    time: *const AudioTimeStamp,
    bus: u32,
    frames: u32,
    io: *mut AudioBufferList,
) -> i32 {
    let _audio = audio_thread::enter();
    // SAFETY: the caller's, passed on.
    let result = unsafe { checked(instance, engine, flags, time, bus, frames, io) };
    if let Err(error) = result {
        instance.shared.render_failed(error);
    }
    status(result)
}

/// The render, from its checks on.
///
/// # Safety
///
/// As [`render`]'s.
unsafe fn checked<P: Plugin>(
    instance: &Instance<P>,
    engine: &Engine<P, Host>,
    flags: *mut u32,
    time: *const AudioTimeStamp,
    bus: u32,
    frames: u32,
    io: *mut AudioBufferList,
) -> Result<(), i32> {
    let shared = &instance.shared;
    if !instance.is_initialized() {
        return Err(kAudioUnitErr_Uninitialized);
    }
    if frames > shared.max_frames.load(Ordering::Acquire) {
        return Err(kAudioUnitErr_TooManyFramesToProcess);
    }
    if bus != 0 {
        return Err(kAudioUnitErr_InvalidElement);
    }
    let (Some(time), Some(io)) = (NonNull::new(time.cast_mut()), NonNull::new(io)) else {
        return Err(PARAM_ERROR);
    };
    let mut no_flags = 0;
    // SAFETY: the caller's contract: `flags` is null or valid.
    let flags = unsafe { flags.as_mut() }.unwrap_or(&mut no_flags);
    let mut held = shared
        .buffers
        .try_hold()
        .ok_or(kAudioUnitErr_Uninitialized)?;
    let buffers = held.as_mut().ok_or(kAudioUnitErr_Uninitialized)?;
    // The host may have set another maximum since `Initialize` made the
    // buffers, so their own size decides.
    if frames > buffers.frames {
        return Err(kAudioUnitErr_TooManyFramesToProcess);
    }
    let _rendering = Rendering::mark(shared);
    // SAFETY: the caller's contract for `io`.
    unsafe { buffers.use_outputs(io, frames) }?;
    notify(
        shared.notifies.get(),
        *flags | PRE_RENDER,
        time,
        bus,
        frames,
        io,
    );
    // SAFETY: `time` is valid for the call.
    let pulled = unsafe { pull::<P>(shared.source.get(), buffers, flags, time, frames) };
    if pulled.is_err() {
        buffers.silent_input(frames as usize);
    }
    // SAFETY: the inputs and outputs hold `frames` floats each: the buffers'
    // own, the host's checked above, or what the source returned for this
    // many frames.
    let silent = unsafe { play(instance, engine, buffers, frames as usize, time) };
    if silent {
        *flags |= OUTPUT_IS_SILENCE;
    } else {
        *flags &= !OUTPUT_IS_SILENCE;
    }
    let after = if pulled.is_ok() {
        POST_RENDER
    } else {
        POST_RENDER | POST_RENDER_ERROR
    };
    notify(shared.notifies.get(), *flags | after, time, bus, frames, io);
    pulled
}

/// Calls each render notification with `flags`.
fn notify(
    notifies: &[Notify],
    flags: u32,
    time: NonNull<AudioTimeStamp>,
    bus: u32,
    frames: u32,
    io: NonNull<AudioBufferList>,
) {
    for notify in notifies {
        let mut flags = flags;
        // SAFETY: the host's own callback and data, called on its render
        // thread with the render's own arguments.
        unsafe {
            (notify.proc_)(
                notify.data,
                &mut flags,
                time.as_ptr(),
                bus,
                frames,
                io.as_ptr(),
            )
        };
    }
}

/// Pulls `frames` frames of input from `source` into the buffers, and points
/// the buffers' inputs at it. A component with no input bus pulls nothing,
/// an instrument with no source renders with silent input, and an input that
/// its source calls silence is silence.
///
/// # Safety
///
/// `time` is valid for the call.
unsafe fn pull<P: Plugin>(
    source: &Source,
    buffers: &mut Buffers,
    flags: &mut u32,
    time: NonNull<AudioTimeStamp>,
    frames: u32,
) -> Result<(), i32> {
    buffers.inputs.clear();
    if buffers.input.is_empty() {
        return Ok(());
    }
    match *source {
        Source::None if is_instrument::<P>() => {
            buffers.silent_input(frames as usize);
            return Ok(());
        }
        Source::None => return Err(kAudioUnitErr_NoConnection),
        Source::Connection { unit, output } => {
            // SAFETY: the caller's `time`.
            unsafe { buffers.render_from(unit, output, flags, time, frames) }?;
        }
        Source::Callback { proc_, data } => {
            // SAFETY: the caller's `time`, and the callback that the host set.
            unsafe { buffers.call_back(proc_, data, flags, time, frames) }?;
        }
    }
    if *flags & OUTPUT_IS_SILENCE != 0 {
        // The source's buffers may hold anything when it says they hold
        // silence.
        buffers.silent_input(frames as usize);
        return Ok(());
    }
    buffers.take_inputs(frames)
}

/// Plays the block through the engine, or passes the input through while the
/// host bypasses the plugin, and sends the plugin's MIDI out to the host's
/// callbacks with the render's time stamp `time`. Returns whether the output
/// is silence.
///
/// # Safety
///
/// The buffers' inputs and outputs each hold `frames` floats, valid for the
/// call.
unsafe fn play<P: Plugin>(
    instance: &Instance<P>,
    engine: &Engine<P, Host>,
    buffers: &mut Buffers,
    frames: usize,
    time: NonNull<AudioTimeStamp>,
) -> bool {
    let shared = &instance.shared;
    if shared.bypass.load(Ordering::Acquire) {
        // The plugin receives no MIDI while bypassed, so the MIDI that waits
        // is dropped.
        shared.midi.clear();
        for (index, output) in buffers.outputs.iter().enumerate() {
            match buffers.inputs.get(index).or(buffers.inputs.first()) {
                // SAFETY: the caller's. Both hold `frames` floats, and may be
                // one buffer.
                Some(input) => unsafe { std::ptr::copy(*input, *output, frames) },
                // SAFETY: as above, for the output alone.
                None => unsafe { std::ptr::write_bytes(*output, 0, frames) },
            }
        }
        return buffers.inputs.is_empty();
    }
    let last = u32::try_from(frames.saturating_sub(1)).unwrap_or(u32::MAX);
    let midi = |midi: &mut MidiIn<'_>| {
        let dropped = shared.midi.drain(|Timed { offset, words }| {
            midi.push(Event::new(offset.min(last), words));
        });
        midi.add_dropped(dropped);
        midi.add_dropped_sysex(shared.dropped_sysex.swap(0, Ordering::Relaxed));
    };
    let callbacks = shared.midi_callbacks.get();
    // The engine replies to MIDI-CI in-band only while its replies have a
    // callback to go to.
    engine.set_midi_ci(callbacks.is_set());
    let protocol = instance.midi_protocol();
    let midi_out = &mut buffers.midi_out;
    if shared.reset_midi_out.swap(false, Ordering::AcqRel)
        && let Some(lists) = midi_out.as_mut()
    {
        lists.reset();
    }
    let sent = |sent: &[Event]| {
        if let Some(lists) = midi_out {
            let lost = lists.send(sent, callbacks, protocol, time);
            shared.midi_out_lost.fetch_add(lost, Ordering::Relaxed);
        }
    };
    let block = HostBlock {
        frames,
        inputs: &buffers.inputs,
        outputs: &buffers.outputs,
        // SAFETY: this is inside the host's render.
        transport: unsafe { shared.host_callbacks.get().transport() },
    };
    // SAFETY: the caller's contract, passed on.
    let outcome = unsafe { engine.process(block, |_| {}, midi, sent) };
    if outcome != Outcome::Silent {
        return false;
    }
    for output in &buffers.outputs {
        // SAFETY: as above.
        unsafe { std::ptr::write_bytes(*output, 0, frames) };
    }
    true
}
