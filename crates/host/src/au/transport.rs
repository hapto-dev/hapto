//! The host's song, as the callbacks that an Audio Units host sets give it.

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

use objc2_audio_toolbox::HostCallbackInfo;

use super::data::AnyBitPattern;
use super::instance::OK;
use crate::{LoopPoints, TimeSignature, Transport};

// SAFETY: a raw pointer and nullable function pointers, for which every bit
// pattern is a value.
unsafe impl AnyBitPattern for HostCallbackInfo {}

/// The callbacks that the host set for its song, any of them null.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HostCallbacks(pub(super) HostCallbackInfo);

// SAFETY: the host's callbacks and their data, which the host lets the
// component call on its render thread.
unsafe impl Send for HostCallbacks {}
// SAFETY: as for `Send`, the callbacks are only copied and called through.
unsafe impl Sync for HostCallbacks {}

impl HostCallbacks {
    /// The callbacks of a host that has set none.
    pub(super) const NONE: HostCallbacks = HostCallbacks(HostCallbackInfo {
        hostUserData: std::ptr::null_mut(),
        beatAndTempoProc: None,
        musicalTimeLocationProc: None,
        transportStateProc: None,
        transportStateProc2: None,
    });

    /// Calls the host's callbacks for its song at the first frame of the render
    /// under way.
    ///
    /// Each callback gets a place for every value that it can give, though
    /// Apple's headers allow null, because JUCE passes them all, so a host may
    /// never have met a null. A number that a callback leaves unwritten stays
    /// one that the engine drops.
    ///
    /// # Safety
    ///
    /// The calling thread is inside a render that the host called, which is the
    /// only time that a host's callbacks can answer.
    pub(super) unsafe fn transport(&self) -> Transport {
        let HostCallbackInfo {
            hostUserData: data,
            beatAndTempoProc,
            musicalTimeLocationProc,
            transportStateProc,
            transportStateProc2,
        } = self.0;
        let mut transport = Transport::default();

        if let Some(ask) = beatAndTempoProc {
            let (mut beat, mut tempo) = (f64::NAN, f64::NAN);
            // SAFETY: the host's own callback and data, inside its render, with
            // a place for each value.
            if unsafe { ask(data, &mut beat, &mut tempo) } == OK {
                transport.position_beats = Some(beat);
                transport.tempo = Some(tempo);
            }
        }

        if let Some(ask) = musicalTimeLocationProc {
            let (mut to_next_beat, mut numerator, mut denominator) = (0, 0.0, 0);
            let mut bar_start = f64::NAN;
            // SAFETY: as above.
            let status = unsafe {
                ask(
                    data,
                    &mut to_next_beat,
                    &mut numerator,
                    &mut denominator,
                    &mut bar_start,
                )
            };
            if status == OK {
                transport.time_signature = Some(TimeSignature {
                    // A cast from a float saturates, and makes NaN 0.
                    numerator: numerator.round() as u32,
                    denominator,
                });
                transport.bar_start = Some(bar_start);
            }
        }

        let (mut playing, mut recording, mut changed, mut looping) = (0, 0, 0, 0);
        let (mut sample, mut start, mut end) = (f64::NAN, f64::NAN, f64::NAN);
        // The second callback alone says whether the host records.
        let with_recording = transportStateProc2.is_some_and(|ask| {
            // SAFETY: as above.
            let status = unsafe {
                ask(
                    data,
                    &mut playing,
                    &mut recording,
                    &mut changed,
                    &mut sample,
                    &mut looping,
                    &mut start,
                    &mut end,
                )
            };
            status == OK
        });
        let answered = with_recording
            || transportStateProc.is_some_and(|ask| {
                // The newer callback may have written some of its answer
                // before it refused.
                (playing, looping) = (0, 0);
                (sample, start, end) = (f64::NAN, f64::NAN, f64::NAN);
                // SAFETY: as above.
                let status = unsafe {
                    ask(
                        data,
                        &mut playing,
                        &mut changed,
                        &mut sample,
                        &mut looping,
                        &mut start,
                        &mut end,
                    )
                };
                status == OK
            });
        if answered {
            transport.playing = Some(playing != 0);
            transport.recording = with_recording.then_some(recording != 0);
            transport.looping = Some(looping != 0);
            // In range, a cast to an integer is exact once rounded.
            transport.position_samples = sample.is_finite().then(|| sample.round() as i64);
            transport.loop_points = Some(LoopPoints { start, end });
        }
        transport
    }
}
