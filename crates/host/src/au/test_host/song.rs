//! The test host's song, which it gives a plugin through the callbacks that
//! an Audio Units host sets.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_audio_toolbox::{
    HostCallbackInfo, kAudioUnitErr_CannotDoInCurrentContext, kAudioUnitProperty_HostCallbacks,
};

use super::super::instance::OK;
use super::{GLOBAL, Refused, TestHost};
use crate::{Plugin, Transport};

impl<P: Plugin> TestHost<P> {
    /// Sets what this host says of its song in each later render, through the
    /// callbacks that a host sets. The host has no callbacks until this is
    /// called.
    ///
    /// The song stands still between renders, so a test that plays on sets the
    /// next render's place itself. A callback always says whether the song
    /// plays and loops, so where `transport` has `None` there, the plugin
    /// reads `Some(false)`. Without `recording`, the host has only the older
    /// callback, which doesn't say whether it records.
    ///
    /// # Errors
    ///
    /// What the component refused the callbacks with.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../../doc/gain.rs")]
    /// use hapto_host::Transport;
    /// use hapto_host::au::TestHost;
    ///
    /// let host = TestHost::<Gain>::new();
    /// host.feed()?;
    /// let mut transport = Transport::default();
    /// transport.playing = Some(true);
    /// transport.tempo = Some(96.0);
    /// host.set_transport(transport)?;
    /// host.initialize()?;
    /// // The processor reads the tempo from this render.
    /// host.render(4, 2)?;
    /// # Ok::<(), hapto_host::au::Refused>(())
    /// ```
    pub fn set_transport(&self, transport: Transport) -> Result<(), Refused> {
        // Kept as long as the host, because a render may still read the one
        // before. The pointer is taken from the box in its place, because
        // moving a box ends the pointers taken from it before.
        let data = {
            let mut songs = self.songs.borrow_mut();
            songs.push(Box::new(transport));
            songs.last().map_or(std::ptr::null_mut(), |song| {
                NonNull::from(&**song).cast::<c_void>().as_ptr()
            })
        };
        let (state, state_2) = if transport.recording.is_some() {
            (None, Some(transport_state_2 as _))
        } else {
            (Some(transport_state as _), None)
        };
        self.set_host_callbacks(&HostCallbackInfo {
            hostUserData: data,
            beatAndTempoProc: Some(beat_and_tempo),
            musicalTimeLocationProc: Some(musical_time_location),
            transportStateProc: state,
            transportStateProc2: state_2,
        })
    }

    /// Sets the host's callbacks themselves.
    pub(in crate::au) fn set_host_callbacks(
        &self,
        callbacks: &HostCallbackInfo,
    ) -> Result<(), Refused> {
        self.handle()
            .set(kAudioUnitProperty_HostCallbacks, GLOBAL, 0, callbacks)
    }
}

/// The host's answer when its song has none of what a callback gives.
const UNKNOWN: i32 = kAudioUnitErr_CannotDoInCurrentContext;

/// Returns the song behind a callback's `data`.
///
/// # Safety
///
/// `data` is what [`TestHost::set_transport`] set, whose host is alive.
unsafe fn song<'a>(data: *mut c_void) -> &'a Transport {
    // SAFETY: the caller's. The host never changes a song once it's boxed.
    unsafe { &*data.cast::<Transport>() }
}

/// Writes `value` to the place `out`, if there is a value.
///
/// # Safety
///
/// `out` is valid for writing one `T`.
unsafe fn put<T>(out: *mut T, value: Option<T>) {
    if let Some(value) = value {
        // SAFETY: the caller's.
        unsafe { out.write(value) };
    }
}

unsafe extern "C-unwind" fn beat_and_tempo(
    data: *mut c_void,
    beat: *mut f64,
    tempo: *mut f64,
) -> i32 {
    // SAFETY: the component passes the data that this host set.
    let song = unsafe { song(data) };
    if song.position_beats.is_none() && song.tempo.is_none() {
        return UNKNOWN;
    }
    // SAFETY: the component passes a place for each value.
    unsafe {
        put(beat, song.position_beats);
        put(tempo, song.tempo);
    }
    OK
}

unsafe extern "C-unwind" fn musical_time_location(
    data: *mut c_void,
    to_next_beat: *mut u32,
    numerator: *mut f32,
    denominator: *mut u32,
    bar_start: *mut f64,
) -> i32 {
    // SAFETY: as in `beat_and_tempo`.
    let song = unsafe { song(data) };
    let signature = song.time_signature;
    if signature.is_none() && song.bar_start.is_none() {
        return UNKNOWN;
    }
    // SAFETY: as in `beat_and_tempo`.
    unsafe {
        to_next_beat.write(0);
        put(numerator, signature.map(|s| s.numerator as f32));
        put(denominator, signature.map(|s| s.denominator));
        put(bar_start, song.bar_start);
    }
    OK
}

unsafe extern "C-unwind" fn transport_state(
    data: *mut c_void,
    playing: *mut u8,
    changed: *mut u8,
    sample: *mut f64,
    looping: *mut u8,
    loop_start: *mut f64,
    loop_end: *mut f64,
) -> i32 {
    // SAFETY: as in `beat_and_tempo`.
    let song = unsafe { song(data) };
    // SAFETY: as in `beat_and_tempo`.
    unsafe {
        playing.write(u8::from(song.playing == Some(true)));
        changed.write(0);
        put(sample, song.position_samples.map(|samples| samples as f64));
        looping.write(u8::from(song.looping == Some(true)));
        put(loop_start, song.loop_points.map(|points| points.start));
        put(loop_end, song.loop_points.map(|points| points.end));
    }
    OK
}

unsafe extern "C-unwind" fn transport_state_2(
    data: *mut c_void,
    playing: *mut u8,
    recording: *mut u8,
    changed: *mut u8,
    sample: *mut f64,
    looping: *mut u8,
    loop_start: *mut f64,
    loop_end: *mut f64,
) -> i32 {
    // SAFETY: as in `beat_and_tempo`, for both.
    unsafe {
        recording.write(u8::from(song(data).recording == Some(true)));
        transport_state(
            data, playing, changed, sample, looping, loop_start, loop_end,
        )
    }
}
