//! Voices for the notes that a tracker follows.

use std::marker::PhantomData;

use hapto_audio::layout::{Layout, StereoOut};
use hapto_audio::{Audio, Status};

use super::Voice;
use super::audio::VoiceAudio;
use super::tracker::{NoteEvent, NoteTracker};
#[cfg(test)]
use super::tuning::Tuning;
use crate::message::{Message, NoteOn};
use crate::{Midi, Spans};

/// A fixed number of voices that play notes.
///
/// It follows its notes with a [`NoteTracker`] that has a place for each
/// voice, whose docs list the rules for the keys, the pedals, the per-note
/// controllers, the resets and which note a new one replaces. The voice for a
/// note's place plays it:
///
/// - It starts when its note does, without a release if it was playing
///   another.
/// - It is released when nothing holds its note.
/// - It is idle again once it's done, and at once after All Sound Off.
///
/// MPE is off unless the plugin turns it on with
/// [`with_mpe`](Self::with_mpe).
///
/// Its layout is the [`Voice`]'s, [`StereoOut`] unless the voice names one,
/// so a stereo instrument's voices are a `Poly<Sine>`.
///
/// [`play`](Self::play) plays a whole block. Inside a loop over [`Spans`],
/// [`handle`](Self::handle) takes a span's messages and
/// [`render`](Self::render) its audio, so a plugin can process the voices'
/// sound or route messages between several `Poly`s.
///
/// A processor's reset calls [`reset`](Self::reset), so that what sounded
/// when a host stopped processing doesn't sound on when it starts again. A
/// `Poly` made in a plugin's activation, as most are, starts again at each
/// one with nothing that MIDI set before, as `Plugin::activate` in
/// `hapto-host` says.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::StereoOut;
/// use hapto_midi::{Expression, Key, Message, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
///
/// /// A sine at the note's pitch, cut off at its release.
/// #[derive(Default)]
/// struct Sine {
///     phase: f32,
///     on: bool,
/// }
///
/// impl Voice for Sine {
///     fn start(&mut self, _: &NoteOn) {
///         (self.phase, self.on) = (0.0, true);
///     }
///
///     fn release(&mut self, _: &NoteOff) {
///         self.on = false;
///     }
///
///     fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_>) {
///         if !self.on {
///             return;
///         }
///         let step = expression.pitch.hz() / 48_000.0;
///         for frame in out.frames_mut() {
///             frame.add(0.1 * (self.phase * std::f32::consts::TAU).sin());
///             self.phase = (self.phase + step).fract();
///         }
///     }
///
///     fn is_done(&self) -> bool {
///         !self.on
///     }
/// }
///
/// let mut voices: Poly<Sine> = Poly::new(8, Sine::default);
/// voices.handle(&Message::NoteOn(NoteOn::new(Key::A4, 1.0)));
/// let mut buffer = AudioBuf::<StereoOut>::new(64);
/// voices.render(&mut buffer.audio());
/// assert!(buffer.audio().peak() > 0.0);
/// assert_eq!(voices.notes().count(), 1);
/// ```
#[derive(Debug)]
pub struct Poly<V, L = StereoOut> {
    /// A voice for each of the tracker's places.
    voices: Box<[V]>,
    tracker: NoteTracker,
    layout: PhantomData<fn() -> L>,
}

impl<V, L> Poly<V, L> {
    /// Returns `count` idle voices, each made by `voice`.
    ///
    /// Thread: any but audio. It allocates.
    pub fn new(count: usize, mut voice: impl FnMut() -> V) -> Self {
        Poly {
            voices: (0..count).map(|_| voice()).collect(),
            tracker: NoteTracker::new(count),
            layout: PhantomData,
        }
    }

    /// Returns the same voices, playing in `tuning`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_tuning(mut self, tuning: Tuning) -> Self {
        self.tracker = self.tracker.with_tuning(tuning);
        self
    }

    /// Returns the same voices, playing MPE by the rules of
    /// [`NoteTracker::with_mpe`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::AudioBuf;
    /// use hapto_audio::layout::Mono;
    /// use hapto_midi::{Centred, Channel, Expression, Group, Key, Message, NoteOff, NoteOn};
    /// use hapto_midi::{Poly, Voice, VoiceAudio};
    ///
    /// #[derive(Default)]
    /// struct Heard {
    ///     pitch: f32,
    /// }
    ///
    /// impl Voice<Mono> for Heard {
    ///     fn start(&mut self, _: &NoteOn) {}
    ///     fn release(&mut self, _: &NoteOff) {}
    ///     fn render(&mut self, expression: &Expression<'_>, _: &mut VoiceAudio<'_, Mono>) {
    ///         self.pitch = expression.pitch.semitones();
    ///     }
    ///     fn is_done(&self) -> bool {
    ///         false
    ///     }
    /// }
    ///
    /// let mut voices: Poly<Heard, Mono> = Poly::new(15, Heard::default).with_mpe();
    /// let bend = |channel, value| Message::Bend {
    ///     group: Group::FIRST,
    ///     channel: Channel::number(channel),
    ///     value: Centred::new(value),
    /// };
    /// // A note on member channel 2, bent up a quarter of its 48 semitones,
    /// // and the master bent down half of its 2.
    /// let middle_c = Key::C4;
    /// let mut note = NoteOn::new(middle_c, 1.0);
    /// note.channel = Channel::number(2);
    /// voices.handle(&Message::NoteOn(note));
    /// voices.handle(&bend(2, 0.25));
    /// voices.handle(&bend(1, -0.5));
    /// voices.render(&mut AudioBuf::<Mono>::new(1).audio());
    /// let pitch = voices.voices_mut().map(|voice| voice.pitch).fold(0.0, f32::max);
    /// assert_eq!(pitch, 60.0 + 12.0 - 1.0);
    /// ```
    #[must_use]
    pub fn with_mpe(mut self) -> Self {
        self.tracker = self.tracker.with_mpe();
        self
    }

    /// Returns every voice, idle or not, in order, to set a parameter's
    /// value on each.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::layout::Mono;
    /// use hapto_midi::{Expression, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
    ///
    /// #[derive(Default)]
    /// struct Pluck {
    ///     decay: f32,
    /// }
    /// # impl Voice<Mono> for Pluck {
    /// #     fn start(&mut self, _: &NoteOn) {}
    /// #     fn release(&mut self, _: &NoteOff) {}
    /// #     fn render(&mut self, _: &Expression<'_>, _: &mut VoiceAudio<'_, Mono>) {}
    /// #     fn is_done(&self) -> bool { true }
    /// # }
    ///
    /// let mut voices: Poly<Pluck, Mono> = Poly::new(4, Pluck::default);
    /// // Every voice takes the decay parameter's new value.
    /// voices.voices_mut().for_each(|voice| voice.decay = 0.5);
    /// ```
    pub fn voices_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.voices.iter_mut()
    }

    /// Returns the note-on of each sounding note, in no particular order.
    ///
    /// A note sounds on through its release, so [`tracker`](Self::tracker)
    /// tells which of them are still held.
    pub fn notes(&self) -> impl Iterator<Item = &NoteOn> {
        self.tracker.notes().map(|note| note.on)
    }

    /// Returns the tracker that follows the voices' notes, to read which of
    /// them are held and which keys are down, such as to light a page's
    /// keyboard.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::layout::Mono;
    /// use hapto_midi::{Expression, Key, Message, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
    ///
    /// /// A voice that rings on after its note is released.
    /// struct Bell;
    ///
    /// impl Voice<Mono> for Bell {
    ///     fn start(&mut self, _: &NoteOn) {}
    ///     fn release(&mut self, _: &NoteOff) {}
    ///     fn render(&mut self, _: &Expression<'_>, _: &mut VoiceAudio<'_, Mono>) {}
    ///     fn is_done(&self) -> bool {
    ///         false
    ///     }
    /// }
    ///
    /// let mut voices: Poly<Bell, Mono> = Poly::new(4, || Bell);
    /// let note = NoteOn::new(Key::A4, 1.0);
    /// // The keys to light are the ones that are down.
    /// let is_lit = |voices: &Poly<Bell, Mono>| {
    ///     let mut notes = voices.tracker().notes();
    ///     notes.any(|note| note.is_key_down() && note.on.key == Key::A4)
    /// };
    /// voices.handle(&Message::NoteOn(note));
    /// assert!(is_lit(&voices));
    /// voices.handle(&Message::NoteOff(note.off(0.5)));
    /// // The bell still sounds, and its key is up.
    /// assert_eq!(voices.notes().count(), 1);
    /// assert!(!is_lit(&voices));
    /// ```
    pub fn tracker(&self) -> &NoteTracker {
        &self.tracker
    }

    /// Returns whether no voice sounds.
    pub fn is_silent(&self) -> bool {
        self.tracker.notes().next().is_none()
    }

    /// Frees every voice at once, with no release, and lets go of what a
    /// performance leaves held or bent, for a processor's reset after a host
    /// stops processing.
    ///
    /// [`NoteTracker::reset`] says what it clears and what it keeps.
    ///
    /// Thread: audio. It allocates nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::AudioBuf;
    /// use hapto_audio::layout::Mono;
    /// use hapto_midi::{Expression, Key, Message, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
    ///
    /// /// A voice that sounds until its note is released.
    /// #[derive(Default)]
    /// struct Hum {
    ///     held: bool,
    /// }
    ///
    /// impl Voice<Mono> for Hum {
    ///     fn start(&mut self, _: &NoteOn) {
    ///         self.held = true;
    ///     }
    ///     fn release(&mut self, _: &NoteOff) {
    ///         self.held = false;
    ///     }
    ///     fn render(&mut self, _: &Expression<'_>, out: &mut VoiceAudio<'_, Mono>) {
    ///         out.frames_mut().for_each(|frame| frame.add(0.1));
    ///     }
    ///     fn is_done(&self) -> bool {
    ///         !self.held
    ///     }
    /// }
    ///
    /// let mut voices: Poly<Hum, Mono> = Poly::new(4, Hum::default);
    /// voices.handle(&Message::NoteOn(NoteOn::new(Key::A4, 1.0)));
    /// // The host stops processing with the key still down.
    /// voices.reset();
    /// let mut buffer = AudioBuf::<Mono>::new(16);
    /// voices.render(&mut buffer.audio());
    /// assert_eq!(buffer.audio().peak(), 0.0);
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn reset(&mut self) {
        self.tracker.reset();
    }
}

impl<V: Voice<L>, L: Layout> Poly<V, L> {
    /// Plays a block's `audio` and `midi` by splitting the audio at each
    /// message, acting on each, and rendering the voices between into it.
    ///
    /// A processor passes its block's audio and MIDI and keeps the block's
    /// `midi_out` to send with. It returns [`Status::Sleep`] once no voice
    /// sounds. It reads only the MIDI that falls on the audio it is given:
    ///
    /// - Audio of no frames gets none of its MIDI read. The engine never
    ///   hands a processor such a block, so this concerns a plugin that cuts
    ///   its own pieces.
    /// - A message at a frame past the audio's end is never read.
    ///
    /// Open: it doesn't read [`Midi::dropped`], so a note-off among the
    /// messages that a block lost leaves its note sounding until All Notes
    /// Off, All Sound Off, a [`reset`](Self::reset) or another note taking
    /// its voice ends it.
    ///
    /// Thread: audio. It allocates nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::layout::StereoOut;
    /// use hapto_midi::{Expression, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
    /// # use hapto_audio::{Audio, Status};
    /// # use hapto_midi::Midi;
    ///
    /// /// The plugin's audio-thread half.
    /// struct Synth {
    ///     voices: Poly<Click>,
    /// }
    ///
    /// impl Synth {
    ///     // In `Processor::process`, the call is
    ///     // `self.voices.play(block.audio, block.midi)`.
    ///     fn process(&mut self, audio: Audio<'_, StereoOut>, midi: Midi<'_>) -> Status {
    ///         self.voices.play(audio, midi)
    ///     }
    /// }
    /// # struct Click;
    /// # impl Voice for Click {
    /// #     fn start(&mut self, _: &NoteOn) {}
    /// #     fn release(&mut self, _: &NoteOff) {}
    /// #     fn render(&mut self, _: &Expression<'_>, _: &mut VoiceAudio<'_>) {}
    /// #     fn is_done(&self) -> bool { true }
    /// # }
    /// # let mut buffer = hapto_audio::AudioBuf::<StereoOut>::new(8);
    /// # let mut synth = Synth { voices: Poly::new(1, || Click) };
    /// # assert_eq!(synth.process(buffer.audio(), Midi::default()), Status::Sleep);
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn play(&mut self, audio: Audio<'_, L>, midi: Midi<'_>) -> Status {
        for mut span in Spans::new(audio, midi) {
            for message in span.midi.messages() {
                self.handle(&message);
            }
            self.render(&mut span.audio);
        }
        if self.is_silent() {
            Status::Sleep
        } else {
            Status::Continue
        }
    }

    /// Acts on a message that starts, releases or takes a voice, or changes
    /// what voices read from their [`Expression`](super::Expression), and
    /// ignores others.
    ///
    /// Thread: audio. It allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn handle(&mut self, message: &Message<'_>) {
        let voices = &mut self.voices;
        self.tracker.handle(message, |event| match event {
            NoteEvent::Start { note } => {
                if let Some(voice) = voices.get_mut(note.id.index()) {
                    voice.start(note.on);
                }
            }
            NoteEvent::Release { note, off } => {
                if let Some(voice) = voices.get_mut(note.id.index()) {
                    voice.release(&off);
                }
            }
            // A pedal holds the note, or the tracker drops it, which frees
            // its voice.
            NoteEvent::KeyUp { .. } | NoteEvent::Cut { .. } => {}
        });
    }

    /// Adds every sounding voice's next `out.frames()` frames into `out`,
    /// and frees the voices that are done.
    ///
    /// Thread: audio. It allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn render(&mut self, out: &mut Audio<'_, L>) {
        let voices = &mut self.voices;
        self.tracker.retain(|note| {
            let Some(voice) = voices.get_mut(note.id.index()) else {
                return false;
            };
            let expression = note.expression();
            let mut audio = VoiceAudio::new(out.reborrow(), expression.pan);
            voice.render(&expression, &mut audio);
            !voice.is_done()
        });
    }
}

#[cfg(test)]
mod tests {
    use hapto_audio::layout::Mono;
    use hapto_audio::{AudioBuf, Status};

    use super::Poly;
    use crate::{Expression, Key, Message, Midi, NoteOff, NoteOn, Voice, VoiceAudio};

    /// A voice that rings on after its note is released.
    struct Bell;

    impl Voice<Mono> for Bell {
        fn start(&mut self, _: &NoteOn) {}
        fn release(&mut self, _: &NoteOff) {}
        fn render(&mut self, _: &Expression<'_>, _: &mut VoiceAudio<'_, Mono>) {}
        fn is_done(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_voice_that_rings_on_after_its_release_keeps_the_plugin_awake() {
        let mut voices: Poly<Bell, Mono> = Poly::new(2, || Bell);
        let mut buffer = AudioBuf::<Mono>::new(8);
        let mut play = |voices: &mut Poly<_, _>| voices.play(buffer.audio(), Midi::default());
        assert_eq!(play(&mut voices), Status::Sleep);
        let note = NoteOn::new(Key::A4, 1.0);
        voices.handle(&Message::NoteOn(note));
        voices.handle(&Message::NoteOff(note.off(0.5)));
        assert_eq!(play(&mut voices), Status::Continue);
    }
}
