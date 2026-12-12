//! What a tracker reports of its notes.

use std::fmt;

use super::note::{Hold, Shared, Sounding};
use crate::message::{NoteOff, NoteOn};
use crate::voices::expression::{Expression, Sources};

/// What a message did to a note, which
/// [`NoteTracker::handle`](super::NoteTracker::handle) reports.
///
/// # Examples
///
/// ```
/// use hapto_midi::{Key, Message, NoteEvent, NoteOn, NoteTracker};
///
/// /// What an engine's voice does.
/// #[derive(Debug, Clone, Copy, PartialEq)]
/// enum Voice {
///     Idle,
///     Sounding,
///     Fading,
/// }
///
/// // A voice for each place in the tracker.
/// let mut notes = NoteTracker::new(4);
/// let mut voices = [Voice::Idle; 4];
/// let a4 = NoteOn::new(Key::A4, 1.0);
/// for message in [Message::NoteOn(a4), Message::NoteOff(a4.off(0.5))] {
///     notes.handle(&message, |event| match event {
///         NoteEvent::Start { note } => voices[note.id.index()] = Voice::Sounding,
///         // A pedal holds the note, so it sounds on.
///         NoteEvent::KeyUp { .. } => {}
///         NoteEvent::Release { note, .. } => voices[note.id.index()] = Voice::Fading,
///         NoteEvent::Cut { note } => voices[note.id.index()] = Voice::Idle,
///     });
/// }
/// assert_eq!(voices[0], Voice::Fading);
/// ```
#[derive(Debug, Clone, Copy)]
pub enum NoteEvent<'a> {
    /// A note started.
    Start {
        /// The note.
        note: TrackedNote<'a>,
    },
    /// A note's key came up while a pedal holds the note, so its release
    /// comes later.
    KeyUp {
        /// The note.
        note: TrackedNote<'a>,
        /// Its note-off.
        off: NoteOff,
    },
    /// A note was released, so neither its key nor a pedal holds it any more.
    Release {
        /// The note.
        note: TrackedNote<'a>,
        /// Its note-off, which came earlier if a pedal held the note since.
        off: NoteOff,
    },
    /// A note, held or released, ended at once, because All Sound Off came or
    /// a new note takes its place.
    Cut {
        /// The note, which the tracker drops.
        note: TrackedNote<'a>,
    },
}

/// A note that a [`NoteTracker`](super::NoteTracker) tracks.
///
/// # Examples
///
/// ```
/// use hapto_midi::{Channel, Group, Key, Message, NoteOn, NoteTracker};
///
/// let mut notes = NoteTracker::new(16);
/// let a4 = NoteOn::new(Key::A4, 1.0);
/// notes.handle(&Message::NoteOn(a4), |_| {});
/// let (group, channel) = (Group::FIRST, Channel::FIRST);
/// notes.handle(&Message::Pressure { group, channel, value: 0.5 }, |_| {});
///
/// let note = notes.held().next().expect("the note");
/// assert_eq!(note.on.key, Key::A4);
/// let expression = note.expression();
/// assert_eq!((expression.pitch.hz(), expression.pressure), (440.0, 0.5));
/// ```
#[derive(Clone, Copy)]
pub struct TrackedNote<'a> {
    /// The note's id in its tracker.
    pub id: TrackedId,
    /// The note-on that started it.
    pub on: &'a NoteOn,
    note: &'a Sounding,
    shared: &'a Shared,
}

impl<'a> TrackedNote<'a> {
    pub(super) fn new(index: usize, note: &'a Sounding, shared: &'a Shared) -> Self {
        TrackedNote {
            id: note.id(index),
            on: &note.on,
            note,
            shared,
        }
    }

    /// Returns what the note plays at now, held or released.
    pub fn expression(&self) -> Expression<'a> {
        let (group, channel) = (self.on.group, self.on.channel);
        let damper = self.note.damper(|| self.shared.sustain(group, channel));
        let (channel, master) = self.shared.sources(group, channel);
        let sources = Sources {
            own: &self.note.own,
            channel,
            kept: self.note.kept.as_ref(),
            master,
        };
        Expression::of(self.on, sources, &self.shared.tuning, damper)
    }

    /// Returns whether the note's key or a pedal holds it.
    pub fn is_held(&self) -> bool {
        self.note.hold != Hold::Released
    }

    /// Returns whether the note's key is down.
    pub fn is_key_down(&self) -> bool {
        self.note.hold == Hold::Key
    }
}

impl fmt::Debug for TrackedNote<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TrackedNote")
            .field("id", &self.id)
            .field("on", &self.on)
            .field("held", &self.is_held())
            .finish_non_exhaustive()
    }
}

/// A tracked note's id, which its [`NoteTracker`](super::NoteTracker) gives
/// to no other note.
///
/// A host may reuse a [`NoteId`](crate::NoteId) while the note that it named
/// still sounds, so a plugin tells its notes apart by this id.
///
/// # Examples
///
/// ```
/// use hapto_midi::{Key, Message, NoteEvent, NoteId, NoteOn, NoteTracker, TrackedId};
///
/// // A host gives two notes one id.
/// let a4 = NoteOn::new(Key::A4, 1.0).with_id(NoteId::hosts(7));
/// let mut notes = NoteTracker::new(16);
/// let mut started: Vec<TrackedId> = Vec::new();
/// for message in [
///     Message::NoteOn(a4),
///     Message::NoteOff(a4.off(0.5)),
///     Message::NoteOn(a4),
/// ] {
///     notes.handle(&message, |event| {
///         if let NoteEvent::Start { note } = event {
///             started.push(note.id);
///         }
///     });
/// }
/// assert_ne!(started[0], started[1]);
/// let is_held = |id| notes.get(id).is_some_and(|note| note.is_held());
/// assert_eq!([is_held(started[0]), is_held(started[1])], [false, true]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrackedId {
    pub(super) index: usize,
    pub(super) started: u64,
}

impl TrackedId {
    /// Returns the note's place in its tracker, which is below the tracker's
    /// room, for indexing a table of voices.
    ///
    /// No two notes have one place at the same time, but a new note may take
    /// the place of one that the tracker dropped.
    pub const fn index(self) -> usize {
        self.index
    }
}
