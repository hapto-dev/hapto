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
/// - The note's place is an angle, from none hard left to a quarter turn
///   hard right. The left channel's gain is its cosine and the right's its
///   sine, so their squares always sum to 1.
/// - At the centre both sides are at 0.71 (-3 dB), the power of one side at
///   full level, and hard left or right one side is at 1 and the other at 0.
/// - A mono layout, and every channel past the first two, which no pan
///   reaches, plays at full level.
/// - The gains are worked out once for each span, so a pan change steps at
///   its message rather than gliding.
///
/// A voice that places itself, such as one that plays a stereo recording,
/// writes [`audio_mut`](Self::audio_mut) instead.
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
/// let [left, right] = buffer.channels();
/// assert_eq!(left, right);
/// assert!((left[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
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
            // quarter turn, so both sides are sines: exactly 0 and 1 at the
            // ends, and the same at the centre.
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
    ///     (*left, *right) = (0.25, -0.25);
    /// }
    /// assert_eq!(buffer.channels(), [[0.25], [-0.25]]);
    /// ```
    pub fn audio_mut(&mut self) -> &mut Audio<'a, L> {
        &mut self.audio
    }
}

/// One frame of a [`VoiceAudio`], which adds a mono voice's sample at its
/// note's place or returns the layout's own frame.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::StereoOut;
/// use hapto_midi::{Centred, VoiceAudio};
///
/// let mut buffer = AudioBuf::<StereoOut>::new(2);
/// {
///     let mut out = VoiceAudio::new(buffer.audio(), Centred::new(1.0));
///     let mut frames = out.frames_mut();
///     // The first frame placed hard right, and the second written as it is.
///     frames.next().expect("two frames").add(1.0);
///     let [left, right] = frames.next().expect("two frames").into_frame();
///     (*left, *right) = (0.5, 0.5);
/// }
/// assert_eq!(buffer.channels(), [[0.0, 0.5], [1.0, 0.5]]);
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

    /// Returns the layout's own frame without the note's gains, such as
    /// `[left, right]` in a stereo bus.
    pub fn into_frame(self) -> L::Frame<'a> {
        self.frame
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
    use hapto_audio::AudioBuf;
    use hapto_audio::layout::{Bus, Mono, StereoOut};

    use super::VoiceAudio;
    use crate::Centred;

    fn gains_at(pan: f32) -> Vec<f32> {
        let mut buffer = AudioBuf::<StereoOut>::new(1);
        VoiceAudio::new(buffer.audio(), Centred::new(pan))
            .gains()
            .to_vec()
    }

    #[test]
    fn a_note_has_the_same_power_wherever_it_is_panned() {
        assert_eq!(gains_at(-1.0), [1.0, 0.0]);
        assert_eq!(gains_at(1.0), [0.0, 1.0]);
        let [left, right]: [f32; 2] = gains_at(0.0).try_into().expect("two");
        assert_eq!(left, right, "the centre is the same on both sides");
        for pan in [-1.0, -0.6, -0.25, 0.0, 0.3, 0.75, 1.0] {
            let [left, right]: [f32; 2] = gains_at(pan).try_into().expect("two");
            let power = left * left + right * right;
            assert!((power - 1.0).abs() < 1e-6, "at {pan}: {power}");
        }
    }

    #[test]
    fn mono_and_the_channels_past_two_play_at_full_level() {
        let mut mono = AudioBuf::<Mono>::new(1);
        assert_eq!(
            VoiceAudio::new(mono.audio(), Centred::new(1.0)).gains(),
            [1.0]
        );
        let mut quad = AudioBuf::<Bus<0, 4>>::new(1);
        assert_eq!(
            VoiceAudio::new(quad.audio(), Centred::new(1.0)).gains(),
            [0.0, 1.0, 1.0, 1.0]
        );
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
        let any: Vec<&[f32]> = any.channels().collect();
        assert_eq!(any, typed.channels());
        assert!(
            typed.channels()[0][0] > typed.channels()[1][0],
            "left of centre"
        );
    }
}
