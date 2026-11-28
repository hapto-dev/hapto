//! A block cut into spans, the stretches between its MIDI messages.

// A panic in audio-path code ends the host, so these lints reject indexing,
// unwrap, expect, panic and unchecked arithmetic. A provably safe site gives
// its reason in an `#[expect]`.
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

use crate::layout::Layout;
use crate::{Audio, Block, Midi};

/// Part of a block in which messages arrive only at its first frame.
///
/// A span's fields match a block's, so any function written for a block's
/// audio also takes a span's.
///
/// # Examples
///
/// ```
/// use hapto_host::layout::Mono;
/// use hapto_host::midi::MidiList;
/// use hapto_host::{AudioBuf, Event, EventList, Spans};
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
/// on each message and then renders until the next. None is empty, and
/// [`Block::spans`] makes them. What cuts a span:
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
/// use hapto_host::layout::Mono;
/// use hapto_host::midi::{Message, controller};
/// use hapto_host::{Block, Processor, Status};
///
/// /// A gate that the sustain pedal opens, so each span plays with the
/// /// pedal's state at its start.
/// struct Pedal {
///     down: bool,
/// }
///
/// impl Processor for Pedal {
///     type Layout = Mono;
///
///     fn process(&mut self, block: Block<'_, Mono>) -> Status {
///         for mut span in block.spans() {
///             for message in span.midi.messages() {
///                 if let Some(pedal) = controller::SUSTAIN.read(&message) {
///                     self.down = pedal.is_down();
///                 }
///             }
///             if !self.down {
///                 span.audio.clear();
///             }
///         }
///         Status::Continue
///     }
/// }
/// # use hapto_host::{Audio, EventList, MidiOut};
/// # use hapto_host::midi::MidiList;
/// # let mut packets = EventList::with_capacity(1);
/// # packets.push(hapto_host::Event::new(4, [0x40B0_4000, u32::MAX, 0, 0]));
/// # let mut list = MidiList::new();
/// # list.read(&packets, 8);
/// # let (mut samples, mut out) = ([1.0_f32; 8], EventList::with_capacity(0));
/// # let mut channels = [&mut samples[..]];
/// # let block = Block::new(Audio::new(&mut channels, 8), list.midi(), MidiOut::new(&mut out));
/// # Pedal { down: false }.process(block);
/// // Silent until the pedal goes down at frame 4.
/// # assert_eq!(samples, [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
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
    /// A plugin that sends MIDI as it plays its spans takes the block's
    /// fields apart, as the example does, and keeps its `midi_out`.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::layout::Mono;
    /// use hapto_host::{Block, Processor, Spans, Status};
    ///
    /// /// Sends a clock tick at the start of each span.
    /// struct Ticks;
    ///
    /// impl Processor for Ticks {
    ///     type Layout = Mono;
    ///
    ///     fn process(&mut self, block: Block<'_, Mono>) -> Status {
    ///         let Block { audio, midi, mut midi_out, .. } = block;
    ///         for span in Spans::new(audio, midi) {
    ///             midi_out.send_packet(hapto_host::Event::new(span.start as u32, [0x10F8_0000, 0, 0, 0]));
    ///         }
    ///         Status::Continue
    ///     }
    /// }
    /// # use hapto_host::{Audio, EventList, Midi, MidiOut};
    /// # let (mut samples, mut out) = ([0.0_f32; 8], EventList::with_capacity(4));
    /// # let mut channels = [&mut samples[..]];
    /// # let block = Block::new(Audio::new(&mut channels, 8), Midi::default(), MidiOut::new(&mut out));
    /// # Ticks.process(block);
    /// # assert_eq!(out.as_slice().len(), 1, "a block with no MIDI is one span");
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

impl<'a, L: Layout> Block<'a, L> {
    /// Splits the block at each frame where a MIDI message arrives, as
    /// [`Spans`] describes.
    ///
    /// The block's [`midi_out`](Self::midi_out) is dropped, so a plugin that
    /// sends MIDI as it plays its spans calls [`Spans::new`] with the block's
    /// audio and MIDI, as that call's example does.
    pub fn spans(self) -> Spans<'a, L> {
        Spans::new(self.audio, self.midi)
    }
}
