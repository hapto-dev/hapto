//! Audio cut into spans, the stretches between its MIDI messages.

use hapto_audio::Audio;
use hapto_audio::layout::Layout;

use crate::Midi;

/// Part of a block in which messages arrive only at its first frame.
///
/// A span's fields match a block's, so any function written for a block's
/// audio also takes a span's.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::Mono;
/// use hapto_midi::{MidiList, Spans};
/// use hapto_ump::{Event, EventList};
///
/// // A note-on at frame 4 of a block of 6.
/// let mut packets = EventList::with_capacity(1);
/// packets.push(Event::new(4, [0x4090_3C00, 0xFFFF_0000, 0, 0]));
/// let mut list = MidiList::new();
/// list.read(&packets, 6);
/// let mut buffer = AudioBuf::<Mono>::new(6);
/// for mut span in Spans::new(buffer.audio(), list.midi()) {
///     // The span's start, in the block's frames, and its own audio.
///     let level = span.start as f32;
///     span.audio.add_to_all(std::iter::repeat(level));
/// }
/// assert_eq!(buffer.channels()[0], [0.0, 0.0, 0.0, 0.0, 4.0, 4.0]);
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct Span<'a, L: Layout> {
    /// The block's frame that the span starts at, for sending MIDI at the
    /// block's frames from inside it.
    pub start: usize,
    /// The span's frames, in every channel.
    pub audio: Audio<'a, L>,
    /// The span's MIDI. Its messages are all at its first frame, in the order
    /// they came, so [`Midi::messages`] reads them. Its packets are those at
    /// each of its frames, numbered from the span's start as its messages
    /// are, so MIDI thru sends the block's MIDI instead, as
    /// [`MidiOut::thru`](crate::MidiOut::thru) says.
    pub midi: Midi<'a>,
}

/// A block's spans in time order, which cover each frame once.
///
/// A new span starts at each frame where a message arrives, so a plugin acts
/// on each message and then renders until the next. None is empty, and a
/// block's `spans` method makes them. What cuts a span:
///
/// - A note's or a channel's message, a SysEx, and a transport message once
///   Hapto decodes one, since each can change what the plugin renders.
/// - Not a packet that no message stands for, such as the timing clock,
///   which comes up to 120 times a second and changes nothing that sounds.
///   It is in the packets of the span whose frames hold it.
///
/// A plugin that never cuts its block into spans keeps it whole, so a
/// convolver or an FFT is never cut short.
///
/// Open: marking a parameter sample-accurate, so spans also split at its
/// automation, is to come, and so is a cap on a span's length for an effect
/// whose modulation must move at least that often.
///
/// Open: no call sends a span's packets on at the block's frames, which would
/// make MIDI thru from inside a span right by itself.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::Mono;
/// use hapto_midi::controller::SUSTAIN;
/// use hapto_midi::{MidiList, Spans};
/// use hapto_ump::{Event, EventList};
///
/// // The sustain pedal down at frame 4, in a block of 8.
/// let mut packets = EventList::with_capacity(1);
/// packets.push(Event::new(4, [0x40B0_4000, u32::MAX, 0, 0]));
/// let mut list = MidiList::new();
/// list.read(&packets, 8);
/// let mut buffer = AudioBuf::<Mono>::new(8);
/// buffer.audio().add_to_all(std::iter::repeat(1.0));
///
/// // A gate that the pedal opens, so each span plays with the pedal's
/// // state at its start.
/// let mut down = false;
/// for mut span in Spans::new(buffer.audio(), list.midi()) {
///     for message in span.midi.messages() {
///         if let Some(pedal) = SUSTAIN.read(&message) {
///             down = pedal.is_down();
///         }
///     }
///     if !down {
///         span.audio.clear();
///     }
/// }
/// assert_eq!(buffer.channels()[0], [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
/// ```
#[derive(Debug)]
pub struct Spans<'a, L: Layout> {
    /// The frames not yet handed out, or `None` once all are.
    rest: Option<Audio<'a, L>>,
    midi: Midi<'a>,
    /// The block's frame that `rest` starts at.
    at: usize,
}

impl<'a, L: Layout> Spans<'a, L> {
    /// Returns the spans of `audio` with `midi`, a block's or part of one.
    ///
    /// A plugin that sends MIDI as it plays its spans calls this with the
    /// block's audio and MIDI, and keeps the block's `midi_out`.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_audio::AudioBuf;
    /// use hapto_audio::layout::Mono;
    /// use hapto_midi::{MidiList, Spans};
    /// use hapto_ump::{Event, EventList};
    ///
    /// // Messages at frames 2 and 5 of a block of 8.
    /// let mut packets = EventList::with_capacity(2);
    /// packets.push(Event::new(2, [0x40B0_0700, u32::MAX, 0, 0]));
    /// packets.push(Event::new(5, [0x40B0_0700, 0, 0, 0]));
    /// let mut list = MidiList::new();
    /// list.read(&packets, 8);
    /// let mut buffer = AudioBuf::<Mono>::new(8);
    /// let lengths: Vec<usize> = Spans::new(buffer.audio(), list.midi())
    ///     .map(|span| span.audio.frames())
    ///     .collect();
    /// assert_eq!(lengths, [2, 3, 3]);
    /// ```
    pub fn new(audio: Audio<'a, L>, midi: Midi<'a>) -> Self {
        Spans {
            rest: (audio.frames() > 0).then_some(audio),
            midi,
            at: 0,
        }
    }
}

impl<'a, L: Layout> Iterator for Spans<'a, L> {
    type Item = Span<'a, L>;

    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    fn next(&mut self) -> Option<Span<'a, L>> {
        let rest = self.rest.take()?;
        let left = rest.frames();
        // The next message after this span's first frame ends it.
        let next = self
            .midi
            .between(self.at.saturating_add(1), usize::MAX)
            .first_frame()
            .map_or(left, |frame| frame.saturating_add(1));
        // Both bounds are at least 1, as `next` counts this span's first
        // frame and `rest` is never empty, so each span moves `at` forward.
        let length = next.min(left);
        let (audio, later) = rest.split_at(length);
        let start = self.at;
        // Its messages are all at its first frame, since the next one ends
        // it, and its packets are those at each of its frames.
        let midi = self.midi.between(start, start.saturating_add(length));
        self.at = start.saturating_add(length);
        self.rest = (later.frames() > 0).then_some(later);
        Some(Span { start, audio, midi })
    }
}
