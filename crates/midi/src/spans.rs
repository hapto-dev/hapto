//! Audio cut into spans: the stretches between its MIDI messages, in which
//! nothing arrives.

use hapto_audio::Audio;
use hapto_audio::layout::Layout;

use crate::Midi;

/// Part of a block in which nothing arrives but at its first frame: its
/// audio, and the messages that arrive as it starts.
///
/// A span has a block's shape, so it goes to any function written for a
/// block's audio.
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
///     // The block's frame it starts at, and its own frames.
///     let level = span.start as f32;
///     span.audio.add_to_all(std::iter::repeat(level));
/// }
/// assert_eq!(buffer.channels()[0], [0.0, 0.0, 0.0, 0.0, 4.0, 4.0]);
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct Span<'a, L: Layout> {
    /// The block's frame the span starts at: for sending MIDI at the
    /// block's frames from inside it.
    pub start: usize,
    /// The span's frames, in every channel.
    pub audio: Audio<'a, L>,
    /// The span's MIDI. Its messages are all at its first frame, in the
    /// order they came, so [`Midi::messages`] reads them. Its packets are
    /// those at each of its frames, numbered from the span's start as its
    /// messages are, so MIDI thru sends the block's MIDI instead, as
    /// [`MidiOut::thru`](crate::MidiOut::thru) says.
    pub midi: Midi<'a>,
}

/// A block's spans, in time order, disjoint, covering it once: a new one at
/// each frame a message arrives at, so a plugin acts on each message, then
/// renders until the next. None is empty. A block's `spans` makes them. What
/// cuts a span:
///
/// - A note's or a channel's message, a SysEx, and a transport message once
///   Hapto decodes one, since each can change what the plugin renders.
/// - Not a packet that no message stands for, such as the timing clock,
///   which comes up to 120 times a second and changes nothing that sounds.
///   It is in the packets of the span whose frames hold it.
///
/// A plugin that never asks for spans keeps its block whole, so a convolver
/// or an FFT is never cut short.
///
/// Open: a parameter marked sample-accurate, to split at its automation
/// too, is to come, and so is a cap on a span's length for an effect whose
/// modulation must move at least that often.
///
/// Open: no call sends a span's packets on at the block's frames, which
/// would make MIDI thru from inside a span right by itself.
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
/// // A gate the pedal opens: each span plays at the pedal's state as it
/// // starts.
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
    /// The frames not yet handed out; `None` once all are.
    rest: Option<Audio<'a, L>>,
    midi: Midi<'a>,
    /// The block's frame `rest` starts at.
    at: usize,
}

impl<'a, L: Layout> Spans<'a, L> {
    /// The spans of `audio` with `midi`, a block's or a part of one. A plugin
    /// that sends MIDI as it plays its spans calls this with its block's audio
    /// and MIDI, and keeps the block's `midi_out`.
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
        // At least a frame, since each bound is: `next` counts this span's
        // first frame, and the rest is never empty. So every span moves on.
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
