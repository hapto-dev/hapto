//! The notes that MIDI plays, with what holds each and what it plays at.

use super::mpe::Zones;
use super::state::{Channels, Keys, NoteControls, Place, note_slot};
use super::tuning::Tuning;
use crate::controller;
use crate::message::{Message, NoteKey, NoteOff, NoteOn};
use crate::values::{Channel, Group, NoteId, Pedal};

mod channel;
mod event;
mod note;

pub use event::{NoteEvent, TrackedId, TrackedNote};
use note::{Hold, Shared, Sounding};

/// How many keys' per-note controllers a [`NoteTracker`] keeps at once.
const KEYS: usize = 256;

/// The notes that MIDI plays, for a plugin that sounds them in its own way.
///
/// [`handle`](Self::handle) takes each message, and reports each note that
/// starts and each that is released, once neither its key nor a pedal holds
/// it. [`Poly`](super::Poly) adds a voice for each note to a tracker, so a
/// tracker alone is for a plugin such as:
///
/// - a mono synth, which plays one of the notes that are held, as the example
///   shows
/// - an arpeggiator, which plays the notes that are [`held`](Self::held), in
///   order
/// - an engine with voices of its own, which keeps one for each place in the
///   tracker ([`TrackedId::index`])
/// - a piano or a harp, which has a sound of its own for each key, and whose
///   undamped strings ring in sympathy ([`dampers`](Self::dampers)).
///
/// A processor passes each message of a [`Span`](crate::Span) to
/// [`handle`](Self::handle) before it renders the span's audio, and calls
/// [`reset`](Self::reset) from its own reset.
///
/// It follows these rules:
///
/// - **Room.** A tracker has places for a fixed number of notes. A note-on
///   takes a free place. If there is none, it takes the place of a released
///   note, then of one that only a pedal holds, then of one whose key is
///   down, the oldest first.
/// - **Released notes** stay tracked, so that a note still follows its
///   controllers while its sound fades. A plugin that renders a sound for
///   each note drops a note with [`retain`](Self::retain) once its sound
///   ends. Otherwise a new note can cut a sound that still fades while a
///   silent note keeps its place. A plugin with one sound for each key drops
///   every released note, so that none is cut after its key is struck again.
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
/// - **Pedals.** The sustain pedal is continuous, and a note's
///   [`damper`](super::Expression::damper) follows half pedal. The sostenuto
///   pedal holds the notes whose keys are down as it goes down, and a key
///   that it holds rings on when it is struck again, as a piano's does.
/// - **Resets and modes** follow MIDI 1.0's controllers 120 to 127:
///   - All Sound Off ends the channel's notes at once.
///   - Reset All Controllers resets the bend, the pressures, the modulation
///     wheel, expression and the pedals.
///   - All Notes Off and the mode messages release the notes whose keys are
///     held.
/// - **Groups.** A tracker follows every group, each with 16 channels of its
///   own.
/// - **Tuning** is equal temperament, with A4 at 440 Hz.
/// - **MPE** is off unless the plugin turns it on with
///   [`with_mpe`](Self::with_mpe).
///
/// # Examples
///
/// ```
/// use hapto_midi::{Key, Message, NoteOn, NoteTracker, TrackedId, TrackedNote};
///
/// /// A lead synth, which plays one note at a time.
/// #[derive(Default)]
/// struct Lead {
///     /// The note that it plays, while one is held.
///     playing: Option<TrackedId>,
///     /// What it did, in order.
///     log: Vec<&'static str>,
/// }
///
/// impl Lead {
///     fn play(&mut self, note: Option<TrackedNote<'_>>) {
///         let note = note.map(|note| note.id);
///         match (self.playing, note) {
///             (None, Some(_)) => self.log.push("attack"),
///             (Some(old), Some(new)) if old != new => self.log.push("glide"),
///             (Some(_), None) => self.log.push("release"),
///             _ => {}
///         }
///         self.playing = note;
///     }
/// }
///
/// let mut notes = NoteTracker::new(16);
/// let mut lead = Lead::default();
/// let [c4, a4] = [Key::C4, Key::A4].map(|key| NoteOn::new(key, 1.0));
/// for message in [
///     Message::NoteOn(c4),
///     Message::NoteOn(a4),
///     Message::NoteOff(a4.off(0.5)),
///     Message::NoteOff(c4.off(0.5)),
/// ] {
///     notes.handle(&message, |_| {});
///     // Last-note priority. `min_by_key(|note| note.on.key)` plays the lowest.
///     lead.play(notes.held().next_back());
/// }
/// // It glides to A4, and back to C4 when A4 is released.
/// assert_eq!(lead.log, ["attack", "glide", "glide", "release"]);
/// ```
#[derive(Debug)]
pub struct NoteTracker {
    /// A place for each note, `None` while it's free.
    slots: Box<[Option<Sounding>]>,
    shared: Shared,
    keys: Keys,
    /// Counts note-ons, so the oldest note is the one replaced.
    clock: u64,
}

/// Returns the notes in `slots`.
fn notes_mut(slots: &mut [Option<Sounding>]) -> impl Iterator<Item = &mut Sounding> {
    slots.iter_mut().filter_map(Option::as_mut)
}

/// Returns the notes that a note's own message for `key` changes: those that
/// [`Sounding::takes`] says, and of those named by an id, only the newest,
/// because a host may name a new note with the id of one still in its
/// release.
fn notes_for(slots: &mut [Option<Sounding>], key: NoteKey) -> impl Iterator<Item = &mut Sounding> {
    let newest = key.id.and_then(|_| {
        let named = slots.iter().filter_map(Option::as_ref);
        named
            .filter(|note| note.takes(&key))
            .map(|note| note.started)
            .max()
    });
    notes_mut(slots)
        .filter(move |note| note.takes(&key) && newest.is_none_or(|newest| note.started == newest))
}

/// Returns the place that a new note takes, which is the first free one or
/// else the one whose note ranks lowest by [`Sounding::rank`]. It returns
/// `None` for a tracker with no room.
///
/// A free place ranks below every note, so the scan stops at the first one,
/// and a note-on into an idle tracker reads only the places before it.
fn place_for_new_note(slots: &[Option<Sounding>]) -> Option<usize> {
    let mut lowest: Option<(usize, (u8, u64))> = None;
    for (index, slot) in slots.iter().enumerate() {
        let Some(note) = slot else {
            return Some(index);
        };
        let rank = note.rank();
        if lowest.is_none_or(|(_, low)| rank < low) {
            lowest = Some((index, rank));
        }
    }
    lowest.map(|(index, _)| index)
}

/// Resets the bend ranges of the zone of `group` whose master is `master` to
/// MPE's, 2 for the master and 48 for each member that `zones` gives it.
fn reset_bend_ranges(channels: &mut Channels, group: Group, zones: Zones, master: Channel) {
    channels.of_mut(group, master).bend_range = 2.0;
    for member in zones.members(master) {
        channels.of_mut(group, member).bend_range = 48.0;
    }
}

impl NoteTracker {
    /// Returns a tracker with room for `room` notes.
    ///
    /// A note that the tracker drops to make room is no longer held, even
    /// with its key down, so a mono synth needs room for every note that a
    /// player holds, such as 16, and a piano for each of its keys.
    ///
    /// Thread: any but audio. It allocates.
    pub fn new(room: usize) -> Self {
        NoteTracker {
            slots: vec![None; room].into_boxed_slice(),
            shared: Shared {
                channels: Channels::new(),
                tuning: Tuning::equal(),
                mpe: None,
            },
            keys: Keys::new(KEYS),
            clock: 0,
        }
    }

    /// Returns the same tracker, playing in `tuning`.
    #[cfg(test)]
    #[must_use]
    pub(super) fn with_tuning(mut self, tuning: Tuning) -> Self {
        self.shared.tuning = tuning;
        self
    }

    /// Returns the same tracker, following MPE.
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
    /// A VST3 host hands over its controllers and its notes in two lists, and
    /// a note-off arrives before the controllers at its frame. So a bend, a
    /// pressure or a timbre there is for the channel's next note, and the
    /// note that ends keeps the values from before that frame.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi::{Centred, Channel, Group, Key, Message, NoteOn, NoteTracker};
    ///
    /// // A note on member channel 2, which the channel bends by half of its 48
    /// // semitones.
    /// let mut notes = NoteTracker::new(15).with_mpe();
    /// let (group, channel) = (Group::FIRST, Channel::number(2));
    /// let mut a4 = NoteOn::new(Key::A4, 1.0);
    /// a4.channel = channel;
    /// notes.handle(&Message::NoteOn(a4), |_| {});
    /// let value = Centred::new(0.5);
    /// notes.handle(&Message::Bend { group, channel, value }, |_| {});
    /// let note = notes.held().next().expect("the note");
    /// assert_eq!(note.expression().pitch.semitones(), 69.0 + 24.0);
    /// ```
    #[must_use]
    pub fn with_mpe(mut self) -> Self {
        for group in (0..16).map(Group::from_wire) {
            let channels = &mut self.shared.channels;
            reset_bend_ranges(channels, group, Zones::LOWER_15, Channel::FIRST);
        }
        self.shared.mpe = Some([Zones::LOWER_15; 16]);
        self
    }

    /// Follows a message, and calls `report` with each thing that it does to
    /// a note.
    ///
    /// Most messages report nothing, but one such as the sustain pedal coming
    /// up can release many notes. `report` can't reach the tracker, so a
    /// plugin asks which notes are [`held`](Self::held) once `handle` returns.
    ///
    /// Thread: audio. It allocates nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi::controller::number;
    /// use hapto_midi::{Channel, Group, Key, Message, NoteEvent, NoteOn, NoteTracker};
    ///
    /// let pedal = |value| Message::Control {
    ///     group: Group::FIRST,
    ///     channel: Channel::FIRST,
    ///     controller: number::SUSTAIN,
    ///     value,
    /// };
    /// let a4 = NoteOn::new(Key::A4, 1.0);
    /// let mut notes = NoteTracker::new(16);
    /// let mut log = Vec::new();
    /// for message in [
    ///     pedal(1.0),
    ///     Message::NoteOn(a4),
    ///     // The pedal holds the note, so it is released when the pedal comes up.
    ///     Message::NoteOff(a4.off(0.5)),
    ///     pedal(0.0),
    /// ] {
    ///     notes.handle(&message, |event| {
    ///         log.push(match event {
    ///             NoteEvent::Start { .. } => "start",
    ///             NoteEvent::KeyUp { .. } => "key up",
    ///             NoteEvent::Release { .. } => "release",
    ///             NoteEvent::Cut { .. } => "cut",
    ///         });
    ///     });
    /// }
    /// assert_eq!(log, ["start", "key up", "release"]);
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn handle(&mut self, message: &Message<'_>, mut report: impl FnMut(NoteEvent<'_>)) {
        let report = &mut report;
        match *message {
            Message::NoteOn(on) => {
                let sostenuto = self.strike_again(&on, report);
                self.start(on, sostenuto, report);
            }
            Message::NoteOff(off) => self.end(off, report),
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
            } => self.shared.channels.of_mut(group, channel).bend = value,
            Message::BendRange {
                group,
                channel,
                semitones,
            } => self.bend_range(group, channel, semitones),
            Message::Pressure {
                group,
                channel,
                value,
            } => self.shared.channels.of_mut(group, channel).pressure = value,
            Message::Registered {
                group,
                channel,
                bank: 0,
                index,
                value,
            } => self.registered(group, channel, index, value, report),
            Message::Control {
                group,
                channel,
                controller,
                value,
            } => self.control(group, channel, controller, value, report),
            _ => {}
        }
    }

    /// Returns the notes that a key or a pedal holds, oldest first.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi::{Key, Message, NoteOn, NoteTracker};
    ///
    /// let mut notes = NoteTracker::new(16);
    /// let middle_c = Key::C4;
    /// for key in [Key::A4, middle_c] {
    ///     notes.handle(&Message::NoteOn(NoteOn::new(key, 1.0)), |_| {});
    /// }
    /// // An arpeggiator steps through the notes in the order they were played.
    /// let at = |step: usize| {
    ///     let count = notes.held().count().max(1);
    ///     notes.held().nth(step % count).map(|note| note.on.key)
    /// };
    /// assert_eq!([0, 1, 2].map(at), [Key::A4, middle_c, Key::A4].map(Some));
    /// ```
    pub fn held(&self) -> impl DoubleEndedIterator<Item = TrackedNote<'_>> {
        Held {
            notes: self,
            after: 0,
            before: u64::MAX,
        }
    }

    /// Returns every note tracked, held or released, in no particular order.
    pub fn notes(&self) -> impl Iterator<Item = TrackedNote<'_>> {
        (0..self.slots.len()).filter_map(|index| self.at(index))
    }

    /// Returns the note with this id, held or released, or `None` once the
    /// tracker has dropped it.
    pub fn get(&self, id: TrackedId) -> Option<TrackedNote<'_>> {
        self.at(id.index).filter(|note| note.id == id)
    }

    fn at(&self, index: usize) -> Option<TrackedNote<'_>> {
        let note = self.slots.get(index)?.as_ref()?;
        Some(TrackedNote::new(index, note, &self.shared))
    }

    /// Drops each note for which `keep` returns `false`, such as one whose
    /// sound has ended.
    ///
    /// Nothing reports the end of a note dropped. One dropped with its key
    /// down is no longer held, so a plugin that plays the notes held, or
    /// reads the [`dampers`](Self::dampers), drops only released ones.
    ///
    /// Thread: audio. It allocates nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi::{Key, Message, NoteEvent, NoteOn, NoteTracker};
    ///
    /// /// A voice of an engine's own, which fades from its start.
    /// #[derive(Clone, Copy, Default)]
    /// struct Pluck {
    ///     level: f32,
    /// }
    ///
    /// // A voice for each place in the tracker.
    /// let mut notes = NoteTracker::new(8);
    /// let mut voices = [Pluck::default(); 8];
    /// notes.handle(&Message::NoteOn(NoteOn::new(Key::A4, 1.0)), |event| {
    ///     if let NoteEvent::Start { note } = event {
    ///         voices[note.id.index()].level = note.on.velocity;
    ///     }
    /// });
    /// // Each block, a voice plays its note until it goes quiet.
    /// let mut play = || {
    ///     notes.retain(|note| {
    ///         let voice = &mut voices[note.id.index()];
    ///         voice.level *= 0.5;
    ///         voice.level > 0.1
    ///     });
    ///     notes.notes().count()
    /// };
    /// assert_eq!([play(), play(), play(), play()], [1, 1, 1, 0]);
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn retain(&mut self, mut keep: impl FnMut(TrackedNote<'_>) -> bool) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let Some(note) = slot else {
                continue;
            };
            if !keep(TrackedNote::new(index, note, &self.shared)) {
                *slot = None;
            }
        }
    }

    /// Returns each key's damper, by the key's number, on the scale of
    /// [`Expression::damper`](super::Expression::damper), from 0 while it's
    /// off the string to 1 when it rests on it.
    ///
    /// The sustain pedal that is furthest down, on any channel, lifts every
    /// key's damper, so that a string with no note rings in sympathy with the
    /// others. A key that is down, or that the sostenuto pedal holds, keeps
    /// its own damper off the string.
    ///
    /// A plugin that plays its channels apart has a tracker for each. A damper
    /// moves with no event of its own, so a plugin reads them again for each
    /// span of its block.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi::controller::number;
    /// use hapto_midi::{Channel, Group, Key, Message, NoteOn, NoteTracker};
    ///
    /// // A piano with middle C held and nothing played on A4.
    /// let mut notes = NoteTracker::new(128);
    /// let middle_c = Key::C4;
    /// notes.handle(&Message::NoteOn(NoteOn::new(middle_c, 1.0)), |_| {});
    /// let dampers = notes.dampers();
    /// assert_eq!([dampers[60], dampers[69]], [0.0, 1.0]);
    ///
    /// // Half pedal lifts A4's damper half way.
    /// let half_pedal = Message::Control {
    ///     group: Group::FIRST,
    ///     channel: Channel::FIRST,
    ///     controller: number::SUSTAIN,
    ///     value: 0.5,
    /// };
    /// notes.handle(&half_pedal, |_| {});
    /// let dampers = notes.dampers();
    /// assert_eq!([dampers[60], dampers[69]], [0.0, 0.5]);
    /// ```
    pub fn dampers(&self) -> [f32; 128] {
        let channels = self.shared.channels.iter();
        let depths = channels.map(|channel| channel.read(controller::SUSTAIN).depth());
        let lift = depths.fold(0.0, f32::max);
        let mut dampers = [1.0 - lift; 128];
        let notes = self.slots.iter().flatten();
        for note in notes.filter(|note| note.is_held()) {
            if let Some(damper) = dampers.get_mut(usize::from(note.on.key.wire())) {
                // The pedals' lift is already in, so this one adds none.
                *damper = damper.min(note.damper(|| Pedal::UP));
            }
        }
        dampers
    }

    /// Drops every note at once, with no event, and lets go of what a
    /// performance leaves held or bent, for a processor's reset after a host
    /// stops processing.
    ///
    /// - **It clears** each channel's bend, its pressure and its four pedals
    ///   (64 to 67), and every key's per-note bend.
    /// - **It keeps** what a sender sets once and doesn't send again: the
    ///   bend ranges, fine and coarse tuning, volume, pan, the sound
    ///   controllers, the MPE zones, and each key's other per-note
    ///   controllers, such as a tuning sent as per-note pitch or a drum kit's
    ///   pan for each key.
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
    /// use hapto_midi::{Key, Message, NoteOn, NoteTracker};
    ///
    /// let mut notes = NoteTracker::new(16);
    /// notes.handle(&Message::NoteOn(NoteOn::new(Key::A4, 1.0)), |_| {});
    /// // The host stops processing with the key still down.
    /// notes.reset();
    /// assert_eq!(notes.held().count(), 0);
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn reset(&mut self) {
        self.slots.fill(None);
        for channel in self.shared.channels.iter_mut() {
            channel.rest();
        }
        self.keys.centre_bends();
    }

    /// Damps for good the notes of `on`'s key that it no longer holds, because
    /// it is struck again, and releases those that a pedal held. Returns
    /// whether the sostenuto pedal holds the key.
    fn strike_again(&mut self, on: &NoteOn, report: &mut impl FnMut(NoteEvent<'_>)) -> bool {
        let mut sostenuto = false;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(note) = slot
                && !matches!(note.hold, Hold::Key)
                && note.on.key == on.key
                && note.is_on(on.group, on.channel)
            {
                let held = std::mem::replace(&mut note.hold, Hold::Struck);
                if let Hold::Pedal(off) = held {
                    sostenuto |= note.sostenuto;
                    let note = TrackedNote::new(index, note, &self.shared);
                    report(NoteEvent::Release { note, off });
                }
            }
        }
        sostenuto
    }

    /// Starts a note, which takes the sostenuto pedal's hold from a note that
    /// its key let go, so that the key rings on while the pedal stays down.
    fn start(&mut self, on: NoteOn, sostenuto: bool, report: &mut impl FnMut(NoteEvent<'_>)) {
        let place = Place {
            group: on.group,
            channel: on.channel,
            key: on.key,
        };
        let mut own = match on.id.is_hosts() {
            true => NoteControls::NEW,
            false => self.keys.get(place).copied().unwrap_or(NoteControls::NEW),
        };
        // A pitch that the note-on carries is newer than its key's.
        if on.attribute.semitones().is_some() {
            own.pitch = None;
        }
        let Some(index) = place_for_new_note(&self.slots) else {
            return;
        };
        let Some(slot) = self.slots.get_mut(index) else {
            return;
        };
        if let Some(note) = slot {
            let note = TrackedNote::new(index, note, &self.shared);
            report(NoteEvent::Cut { note });
        }
        self.clock = self.clock.wrapping_add(1);
        let note = slot.insert(Sounding {
            on,
            hold: Hold::Key,
            sostenuto,
            detached: false,
            started: self.clock,
            own,
            kept: None,
        });
        let note = TrackedNote::new(index, note, &self.shared);
        report(NoteEvent::Start { note });
    }

    fn end(&mut self, off: NoteOff, report: &mut impl FnMut(NoteEvent<'_>)) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(note) = slot
                && note.hold == Hold::Key
                && (note.on.id, note.on.key) == (off.id, off.key)
                && note.is_on(off.group, off.channel)
            {
                report(note.key_up(index, off, &self.shared));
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
}

/// The notes held that started between two others, oldest first.
struct Held<'a> {
    notes: &'a NoteTracker,
    after: u64,
    before: u64,
}

impl<'a> Held<'a> {
    fn rest(&self) -> impl Iterator<Item = TrackedNote<'a>> + use<'a> {
        let left = self.after.saturating_add(1)..self.before;
        let held = self.notes.notes().filter(TrackedNote::is_held);
        held.filter(move |note| left.contains(&note.id.started))
    }
}

impl<'a> Iterator for Held<'a> {
    type Item = TrackedNote<'a>;

    fn next(&mut self) -> Option<TrackedNote<'a>> {
        let note = self.rest().min_by_key(|note| note.id.started)?;
        self.after = note.id.started;
        Some(note)
    }
}

impl DoubleEndedIterator for Held<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let note = self.rest().max_by_key(|note| note.id.started)?;
        self.before = note.id.started;
        Some(note)
    }
}
