//! A plugin played without a host for its tests, at any block sizes, with
//! MIDI in each form that a host sends and audio through an effect, and
//! rendered into a [`Sound`].

use std::ops::Range;
use std::time::{Duration, Instant};

use hapto_midi::{Key, Message, packets_of};
use hapto_ump::{Attribute, ByteStream, ChannelMessage, ChannelVoice, Origin, scale};

use crate::layout::Width;
use crate::standalone::{Standalone, StandaloneAudio, StandaloneBlock, partly_overlapping};
use crate::{Event, Plugin, Transport, widths};

/// A [`Play`]'s block size, unless [`Play::with_blocks`] sets the sizes.
const BLOCK: usize = 512;

/// The level below which a [`Sound`] is silent: -80 dB.
const SILENT: f32 = 1e-4;

/// How long [`Play::tick_until`] waits, unless [`Play::with_patience`] sets
/// it: long enough that a slow CI runner costs time and never a failure.
const PATIENCE: Duration = Duration::from_secs(10);

/// A plugin played without a host, so that a test can send it MIDI at
/// frames from the play's start, play audio through it, and render it into a
/// [`Sound`].
///
/// It plays the plugin through the engine that every exporter drives, so
/// MIDI 1.0 is upgraded to MIDI 2.0 as a host's is, and the notes it names
/// reach the plugin as VST3's do. Blocks are 512 frames unless
/// [`with_blocks`](Self::with_blocks) sets other sizes, and a plugin's sound
/// should not depend on them.
///
/// It is not a host, and three things it does differ from one:
///
/// - Packets at one frame reach the plugin in the order they were sent. The
///   VST3 exporter hands over a frame's controllers before its notes,
///   whatever their order. So a note-off sent before the sustain pedal goes
///   down at the same frame releases the note here and is held through VST3,
///   and an MPE note takes a bend sent after its note-off at the same frame
///   through VST3 alone. A test of that order plays through
///   `vst3::TestHost`.
/// - It never cuts a block into pieces, because it activates the plugin for
///   its largest block, where a host's block longer than the activation's
///   most frames plays in pieces.
/// - It builds the notes it names by hand, to match what the VST3 exporter
///   makes of a host's, and a test of the example synth holds the two to the
///   same sound.
///
/// Thread: the one that creates it, which is both the plugin's main thread
/// and its audio thread.
///
/// # Panics
///
/// [`render`](Self::render) and [`render_through`](Self::render_through)
/// panic if the plugin panicked in a block, which would have been silent in a
/// host.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/synth.rs")]
/// use hapto_host::play::Play;
///
/// let mut play = Play::<Synth>::new(48_000.0);
/// // A4 at full velocity for a tenth of a second, as MIDI 1.0's bytes.
/// play.midi1(0, &[0x90, 69, 127]);
/// play.midi1(4_800, &[0x80, 69, 0]);
/// let sound = play.render(9_600);
/// // A sine of 1 at the centre peaks at 0.71, -3 dB, on each side.
/// assert!(sound.peak(0..4_800) > 0.7);
/// assert!(sound.is_silent(4_800..9_600));
/// ```
pub struct Play<P: Plugin> {
    // Dropped before `app`, which `Standalone` requires.
    audio: StandaloneAudio<P>,
    app: Standalone<P>,
    sample_rate: f64,
    layout: Width,
    blocks: Vec<usize>,
    /// The index in `blocks` of the next block's size.
    next_block: usize,
    /// The packets not yet played, each at its frame from the play's start,
    /// in the order sent.
    queue: Vec<(usize, Event)>,
    /// The number of frames played.
    played: usize,
    /// The host's song, and the frame of the play that it was set at.
    song: (Transport, usize),
    bytes: ByteStream,
    /// The host's name for the next note.
    next_note: u32,
    /// The longest that [`tick_until`](Self::tick_until) waits.
    patience: Duration,
}

/// A note that [`Play::note_on`] started and named as a host does, so that a
/// test can end, tune or press it by its name.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/synth.rs")]
/// use hapto_host::play::Play;
/// use hapto_midi::Key;
///
/// let mut play = Play::<Synth>::new(48_000.0);
/// let note = play.note_on(0, Key::A4, 1.0);
/// // A4 tuned a semitone up, then pressed halfway, by its name.
/// play.tuning(240, note, 1.0);
/// play.pressure(240, note, 0.5);
/// play.note_off(480, note);
/// assert_eq!(note.key, Key::A4);
/// assert!(play.render(960).is_silent(480..960));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostNote {
    /// The host's name for it.
    pub id: u32,
    /// Its key.
    pub key: Key,
}

impl<P: Plugin> Play<P> {
    /// Returns a play of the plugin, activated at `sample_rate` in the first
    /// layout that it lists, with no MIDI sent yet.
    ///
    /// # Panics
    ///
    /// When the plugin lists no layout or refuses to activate, because the
    /// test can't play it then.
    pub fn new(sample_rate: f64) -> Self {
        let Some(&layout) = widths::<P>().first() else {
            panic!("{} lists no layout to play in", P::INFO.name);
        };
        let app = Standalone::new();
        let audio = app.audio();
        let mut play = Play {
            audio,
            app,
            sample_rate,
            layout,
            blocks: vec![BLOCK],
            next_block: 0,
            queue: Vec::new(),
            played: 0,
            song: (Transport::default(), 0),
            bytes: ByteStream::new(0),
            next_note: 0,
            patience: PATIENCE,
        };
        play.activate();
        play
    }

    /// Returns the play with blocks of `sizes`, taken in turn and repeated,
    /// and the plugin activated again for the largest, to check that its
    /// sound doesn't depend on them.
    ///
    /// # Panics
    ///
    /// When `sizes` is empty or holds a 0, or the plugin refuses to activate
    /// for them.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/synth.rs")]
    /// use hapto_host::play::Play;
    ///
    /// let render = |blocks: &[usize]| {
    ///     let mut play = Play::<Synth>::new(48_000.0).with_blocks(blocks);
    ///     play.midi1(100, &[0x90, 60, 100]);
    ///     play.midi1(2_000, &[0x80, 60, 0]);
    ///     play.render(4_000)
    /// };
    /// assert_eq!(render(&[1, 999, 13, 64]), render(&[4_000]));
    /// ```
    #[must_use]
    pub fn with_blocks(mut self, sizes: &[usize]) -> Self {
        assert!(
            !sizes.is_empty() && !sizes.contains(&0),
            "a block is at least one frame, and there is at least one"
        );
        self.blocks = sizes.to_vec();
        self.activate();
        self
    }

    /// Returns the play in `layout`, one of those the plugin lists, with the
    /// plugin activated again for it.
    ///
    /// # Panics
    ///
    /// When the plugin refuses to activate in `layout`.
    #[must_use]
    pub fn with_layout(mut self, layout: Width) -> Self {
        self.layout = layout;
        self.activate();
        self
    }

    /// Returns the play with `patience` as the longest that
    /// [`tick_until`](Self::tick_until) waits.
    #[must_use]
    pub fn with_patience(mut self, patience: Duration) -> Self {
        self.patience = patience;
        self
    }

    fn activate(&mut self) {
        let most = self.blocks.iter().copied().max().unwrap_or(BLOCK);
        self.app.deactivate();
        if let Err(refused) = self.app.activate(self.sample_rate, most, self.layout) {
            panic!("{} refused to activate: {refused}", P::INFO.name);
        }
    }

    /// Returns the app that holds the plugin, with its parameters, saved
    /// state and tick.
    pub fn app(&self) -> &Standalone<P> {
        &self.app
    }

    /// Runs `f` with the plugin on its main thread, where a host's call or a
    /// page's command reaches it, and returns what `f` returns.
    ///
    /// What `f` sends the processor, such as a note through a
    /// [`MidiSender`](crate::MidiSender), plays in the next
    /// [`render`](Self::render). What Hapto does at a tick, such as keeping a
    /// controller that learn captured, waits for
    /// [`tick_until`](Self::tick_until).
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::play::Play;
    ///
    /// let mut play = Play::<Gain>::new(48_000.0);
    /// // The gain written by the plugin's own code, as its editor writes it.
    /// let written = play.with_plugin(|gain| {
    ///     gain.parts.ui().write(&gain.params.gain, 6.0)
    /// });
    /// assert!(written);
    /// assert_eq!(play.with_plugin(|gain| gain.params.gain.get()), 6.0);
    /// ```
    #[expect(
        clippy::missing_panics_doc,
        reason = "the play's `&mut` borrow and its one thread leave the plugin free"
    )]
    pub fn with_plugin<R>(&mut self, f: impl FnOnce(&mut P) -> R) -> R {
        let Some(answer) = self.app.with_plugin(f) else {
            panic!("{} is busy in a call of its own", P::INFO.name);
        };
        answer
    }

    /// Ticks the plugin, as an exporter's timer does, until `done` holds of
    /// it, with a millisecond's sleep between ticks.
    ///
    /// It is for work that ends away from the test's thread, such as a file
    /// that a worker loads, and `what` names that work in the panic's message.
    ///
    /// # Panics
    ///
    /// When `done` doesn't hold within the play's patience, which is 10
    /// seconds unless [`with_patience`](Self::with_patience) set it, and when
    /// the plugin had a fault in a tick, such as a panic, which would have
    /// been silent in a host.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::play::Play;
    ///
    /// let mut play = Play::<Gain>::new(48_000.0);
    /// // The gain's next tick drags its gain to +6 dB.
    /// EDIT.store(true, Ordering::Relaxed);
    /// play.tick_until("the gain's own drag", |gain| {
    ///     gain.params.gain.get() == 6.0
    /// });
    /// ```
    pub fn tick_until(&mut self, what: &str, mut done: impl FnMut(&P) -> bool) {
        let faults = self.app.faults();
        let start = Instant::now();
        loop {
            self.app.tick();
            assert_eq!(
                self.app.faults(),
                faults,
                "{} had a fault in a tick",
                P::INFO.name
            );
            if self.with_plugin(|plugin| done(plugin)) {
                return;
            }
            assert!(
                start.elapsed() < self.patience,
                "still waiting for {what} after {:?}",
                self.patience
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Sends MIDI 1.0 `bytes` at `frame` on the first group, read as a
    /// device's byte stream, including running status and SysEx.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    pub fn midi1(&mut self, frame: usize, bytes: &[u8]) {
        let mut packets = Vec::new();
        self.bytes.read(bytes, |words| packets.push(words));
        for words in packets {
            self.packet(frame, Event::new(0, words));
        }
    }

    /// Sends a MIDI 2.0 channel voice message at `frame`, on the first
    /// group and channel.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/synth.rs")]
    /// use hapto_host::play::Play;
    /// use hapto_ump::{Attribute, ChannelMessage};
    ///
    /// let mut play = Play::<Synth>::new(48_000.0);
    /// let (note, velocity, attribute) = (69, u16::MAX, Attribute::NONE);
    /// play.midi2(0, ChannelMessage::NoteOn { note, velocity, attribute });
    /// assert!(play.render(480).peak(0..480) > 0.7);
    /// ```
    pub fn midi2(&mut self, frame: usize, message: ChannelMessage) {
        self.voice(frame, message, Origin::Midi2);
    }

    /// Sends a typed message at `frame`, on the group and channel that it
    /// names, as the packets that [`MidiOut::send`](crate::MidiOut::send)
    /// makes of it.
    ///
    /// It takes any [`Message`], so a test writes a note, a controller on any
    /// channel or a SysEx with the types that its plugin reads, and no
    /// packet's words. A SysEx's packets all go at `frame`.
    /// A note from [`NoteOn::new`](crate::midi::NoteOn::new) reaches the plugin
    /// under no host's name, as a MIDI 2.0 device's does. One whose id is a
    /// host's, from [`NoteId::hosts`](crate::midi::NoteId::hosts), goes under
    /// that name, as a note from [`note_on`](Self::note_on) does, which keeps
    /// two notes on one key apart.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/synth.rs")]
    /// use hapto_host::midi::controller::SUSTAIN;
    /// use hapto_host::midi::{Channel, Group, Key, Pedal};
    /// use hapto_host::play::Play;
    ///
    /// let mut play = Play::<Synth>::new(48_000.0);
    /// // A4 on the tenth channel, held past its note-off by that channel's
    /// // sustain pedal.
    /// let tenth = Channel::number(10);
    /// let mut note = NoteOn::new(Key::A4, 1.0);
    /// note.channel = tenth;
    /// play.message(0, note);
    /// play.message(0, SUSTAIN.message(Group::FIRST, tenth, Pedal::DOWN));
    /// play.message(480, note.off(0.0));
    /// let sound = play.render(960);
    /// assert!(sound.peak(480..960) > 0.7);
    /// ```
    pub fn message<'m>(&mut self, frame: usize, message: impl Into<Message<'m>>) {
        for event in packets_of([(0, message.into())]) {
            self.packet(frame, event);
        }
    }

    /// Sends `event`, with any group, channel, message and origin, at
    /// `frame` rather than at its offset.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    pub fn packet(&mut self, frame: usize, event: Event) {
        assert!(
            frame >= self.played,
            "frame {frame} has played: the play is at frame {}",
            self.played
        );
        self.queue.push((frame, event));
    }

    /// Starts a note at `frame` on the first group and channel, at
    /// `velocity` from 0 to 1, and names it as a host such as VST3 does.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/synth.rs")]
    /// use hapto_host::play::Play;
    /// use hapto_midi::Key;
    ///
    /// // Two notes on one key, which their names keep apart.
    /// let mut play = Play::<Synth>::new(48_000.0);
    /// let first = play.note_on(0, Key::A4, 1.0);
    /// play.note_on(480, Key::A4, 1.0);
    /// play.note_off(960, first);
    /// let sound = play.render(1_440);
    /// assert!(sound.peak(960..1_440) > 0.7, "the second sounds on");
    /// ```
    pub fn note_on(&mut self, frame: usize, key: Key, velocity: f32) -> HostNote {
        let note = HostNote {
            id: self.next_note,
            key,
        };
        self.next_note = self.next_note.wrapping_add(1);
        let message = ChannelMessage::NoteOn {
            note: key.wire(),
            velocity: scale::unit_to_16(f64::from(velocity)),
            attribute: Attribute::NONE,
        };
        self.voice(frame, message, Origin::Note { id: note.id });
        note
    }

    /// Ends `note` at `frame`.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    pub fn note_off(&mut self, frame: usize, note: HostNote) {
        let message = ChannelMessage::NoteOff {
            note: note.key.wire(),
            velocity: 0,
            attribute: Attribute::NONE,
        };
        self.voice(frame, message, Origin::Note { id: note.id });
    }

    /// Tunes `note` `semitones` from its key at `frame`, as VST3's tuning
    /// expression does.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    pub fn tuning(&mut self, frame: usize, note: HostNote, semitones: f32) {
        let pitch = f64::from(note.key.wire()) + f64::from(semitones);
        let message = ChannelMessage::RegisteredPerNoteController {
            note: note.key.wire(),
            index: 3,
            value: scale::pitch_7_25(pitch),
        };
        self.voice(frame, message, Origin::Note { id: note.id });
    }

    /// Presses `note` to `pressure`, from 0 to 1, at `frame`, as VST3's
    /// poly pressure does.
    ///
    /// # Panics
    ///
    /// When `frame` has already played.
    pub fn pressure(&mut self, frame: usize, note: HostNote, pressure: f32) {
        let message = ChannelMessage::PolyPressure {
            note: note.key.wire(),
            value: scale::unit_to_32(f64::from(pressure)),
        };
        self.voice(frame, message, Origin::Note { id: note.id });
    }

    fn voice(&mut self, frame: usize, message: ChannelMessage, origin: Origin) {
        let voice = ChannelVoice {
            group: 0,
            channel: 0,
            message,
        };
        self.packet(
            frame,
            Event {
                origin,
                ..voice.event(0)
            },
        );
    }

    /// Sets what the host says of its song at the next frame played. The song
    /// goes on with the frames from there and around its loop, unless
    /// `transport` says that it's stopped. A play has no song until this is
    /// called.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::Transport;
    /// use hapto_host::play::Play;
    ///
    /// let mut play = Play::<Gain>::new(48_000.0);
    /// let mut transport = Transport::default();
    /// transport.playing = Some(true);
    /// transport.tempo = Some(120.0);
    /// transport.position_beats = Some(0.0);
    /// play.set_transport(transport);
    /// // One second, after which the song is at its third beat. A synced
    /// // plugin reads the tempo and the place from each block.
    /// play.render(48_000);
    /// ```
    pub fn set_transport(&mut self, transport: Transport) {
        self.song = (transport.checked(), self.played);
    }

    /// Plays the next `frames` frames in blocks, with silent inputs and the
    /// MIDI sent for them, and returns the output.
    ///
    /// # Panics
    ///
    /// When the plugin panicked in a block.
    pub fn render(&mut self, frames: usize) -> Sound {
        let silence = vec![0.0_f32; frames];
        let input = vec![&silence[..]; self.layout.inputs];
        self.play_blocks(frames, &input)
    }

    /// Plays `input` through the plugin in blocks, with the MIDI sent for
    /// its frames, and returns the output, for an effect's test.
    ///
    /// `input` holds a slice for each input channel of the play's layout, all
    /// of one length, which is the number of frames played. Two channels are
    /// one slice or share nothing.
    ///
    /// # Panics
    ///
    /// When the plugin has no input in the play's layout, since
    /// [`render`](Self::render) plays it. When `input` has another number of
    /// channels than the layout's inputs, when the channels differ in length,
    /// and when two share part of one buffer, which the engine plays as
    /// silence. When the plugin panicked in a block.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::play::Play;
    ///
    /// let mut play = Play::<Gain>::new(48_000.0);
    /// play.with_plugin(|gain| gain.parts.ui().write(&gain.params.gain, -6.0));
    /// let (left, right) = ([0.5_f32; 480], [0.25_f32; 480]);
    /// let sound = play.render_through(&[&left, &right]);
    /// // -6 dB is a factor of 0.501.
    /// assert!((sound.channels()[0][479] - 0.2506).abs() < 1e-4);
    /// assert!((sound.channels()[1][0] - 0.1253).abs() < 1e-4);
    /// ```
    pub fn render_through(&mut self, input: &[&[f32]]) -> Sound {
        assert!(
            self.layout.inputs > 0,
            "{} has no input in this layout, so play it with render",
            P::INFO.name
        );
        assert!(
            input.len() == self.layout.inputs,
            "{} takes {} input channels in this layout, and got {}",
            P::INFO.name,
            self.layout.inputs,
            input.len()
        );
        let frames = input[0].len();
        assert!(
            input.iter().all(|channel| channel.len() == frames),
            "the input's channels differ in length: {:?}",
            input
                .iter()
                .map(|channel| channel.len())
                .collect::<Vec<_>>()
        );
        assert!(
            !partly_overlapping(input, frames),
            "two of the input's channels share part of one buffer, which plays as silence"
        );
        self.play_blocks(frames, input)
    }

    /// Plays the next `frames` frames of `input`, a slice of at least
    /// `frames` for each input channel, in blocks.
    fn play_blocks(&mut self, frames: usize, input: &[&[f32]]) -> Sound {
        let mut channels = vec![vec![0.0_f32; frames]; self.layout.outputs];
        let faults = self.app.faults();
        let mut sent = Vec::new();
        let mut at = 0;
        while at < frames {
            let size = self.blocks.get(self.next_block).copied().unwrap_or(BLOCK);
            self.next_block = (self.next_block + 1) % self.blocks.len();
            let length = size.min(frames - at);
            let (start, end) = (self.played + at, self.played + at + length);
            let (song, song_start) = self.song;
            let midi = self.take(start, end);
            let mut outputs: Vec<&mut [f32]> = channels
                .iter_mut()
                .map(|channel| &mut channel[at..at + length])
                .collect();
            let inputs: Vec<&[f32]> = input
                .iter()
                .map(|channel| &channel[at..at + length])
                .collect();
            let block = StandaloneBlock::new(&inputs, &mut outputs)
                .with_midi(length, &midi)
                .with_transport(song.after(start - song_start, self.sample_rate));
            self.audio.process(block, |out| {
                sent.extend(out.iter().map(|event| Event {
                    offset: event.offset + u32::try_from(at).unwrap_or(u32::MAX),
                    ..*event
                }));
            });
            at += length;
        }
        self.played += frames;
        assert_eq!(
            self.app.faults(),
            faults,
            "{} panicked or was refused while it played",
            P::INFO.name
        );
        Sound { channels, sent }
    }

    /// Removes and returns the packets for frames `start` to `end`, each at
    /// its frame of the block, in the order sent.
    fn take(&mut self, start: usize, end: usize) -> Vec<Event> {
        let mut block = Vec::new();
        self.queue.retain(|&(frame, event)| {
            let due = frame < end;
            if due {
                let offset = u32::try_from(frame.saturating_sub(start)).unwrap_or(u32::MAX);
                block.push(Event { offset, ..event });
            }
            !due
        });
        block
    }
}

impl<P: Plugin> std::fmt::Debug for Play<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Play")
            .field("plugin", &P::INFO.name)
            .field("played", &self.played)
            .field("blocks", &self.blocks)
            .finish_non_exhaustive()
    }
}

/// Each output channel's samples from a [`Play`]'s render, and the MIDI that
/// the plugin sent, each packet at its frame of the render.
///
/// Two sounds are equal when every sample and packet is, bit for bit.
/// `Debug` prints a summary with a fingerprint of the samples, so a failed
/// comparison prints two short lines that differ.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/synth.rs")]
/// use hapto_host::play::Play;
///
/// let mut play = Play::<Synth>::new(48_000.0);
/// play.midi1(240, &[0x90, 69, 64]);
/// let sound = play.render(480);
/// assert_eq!(sound.channels().len(), 2);
/// assert!(sound.is_silent(0..240));
/// assert!(sound.peak(240..480) > 0.3);
/// ```
#[derive(Clone, PartialEq)]
pub struct Sound {
    channels: Vec<Vec<f32>>,
    sent: Vec<Event>,
}

impl Sound {
    /// Returns each output channel's samples, in order.
    pub fn channels(&self) -> &[Vec<f32>] {
        &self.channels
    }

    /// Returns the MIDI that the plugin sent, each packet at its frame of the
    /// render.
    pub fn sent(&self) -> &[Event] {
        &self.sent
    }

    /// Returns the largest absolute sample in any channel over `frames`,
    /// clamped to the render's length. It skips a NaN sample.
    pub fn peak(&self, frames: Range<usize>) -> f32 {
        self.channels
            .iter()
            .flat_map(|channel| {
                let end = frames.end.min(channel.len());
                channel.get(frames.start.min(end)..end).unwrap_or_default()
            })
            .fold(0.0, |peak, sample| peak.max(sample.abs()))
    }

    /// Returns the RMS level over `frames`, clamped to the render's length,
    /// of the channel where it is highest, and 0 for no frames.
    ///
    /// It tells a sound's level where one loud sample would decide its
    /// [`peak`](Self::peak), an echo's level under a click say. A NaN in any
    /// channel over `frames` makes the level NaN, which is neither below nor
    /// above any level, so a plugin whose output blew up never reads as quiet
    /// by it.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::play::Play;
    ///
    /// let mut play = Play::<Gain>::new(48_000.0);
    /// // A click on the left, and a steady quarter on the right.
    /// let (mut left, right) = ([0.0_f32; 100], [0.25_f32; 100]);
    /// left[0] = 1.0;
    /// let sound = play.render_through(&[&left, &right]);
    /// assert_eq!(sound.peak(0..100), 1.0);
    /// assert_eq!(sound.rms(0..100), 0.25);
    /// ```
    pub fn rms(&self, frames: Range<usize>) -> f32 {
        self.channels
            .iter()
            .map(|channel| {
                let end = frames.end.min(channel.len());
                let window = channel.get(frames.start.min(end)..end).unwrap_or_default();
                if window.is_empty() {
                    return 0.0;
                }
                // In `f64`, because an `f32` sum drifts over seconds of frames.
                let squares: f64 = window.iter().map(|&s| f64::from(s).powi(2)).sum();
                (squares / window.len() as f64).sqrt() as f32
            })
            // `f32::max` drops a NaN, which would read as silence.
            .fold(0.0, |level, channel: f32| {
                if level.is_nan() || channel.is_nan() {
                    f32::NAN
                } else {
                    level.max(channel)
                }
            })
    }

    /// Returns whether every sample over `frames` is below -80 dB.
    pub fn is_silent(&self, frames: Range<usize>) -> bool {
        self.peak(frames) < SILENT
    }
}

impl std::fmt::Debug for Sound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A fingerprint of every sample's bits, so two sounds that differ
        // print differently.
        let fingerprint = self
            .channels
            .iter()
            .flatten()
            .fold(0xCBF2_9CE4_8422_2325_u64, |hash, sample| {
                (hash ^ u64::from(sample.to_bits())).wrapping_mul(0x0100_0000_01B3)
            });
        let frames = self.channels.first().map_or(0, Vec::len);
        f.debug_struct("Sound")
            .field("channels", &self.channels.len())
            .field("frames", &frames)
            .field("peak", &self.peak(0..frames))
            .field("fingerprint", &format_args!("{fingerprint:016x}"))
            .field("sent", &self.sent.len())
            .finish()
    }
}
