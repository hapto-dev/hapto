//! The audio a voice renders into, with its note's place between the
//! speakers.

use std::f32::consts::FRAC_PI_4;
use std::fmt;

use hapto_audio::layout::{Layout, MAX_CHANNELS, StereoOut};
use hapto_audio::{AddSample, Audio};

use crate::values::Centred;

/// The audio that a [`Voice`](super::Voice) renders into, with a gain for
/// each channel from its note's [`pan`](super::Expression::pan).
///
/// It is the span's audio in the processor's layout, other voices included.
/// Each of its [frames](Self::frames_mut) adds a mono voice's sample at those
/// gains, so the voice needs no code to place it. Its layout defaults as
/// [`Voice`](super::Voice)'s does.
///
/// The pan law keeps a note's power wherever it is panned, so a note keeps
/// its loudness as a player or a part moves it across the field:
///
/// - The note's place is an angle, from zero hard left to a quarter turn
///   hard right. The left channel's gain is its cosine and the right's its
///   sine, so their squares always sum to 1.
/// - At the centre both sides are at 0.71 (-3 dB), the power of one side at
///   full level. Hard left or right the far side is at exactly 0, and the
///   near side is at 1 to within a sine's rounding.
/// - A mono layout, and every channel past the first two, which no pan
///   reaches, plays at full level.
/// - The gains are worked out once for each span.
///
/// A voice that places itself, such as one that plays a stereo recording,
/// writes [`audio_mut`](Self::audio_mut) instead.
///
/// Open: a pan change steps the gains at its message, which can click on a
/// note that is sounding. MIDI's recommended practice for pan (RP-036), whose
/// curve the gains follow, asks that such a note move without one.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::StereoOut;
/// use hapto_midi::{Centred, VoiceAudio};
///
/// // A voice at the centre, at -3 dB on each side.
/// let mut buffer = AudioBuf::<StereoOut>::new(2);
/// let mut out = VoiceAudio::new(buffer.audio(), Centred::CENTRE);
/// for frame in out.frames_mut() {
///     frame.add(1.0);
/// }
/// for side in buffer.channels() {
///     assert!((side[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
/// }
/// ```
#[derive(Debug)]
pub struct VoiceAudio<'a, L: Layout = StereoOut> {
    audio: Audio<'a, L>,
    gains: [f32; MAX_CHANNELS],
}

impl<'a, L: Layout> VoiceAudio<'a, L> {
    /// Returns `audio` for a voice at `pan` to render into, as
    /// [`Poly`](super::Poly) gives each voice or a voice's own test makes it.
    pub fn new(audio: Audio<'a, L>, pan: Centred) -> Self {
        let mut gains = [1.0; MAX_CHANNELS];
        if audio.channels().into_iter().count() >= 2
            && let [left, right, ..] = &mut gains
        {
            // The cosine of the angle is the sine of what is left of the
            // quarter turn, so both sides are sines. The far side at an end
            // is the sine of zero, which is exactly 0. Every other gain is
            // right to within a sine's rounding, which Rust leaves open.
            let pan = pan.get();
            *left = ((1.0 - pan) * FRAC_PI_4).sin();
            *right = ((1.0 + pan) * FRAC_PI_4).sin();
        }
        VoiceAudio { audio, gains }
    }

    /// Returns the span's length in frames.
    pub fn frames(&self) -> usize {
        self.audio.frames()
    }

    /// Returns the frames, each of which adds a mono voice's sample at the
    /// note's place.
    pub fn frames_mut(&mut self) -> impl ExactSizeIterator<Item = VoiceFrame<'_, L>> {
        let gains = &self.gains;
        self.audio
            .frames_mut()
            .map(move |frame| VoiceFrame { frame, gains })
    }

    /// Returns each channel's gain, in order, from the note's pan.
    pub fn gains(&self) -> &[f32] {
        let count = self.audio.channels().into_iter().count();
        self.gains.get(..count).unwrap_or_default()
    }

    /// Returns the audio itself, without the note's gains, for a voice that
    /// places itself.
    ///
    /// The audio holds the voices rendered before this one, so a voice adds
    /// its samples and never assigns them.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::AudioBuf;
    /// use hapto_audio::layout::StereoOut;
    /// use hapto_midi::{Centred, VoiceAudio};
    ///
    /// // A stereo voice, wide whatever the pan.
    /// let mut buffer = AudioBuf::<StereoOut>::new(1);
    /// let mut out = VoiceAudio::new(buffer.audio(), Centred::new(-1.0));
    /// for [left, right] in out.audio_mut().frames_mut() {
    ///     *left += 0.25;
    ///     *right -= 0.25;
    /// }
    /// assert_eq!(buffer.channels(), [[0.25], [-0.25]]);
    /// ```
    pub fn audio_mut(&mut self) -> &mut Audio<'a, L> {
        &mut self.audio
    }
}

/// One frame of a [`VoiceAudio`], which adds a mono voice's sample at its
/// note's place.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::StereoOut;
/// use hapto_midi::{Centred, VoiceAudio};
///
/// // Two voices, one hard left and one hard right, add into the same frames.
/// let mut buffer = AudioBuf::<StereoOut>::new(2);
/// for pan in [-1.0, 1.0] {
///     let mut out = VoiceAudio::new(buffer.audio(), Centred::new(pan));
///     for frame in out.frames_mut() {
///         frame.add(0.5);
///     }
/// }
/// for side in buffer.channels() {
///     assert!(side.iter().all(|sample| (sample - 0.5).abs() < 1e-6));
/// }
/// ```
pub struct VoiceFrame<'a, L: Layout = StereoOut> {
    frame: L::Frame<'a>,
    gains: &'a [f32; MAX_CHANNELS],
}

impl<'a, L: Layout> VoiceFrame<'a, L> {
    /// Adds `sample` into each channel at its gain, which places a mono voice.
    pub fn add(self, sample: f32) {
        self.frame.add_scaled(sample, self.gains);
    }
}

impl<L: Layout> fmt::Debug for VoiceFrame<'_, L> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceFrame")
            .field("gains", self.gains)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_1_SQRT_2;

    use hapto_audio::AudioBuf;
    use hapto_audio::layout::{Bus, Mono, StereoOut};

    use super::VoiceAudio;
    use crate::Centred;

    fn gains_at(pan: f32) -> [f32; 2] {
        let mut buffer = AudioBuf::<StereoOut>::new(1);
        VoiceAudio::new(buffer.audio(), Centred::new(pan))
            .gains()
            .try_into()
            .expect("two channels")
    }

    /// Whether `gain` is `want` to within a sine's rounding. Rust leaves that
    /// rounding open, and Miri varies it from one call to the next.
    fn near(gain: f32, want: f32) -> bool {
        (gain - want).abs() < 1e-5
    }

    #[test]
    fn a_note_has_the_same_power_wherever_it_is_panned() {
        for pan in [-1.0, -0.6, -0.25, 0.0, 0.3, 0.75, 1.0] {
            let [left, right] = gains_at(pan);
            let power = left * left + right * right;
            assert!(near(power, 1.0), "at {pan}: {power}");
        }
    }

    #[test]
    fn a_note_panned_hard_is_silent_on_the_far_side() {
        let [left, right] = gains_at(-1.0);
        assert!(near(left, 1.0), "hard left: {left}");
        assert_eq!(right, 0.0);
        let [left, right] = gains_at(1.0);
        assert_eq!(left, 0.0);
        assert!(near(right, 1.0), "hard right: {right}");
    }

    #[test]
    fn the_gains_are_the_cosine_and_the_sine_of_the_note_s_place() {
        let [left, right] = gains_at(0.0);
        assert!(near(left, FRAC_1_SQRT_2), "the centre: {left}");
        assert!(near(right, FRAC_1_SQRT_2), "the centre: {right}");
        // A quarter of the way across, an eighth of a half turn.
        let [left, right] = gains_at(-0.5);
        assert!(near(left, 0.923_879_5), "its cosine: {left}");
        assert!(near(right, 0.382_683_43), "its sine: {right}");
    }

    #[test]
    fn mono_and_the_channels_past_two_play_at_full_level() {
        let mut mono = AudioBuf::<Mono>::new(1);
        assert_eq!(
            VoiceAudio::new(mono.audio(), Centred::new(1.0)).gains(),
            [1.0]
        );
        let mut quad = AudioBuf::<Bus<0, 4>>::new(1);
        let out = VoiceAudio::new(quad.audio(), Centred::new(1.0));
        let gains = out.gains();
        assert_eq!(gains.first(), Some(&0.0));
        assert!(gains.get(1).is_some_and(|&right| near(right, 1.0)));
        assert_eq!(gains.get(2..), Some(&[1.0, 1.0][..]));
    }

    #[test]
    fn any_layout_places_a_voice_as_a_typed_one_does() {
        let mut typed = AudioBuf::<StereoOut>::new(2);
        for frame in VoiceAudio::new(typed.audio(), Centred::new(-0.5)).frames_mut() {
            frame.add(1.0);
        }
        let mut any = AudioBuf::stereo(2);
        for frame in VoiceAudio::new(any.audio(), Centred::new(-0.5)).frames_mut() {
            frame.add(1.0);
        }
        let [left, right] = typed.channels();
        assert_eq!(any.channels().count(), 2);
        for (any, typed) in any.channels().zip([left, right]) {
            assert_eq!(any.len(), typed.len());
            for (any, typed) in any.iter().zip(typed) {
                assert!(near(*any, *typed), "{any} for {typed}");
            }
        }
        assert!(left[0] > right[0], "left of centre");
    }
}
