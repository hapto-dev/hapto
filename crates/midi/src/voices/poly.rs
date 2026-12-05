//! Voices for notes, with which voice plays each note and what holds it.

use std::marker::PhantomData;

use hapto_audio::layout::{Layout, StereoOut};
use hapto_audio::{Audio, Status};

use super::Voice;
use super::audio::VoiceAudio;
use super::expression::{Expression, Sources};
use super::mpe::{Mpe, Zones, master_of};
use super::state::{ChannelState, Channels, Kept, Keys, NoteControls, Place, note_slot};
use super::tuning::Tuning;
use crate::controller::{self, ControllerValue, number};
use crate::message::{Message, NoteKey, NoteOff, NoteOn};
use crate::values::{Centred, Channel, Group, NoteId, Pedal};
use crate::{Midi, Spans};

/// How many keys' per-note controllers a [`Poly`] keeps at once.
const KEYS: usize = 256;

/// A fixed number of voices that play notes.
///
/// - **Starting.** A note-on takes an idle voice, else a released one, then
///   one that only a pedal holds, then one whose key is held, the oldest of
///   each first. A voice taken from a note starts again without a release.
/// - **The same key twice.** A second note-on on a sounding key starts a
///   second note and leaves the first sounding, because MIDI 2.0 and a
///   merged track can both send one. A note that only a pedal holds is
///   released when its key is struck again, so repeated notes under the
///   pedal don't pile up.
/// - **Per-note controllers** belong to the key in MIDI 2.0, so a note
///   starts from the values its key was left at, until per-note management
///   resets the key. A controller other than pressure may come before its
///   note. One that names no note, as a MIDI 1.0 keyboard's poly aftertouch
///   does, is for every note on its key that per-note management hasn't
///   detached, releasing ones included. A note that its host names, as in
///   VST3, starts from the defaults and keeps its own. A message with a
///   host's id is for the newest note with that id on its key, because a
///   host may name a new note with the id of one still in its release. Only
///   the 256 keys written last are kept.
/// - **What stays with a note.** Its pressure is its own, so a note starts
///   with none of its own and reads its channel's, whatever its key's last
///   note was pressed to, as MIDI 2.0 assumes and a drum module's choke,
///   which never sends a 0, needs. A pitch that its note-on carries beats the
///   one its key was left at.
/// - **Pedals.** A voice is released when nothing holds its note. The
///   sustain pedal is continuous, and [`Expression::damper`] follows half
///   pedal. The sostenuto pedal holds the notes whose keys are down as it
///   goes down, and a key that it holds rings on when it is struck again, as
///   a piano's does.
/// - **Resets and modes** follow MIDI 1.0's controllers 120 to 127:
///   - All Sound Off frees the channel's voices at once.
///   - Reset All Controllers resets the bend, the pressures, the modulation
///     wheel, expression and the pedals.
///   - All Notes Off and the mode messages release the notes whose keys are
///     held.
/// - **Groups.** `Poly` plays every group, each with 16 channels of its own.
/// - **Tuning.** Every note's pitch starts from the [`Tuning`], which is
///   equal temperament unless the plugin sets one.
/// - **MPE** is off unless the plugin turns it on with
///   [`with_mpe`](Self::with_mpe).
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
    slots: Box<[Slot<V>]>,
    channels: Channels,
    keys: Keys,
    tuning: Tuning,
    /// Each group's MPE zones, or `None` while MPE is off.
    mpe: Option<Mpe>,
    /// Counts note-ons, so the oldest note is the one stolen.
    clock: u64,
    layout: PhantomData<fn() -> L>,
}

/// A voice, and the note it plays.
#[derive(Debug)]
struct Slot<V> {
    voice: V,
    /// `None` while idle.
    note: Option<Sounding>,
}

#[derive(Debug, Clone, Copy)]
struct Sounding {
    on: NoteOn,
    hold: Hold,
    /// Whether the sostenuto pedal caught the note as the pedal went down.
    sostenuto: bool,
    /// Whether per-note management detached the note from its key, so that a
    /// message that names no note leaves it as it is.
    detached: bool,
    started: u64,
    own: NoteControls,
    /// What a note on an MPE member channel kept of its channel at its
    /// note-off, or `None` before then and for a note on any other channel.
    kept: Option<Kept>,
}

/// What still holds a note.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Hold {
    /// Its key is down.
    Key,
    /// Its key is up and a pedal holds it, with the note-off kept for the
    /// release.
    Pedal(NoteOff),
    /// Nothing, and its voice has been released.
    Released,
}

impl Sounding {
    fn is_on(&self, group: Group, channel: Channel) -> bool {
        self.on.group == group && self.on.channel == channel
    }

    /// Returns whether a note's own message for `key` is for this note. With
    /// an id, it's for a note on the key that the id names. Without one, it's
    /// for every note on the key that its host doesn't name and per-note
    /// management hasn't detached.
    fn takes(&self, key: &NoteKey) -> bool {
        if !self.is_on(key.group, key.channel) || self.on.key != key.key {
            return false;
        }
        match key.id {
            Some(id) => self.on.id == id,
            None => !self.on.id.is_hosts() && !self.detached,
        }
    }

    /// Returns the note's rank when a voice must be taken, lowest first.
    fn rank(&self) -> (u8, u64) {
        let hold = match self.hold {
            Hold::Released => 1,
            Hold::Pedal(_) => 2,
            Hold::Key => 3,
        };
        (hold, self.started)
    }

    fn damper(&self, sustain: Pedal) -> f32 {
        match self.hold {
            Hold::Key => 0.0,
            _ if self.sostenuto => 0.0,
            _ => 1.0 - sustain.depth(),
        }
    }

    /// Returns whether a pedal holds the note once its key is up, given its
    /// `sustain` pedal.
    fn pedal_holds(&self, sustain: Pedal) -> bool {
        self.sostenuto || sustain.is_down()
    }

    /// Lets go of the note's key with `off` as its note-off, so that a pedal
    /// holds it or it is released, and returns whether its voice is to be
    /// released.
    ///
    /// A note on an MPE member channel keeps its channel's bend, pressure and
    /// timbre from here on, because MPE gives the channel to the next note
    /// once a note-off has come, while a pedal may still hold this one.
    fn key_up(&mut self, off: NoteOff, channels: &Channels, mpe: Option<&Mpe>) -> bool {
        let (group, channel) = (self.on.group, self.on.channel);
        if master_of(mpe, group, channel).is_some() {
            self.kept = Some(Kept::of(channels.of(group, channel)));
        }
        if self.pedal_holds(sustain(channels, mpe, &self.on)) {
            self.hold = Hold::Pedal(off);
            false
        } else {
            self.hold = Hold::Released;
            true
        }
    }
}

/// Returns the state of a note's channel and, in an MPE zone, of the zone's
/// master.
fn sources<'c>(
    channels: &'c Channels,
    mpe: Option<&Mpe>,
    on: &NoteOn,
) -> (&'c ChannelState, Option<&'c ChannelState>) {
    let master = master_of(mpe, on.group, on.channel);
    (
        channels.of(on.group, on.channel),
        master.map(|master| channels.of(on.group, master)),
    )
}

/// Returns a note's sustain pedal, its channel's or its zone master's,
/// whichever is further down.
fn sustain(channels: &Channels, mpe: Option<&Mpe>, on: &NoteOn) -> Pedal {
    let (own, master) = sources(channels, mpe, on);
    let own = own.read(controller::SUSTAIN);
    match master.map(|master| master.read(controller::SUSTAIN)) {
        Some(zone) if zone.depth() > own.depth() => zone,
        _ => own,
    }
}

/// Returns the notes that `slots`' voices play.
fn notes_mut<V>(slots: &mut [Slot<V>]) -> impl Iterator<Item = &mut Sounding> {
    slots.iter_mut().filter_map(|slot| slot.note.as_mut())
}

/// Returns the notes that a note's own message for `key` changes: those that
/// [`Sounding::takes`] says, and of those named by an id, only the newest,
/// because a host may name a new note with the id of one still in its
/// release.
fn notes_for<V>(slots: &mut [Slot<V>], key: NoteKey) -> impl Iterator<Item = &mut Sounding> {
    let newest = key.id.and_then(|_| {
        let named = slots.iter().filter_map(|slot| slot.note.as_ref());
        named
            .filter(|note| note.takes(&key))
            .map(|note| note.started)
            .max()
    });
    notes_mut(slots)
        .filter(move |note| note.takes(&key) && newest.is_none_or(|newest| note.started == newest))
}

/// Returns whether a message on `channel` of `group` reaches `note`, from
/// the note's own channel or, with MPE on, its zone's master.
fn reaches(mpe: Option<&Mpe>, group: Group, channel: Channel, note: &Sounding) -> bool {
    note.on.group == group
        && (note.on.channel == channel
            || master_of(mpe, note.on.group, note.on.channel) == Some(channel))
}

impl<V, L> Poly<V, L> {
    /// Returns `count` idle voices, each made by `voice`.
    ///
    /// Thread: any but audio. It allocates.
    pub fn new(count: usize, mut voice: impl FnMut() -> V) -> Self {
        Poly {
            slots: (0..count)
                .map(|_| Slot {
                    voice: voice(),
                    note: None,
                })
                .collect(),
            channels: Channels::new(),
            keys: Keys::new(KEYS),
            tuning: Tuning::equal(),
            mpe: None,
            clock: 0,
            layout: PhantomData,
        }
    }

    /// Returns the same voices, playing in `tuning`.
    #[must_use]
    pub fn with_tuning(mut self, tuning: Tuning) -> Self {
        self.tuning = tuning;
        self
    }

    /// Sets the tuning that every note's pitch starts from, including the
    /// sounding notes'.
    pub fn set_tuning(&mut self, tuning: Tuning) {
        self.tuning = tuning;
    }

    /// Returns the same voices, playing MPE.
    ///
    /// Each group starts with MPE's default layout, a lower zone of 15
    /// member channels under channel 1, and an MPE Configuration Message
    /// changes a group's zones. A configuration message that changes a zone
    /// releases at once the notes on its channels, as they were and as they
    /// become, whatever holds them, so that none is left where its old
    /// master can't reach it. Each channel that joins or leaves a zone's
    /// members also returns its bend, pressure and pedals to rest, at MIDI
    /// 1.0's bend range of 2 once it is in no zone, so that a plain keyboard
    /// on it plays as one.
    ///
    /// A member channel's bend range starts at MPE's 48 semitones and its
    /// master's at 2, and a configuration message resets a zone's ranges. A
    /// range sent on any member sets every member of its zone, because MPE
    /// keeps one for them.
    ///
    /// A note on a member channel:
    ///
    /// - takes its bend, pressure and controllers from its own channel,
    ///   because MPE sends them for each note
    /// - keeps its channel's bend, pressure and timbre from its note-off on,
    ///   or from a zone change that releases it, because MPE gives the
    ///   channel to the next note then, even while a pedal still holds this
    ///   one
    /// - keeps that bend in semitones, so a bend range sent while it rings
    ///   doesn't move it
    /// - adds its master's bend to its pitch, after its note-off too
    /// - follows its master's pedals, All Notes Off and All Sound Off
    /// - reads a controller that its own channel hasn't set from its master.
    ///
    /// Through a host that hands a plugin its controllers and its notes in
    /// two lists, as VST3 does, a bend at a note-off's own frame arrives
    /// before the note-off, so the note keeps that bend.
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
        for group in (0..16).map(Group::from_wire) {
            reset_bend_ranges(&mut self.channels, group, Zones::LOWER_15, Channel::FIRST);
        }
        self.mpe = Some([Zones::LOWER_15; 16]);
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
        self.slots.iter_mut().map(|slot| &mut slot.voice)
    }

    /// Returns the sounding notes as their note-ons arrived, such as to light
    /// a page's keyboard.
    pub fn notes(&self) -> impl Iterator<Item = &NoteOn> {
        self.slots
            .iter()
            .filter_map(|slot| slot.note.as_ref().map(|note| &note.on))
    }

    /// Returns whether no voice sounds.
    pub fn is_silent(&self) -> bool {
        self.slots.iter().all(|slot| slot.note.is_none())
    }

    /// Frees every voice at once, with no release, and lets go of what a
    /// performance leaves held or bent, for a processor's reset after a host
    /// stops processing.
    ///
    /// - **It clears** each channel's bend, its pressure and its four pedals
    ///   (64 to 67), and every key's per-note bend.
    /// - **It keeps** what a sender sets once and doesn't send again: the
    ///   bend ranges, fine and coarse tuning, volume, pan, the sound
    ///   controllers, the MPE zones and the [`Tuning`], and each key's other
    ///   per-note controllers, such as a tuning sent as per-note pitch or a
    ///   drum kit's pan for each key.
    /// - **It also keeps** the modulation wheel and expression, which a
    ///   player leaves where they are and a keyboard sends again only once
    ///   they move, so a vibrato doesn't vanish and the level doesn't jump to
    ///   full at each stop. Reset All Controllers, which a sender chooses to
    ///   send, still clears both.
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
        for slot in self.slots.iter_mut() {
            slot.note = None;
        }
        for channel in self.channels.iter_mut() {
            channel.rest();
        }
        self.keys.centre_bends();
    }
}

/// Resets the bend ranges of the zone of `group` whose master is `master` to
/// MPE's, 2 for the master and 48 for each member that `zones` gives it.
fn reset_bend_ranges(channels: &mut Channels, group: Group, zones: Zones, master: Channel) {
    channels.of_mut(group, master).bend_range = 2.0;
    for member in zones.members(master) {
        channels.of_mut(group, member).bend_range = 48.0;
    }
}

impl<V: Voice<L>, L: Layout> Poly<V, L> {
    /// Plays a block by splitting it at each message, acting on each, and
    /// rendering the voices between into its audio.
    ///
    /// It returns [`Status::Sleep`] once no voice sounds. It reads only the
    /// MIDI that falls on the audio it is given:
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
    ///     // In `Processor::process`, the call is `self.voices.play(block)`.
    ///     fn process(&mut self, audio: Audio<'_, StereoOut>, midi: Midi<'_>) -> Status {
    ///         self.voices.play((audio, midi))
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
    pub fn play<'a>(&mut self, block: impl Into<ToPlay<'a, L>>) -> Status {
        let ToPlay { audio, midi } = block.into();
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
    /// what voices read from their [`Expression`], and ignores others.
    ///
    /// Thread: audio. It allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn handle(&mut self, message: &Message<'_>) {
        match *message {
            Message::NoteOn(note) => self.start(note),
            Message::NoteOff(off) => self.end(off),
            Message::NotePitch { note, pitch } => {
                self.each_note_and_key(note, |own| own.pitch = Some(pitch));
            }
            Message::NoteBend { note, value } => {
                self.each_note_and_key(note, |own| own.bend = value);
            }
            // A note's pressure is its own and stays off its key, so the key's
            // next note starts unpressed.
            Message::NotePressure { note, value } => {
                self.each_note(note, |own| own.pressure = Some(value));
            }
            Message::NoteControl {
                note,
                controller,
                value,
            } => {
                if let Some(slot) = note_slot(controller) {
                    self.each_note_and_key(note, |own| own.controls.put(slot, value));
                }
            }
            Message::NoteManagement {
                note,
                detach,
                reset,
            } => {
                // A detach comes first, so a reset in the same message leaves
                // the detached notes as they are.
                if detach {
                    self.detach(note);
                }
                if reset {
                    self.reset_key(note);
                }
            }
            Message::Bend {
                group,
                channel,
                value,
            } => self.channels.of_mut(group, channel).bend = value,
            Message::BendRange {
                group,
                channel,
                semitones,
            } => self.bend_range(group, channel, semitones),
            Message::Pressure {
                group,
                channel,
                value,
            } => self.channels.of_mut(group, channel).pressure = value,
            Message::Registered {
                group,
                channel,
                bank: 0,
                index,
                value,
            } => self.registered(group, channel, index, value),
            Message::Control {
                group,
                channel,
                controller,
                value,
            } => self.control(group, channel, controller, value),
            _ => {}
        }
    }

    /// Adds every sounding voice's next `out.frames()` frames into `out`,
    /// and frees the voices that are done.
    ///
    /// Thread: audio. It allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn render(&mut self, out: &mut Audio<'_, L>) {
        for slot in self.slots.iter_mut() {
            let Some(note) = &slot.note else {
                continue;
            };
            let mpe = self.mpe.as_ref();
            let (channel, master) = sources(&self.channels, mpe, &note.on);
            let damper = note.damper(sustain(&self.channels, mpe, &note.on));
            let sources = Sources {
                own: &note.own,
                channel,
                kept: note.kept.as_ref(),
                master,
            };
            let expression = Expression::of(&note.on, sources, &self.tuning, damper);
            let mut audio = VoiceAudio::new(out.reborrow(), expression.pan);
            slot.voice.render(&expression, &mut audio);
            if slot.voice.is_done() {
                slot.note = None;
            }
        }
    }

    fn start(&mut self, on: NoteOn) {
        let place = Place {
            group: on.group,
            channel: on.channel,
            key: on.key,
        };
        // A key struck again lets go of a note on it that only a pedal holds,
        // and the new note takes the sostenuto pedal's hold from it, so the
        // key rings on while the pedal stays down.
        let mut sostenuto = false;
        for slot in self.slots.iter_mut() {
            if let Some(note) = &mut slot.note
                && let Hold::Pedal(off) = note.hold
                && note.on.key == on.key
                && note.is_on(on.group, on.channel)
            {
                sostenuto |= note.sostenuto;
                note.hold = Hold::Released;
                slot.voice.release(&off);
            }
        }
        let mut own = match on.id.is_hosts() {
            true => NoteControls::NEW,
            false => self.keys.get(place).copied().unwrap_or(NoteControls::NEW),
        };
        // A pitch that the note-on carries is newer than its key's.
        if on.attribute.semitones().is_some() {
            own.pitch = None;
        }
        let rank = |slot: &&mut Slot<V>| slot.note.as_ref().map_or((0, 0), Sounding::rank);
        let Some(slot) = self.slots.iter_mut().min_by_key(rank) else {
            return;
        };
        self.clock = self.clock.wrapping_add(1);
        slot.note = Some(Sounding {
            on,
            hold: Hold::Key,
            sostenuto,
            detached: false,
            started: self.clock,
            own,
            kept: None,
        });
        slot.voice.start(&on);
    }

    fn end(&mut self, off: NoteOff) {
        let mpe = self.mpe.as_ref();
        for slot in self.slots.iter_mut() {
            if let Some(note) = &mut slot.note
                && note.hold == Hold::Key
                && (note.on.id, note.on.key) == (off.id, off.key)
                && note.is_on(off.group, off.channel)
            {
                let release = note.key_up(off, &self.channels, mpe);
                if release {
                    slot.voice.release(&off);
                }
            }
        }
    }

    /// Changes the controllers of the notes that a message for `key` is for,
    /// as [`notes_for`] says.
    fn each_note(&mut self, key: NoteKey, change: impl Fn(&mut NoteControls)) {
        for note in notes_for(&mut self.slots, key) {
            change(&mut note.own);
        }
    }

    /// Changes the controllers of the notes that a message for `key` is for,
    /// and of the key for its next note, as MIDI 2.0 keeps them.
    ///
    /// For a note that its host names, only the note's change.
    fn each_note_and_key(&mut self, key: NoteKey, change: impl Fn(&mut NoteControls)) {
        self.each_note(key, &change);
        let named = key.id.is_some_and(NoteId::is_hosts);
        if !named && let Some(own) = self.keys.write(Place::from(key)) {
            change(own);
        }
    }

    /// Detaches the notes that a message for `key` is for from their key, so
    /// that they keep their per-note controllers as they are.
    fn detach(&mut self, key: NoteKey) {
        for note in notes_for(&mut self.slots, key) {
            note.detached = true;
        }
    }

    /// Resets the key's per-note controllers to their defaults for its next
    /// note, and for the notes that a message for `key` is for, but not for
    /// a detached one.
    fn reset_key(&mut self, key: NoteKey) {
        self.keys.clear(Place::from(key));
        for note in notes_mut(&mut self.slots) {
            if note.takes(&key) && !note.detached {
                note.own = NoteControls::NEW;
            }
        }
    }

    /// Sets the bend range of `channel` or, on an MPE member channel, of
    /// every member of its zone, since MPE keeps one range for a zone's
    /// members.
    fn bend_range(&mut self, group: Group, channel: Channel, semitones: f32) {
        let zones = self.mpe.as_ref().and_then(|mpe| mpe.get(group.index()));
        if let Some(&zones) = zones
            && let Some(master) = zones.master(channel)
        {
            for member in zones.members(master) {
                self.channels.of_mut(group, member).bend_range = semitones;
            }
        } else {
            self.channels.of_mut(group, channel).bend_range = semitones;
        }
    }

    fn registered(&mut self, group: Group, channel: Channel, index: u8, value: f32) {
        // The MPE Configuration Message, whose top 7 data bits are the count
        // of member channels.
        if index == 6
            && let Some(zones) = self.mpe.as_mut().and_then(|mpe| mpe.get_mut(group.index()))
        {
            let members = (value * 128.0).floor().clamp(0.0, 15.0) as u8;
            let old = *zones;
            if zones.configure(channel, members) {
                let new = *zones;
                // The ranges reset after the notes end, so a note on a member
                // channel that the change releases keeps its bend at the range
                // it sounded at.
                self.end_changed_zone(group, old, new);
                reset_bend_ranges(&mut self.channels, group, new, channel);
            }
            return;
        }
        let state = self.channels.of_mut(group, channel);
        match index {
            // A semitone each way.
            1 => state.fine = Centred::from_unit(value).get(),
            // Whole semitones, 64 each way.
            2 => state.coarse = (Centred::from_unit(value).get() * 64.0).round(),
            // Semitones in 7.25 fixed point, so the top 7 bits are whole ones.
            7 => state.note_bend_range = value * 128.0,
            _ => {}
        }
    }

    fn control(&mut self, group: Group, channel: Channel, controller: u8, value: f32) {
        let state = self.channels.of_mut(group, channel);
        let held = state.read(controller::SOSTENUTO).is_down();
        state.set_control(controller, value);
        let holds = state.read(controller::SOSTENUTO).is_down();
        match controller {
            number::SUSTAIN => self.pedal_up(group, channel),
            number::SOSTENUTO if holds && !held => self.catch(group, channel),
            number::SOSTENUTO if held && !holds => {
                self.let_go(group, channel);
                self.pedal_up(group, channel);
            }
            number::ALL_SOUND_OFF => {
                let mpe = self.mpe.as_ref();
                for slot in self.slots.iter_mut() {
                    if slot
                        .note
                        .is_some_and(|note| reaches(mpe, group, channel, &note))
                    {
                        slot.note = None;
                    }
                }
            }
            number::RESET_ALL_CONTROLLERS => self.reset_controllers(group, channel),
            // All Notes Off, and the mode messages, which end notes too.
            number::ALL_NOTES_OFF..=127 => self.all_notes_off(group, channel),
            _ => {}
        }
    }

    /// Acts on the change of `group`'s zones from `old` to `new`, because MPE
    /// asks a receiver to stop the notes and reset the controls of each
    /// channel that enters or leaves its control.
    ///
    /// - It releases at once, whatever holds them, the notes on the channels
    ///   of each zone that the change changes, the channels it had and those
    ///   it has now, so that none hangs where its old master's pedals and
    ///   notes off no longer reach it.
    /// - It returns the bend, pressure and pedals of each channel that joins,
    ///   leaves or changes zone as a member to rest, and gives one that is in
    ///   no zone now MIDI 1.0's bend range of 2, so that a plain keyboard on a
    ///   channel that left plays as one.
    fn end_changed_zone(&mut self, group: Group, old: Zones, new: Zones) {
        for slot in self.slots.iter_mut() {
            if let Some(note) = &mut slot.note
                && note.on.group == group
                && old.changes(new, note.on.channel)
            {
                let off = match note.hold {
                    Hold::Key => {
                        // A note on a member channel keeps what the channel
                        // had, as at its note-off, so the channel's next note
                        // doesn't move its tail.
                        if old.master(note.on.channel).is_some() {
                            let channel = self.channels.of(group, note.on.channel);
                            note.kept = Some(Kept::of(channel));
                        }
                        note.on.off(0.5)
                    }
                    Hold::Pedal(off) => off,
                    Hold::Released => continue,
                };
                (note.hold, note.sostenuto) = (Hold::Released, false);
                slot.voice.release(&off);
            }
        }
        for channel in (0..16).map(Channel::from_wire) {
            let master = new.master(channel);
            if old.master(channel) != master {
                let state = self.channels.of_mut(group, channel);
                state.rest();
                if master.is_none() {
                    state.bend_range = 2.0;
                }
            }
        }
    }

    /// Releases the notes on the channel whose keys are up and that no
    /// pedal holds any more.
    fn pedal_up(&mut self, group: Group, channel: Channel) {
        let mpe = self.mpe.as_ref();
        for slot in self.slots.iter_mut() {
            if let Some(note) = &mut slot.note
                && let Hold::Pedal(off) = note.hold
                && reaches(mpe, group, channel, note)
                && !note.pedal_holds(sustain(&self.channels, mpe, &note.on))
            {
                note.hold = Hold::Released;
                slot.voice.release(&off);
            }
        }
    }

    /// Marks the notes whose keys are down as held, because the sostenuto
    /// pedal went down.
    fn catch(&mut self, group: Group, channel: Channel) {
        let mpe = self.mpe.as_ref();
        for note in notes_mut(&mut self.slots) {
            if note.hold == Hold::Key && reaches(mpe, group, channel, note) {
                note.sostenuto = true;
            }
        }
    }

    /// Lets go of the notes, because the sostenuto pedal came up.
    fn let_go(&mut self, group: Group, channel: Channel) {
        let mpe = self.mpe.as_ref();
        for note in notes_mut(&mut self.slots) {
            if reaches(mpe, group, channel, note) {
                note.sostenuto = false;
            }
        }
    }

    /// Ends every note on the channel whose key is held, as its note-off
    /// would at MIDI's default note-off velocity, but a pedal still holds
    /// the notes it holds.
    fn all_notes_off(&mut self, group: Group, channel: Channel) {
        let mpe = self.mpe.as_ref();
        for slot in self.slots.iter_mut() {
            if let Some(note) = &mut slot.note
                && note.hold == Hold::Key
                && reaches(mpe, group, channel, note)
            {
                let off = note.on.off(0.5);
                if note.key_up(off, &self.channels, mpe) {
                    slot.voice.release(&off);
                }
            }
        }
    }

    /// Acts on Reset All Controllers as MIDI 1.0's recommended practice says.
    ///
    /// The bend, the channel's and its notes' pressure, the modulation wheel,
    /// expression and the four pedals return to their defaults. Volume, pan,
    /// the sound controllers, the ranges and the tunings stay, and so do
    /// MIDI 2.0's per-note controllers other than pressure.
    fn reset_controllers(&mut self, group: Group, channel: Channel) {
        let state = self.channels.of_mut(group, channel);
        state.rest();
        for number in [number::MOD_WHEEL, number::EXPRESSION] {
            state.controls.clear(usize::from(number));
        }
        for note in notes_mut(&mut self.slots) {
            if note.is_on(group, channel) {
                note.own.pressure = None;
            }
        }
        self.let_go(group, channel);
        self.pedal_up(group, channel);
    }
}

/// A block's audio and its MIDI, for [`Poly::play`].
///
/// A processor's block converts into one, and so does an `(Audio, Midi)`
/// pair.
///
/// # Examples
///
/// ```
/// use hapto_audio::AudioBuf;
/// use hapto_audio::layout::Mono;
/// use hapto_midi::{Midi, ToPlay};
///
/// let mut buffer = AudioBuf::<Mono>::new(16);
/// let to_play: ToPlay<'_, Mono> = (buffer.audio(), Midi::default()).into();
/// assert_eq!(to_play.audio.frames(), 16);
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct ToPlay<'a, L: Layout> {
    /// The audio the voices are added into.
    pub audio: Audio<'a, L>,
    /// The messages to act on, each at its frame.
    pub midi: Midi<'a>,
}

impl<'a, L: Layout> ToPlay<'a, L> {
    /// Returns `audio` with `midi`.
    pub fn new(audio: Audio<'a, L>, midi: Midi<'a>) -> Self {
        ToPlay { audio, midi }
    }
}

impl<'a, L: Layout> From<(Audio<'a, L>, Midi<'a>)> for ToPlay<'a, L> {
    fn from((audio, midi): (Audio<'a, L>, Midi<'a>)) -> Self {
        ToPlay { audio, midi }
    }
}
