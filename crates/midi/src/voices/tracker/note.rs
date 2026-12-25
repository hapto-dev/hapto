//! A tracked note, what holds it, and the state that all notes share.

use super::{NoteEvent, TrackedId, TrackedNote};
use crate::controller;
use crate::message::{NoteKey, NoteOff, NoteOn};
use crate::values::{Channel, Group, Pedal};
use crate::voices::mpe::{Mpe, master_of};
use crate::voices::state::{ChannelState, Channels, Kept, NoteControls};
use crate::voices::tuning::Tuning;

/// A note, as the tracker keeps it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sounding {
    pub(super) on: NoteOn,
    pub(super) hold: Hold,
    /// Whether the sostenuto pedal caught the note as the pedal went down.
    pub(super) sostenuto: bool,
    /// Whether per-note management detached the note from its key, so that a
    /// message that names no note leaves it as it is.
    pub(super) detached: bool,
    /// The tracker's clock at the note-on, which no other note has.
    pub(super) started: u64,
    pub(super) own: NoteControls,
    /// What a note on an MPE member channel kept of its channel at its
    /// note-off, or `None` before then and for a note on any other channel.
    pub(super) kept: Option<Kept>,
}

/// What still holds a note.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Hold {
    /// Its key is down.
    Key,
    /// Its key is up and a pedal holds it, with the note-off kept for the
    /// release.
    Pedal(NoteOff),
    /// Nothing, and its release has been reported. A pedal pressed again
    /// still lifts its damper.
    Released,
    /// Nothing, and its release has been reported, because its key was struck
    /// again. No pedal lifts its damper.
    Struck,
}

impl Sounding {
    /// Returns the note's id, given its place in the tracker.
    pub(super) fn id(&self, index: usize) -> TrackedId {
        TrackedId {
            index,
            started: self.started,
        }
    }

    /// Returns whether the note's key or a pedal holds it.
    pub(super) fn is_held(&self) -> bool {
        matches!(self.hold, Hold::Key | Hold::Pedal(_))
    }

    pub(super) fn is_on(&self, group: Group, channel: Channel) -> bool {
        self.on.group == group && self.on.channel == channel
    }

    /// Returns whether a note's own message for `key` is for this note. With
    /// an id, it's for a note on the key that the id names. Without one, it's
    /// for every note on the key that its host doesn't name and per-note
    /// management hasn't detached.
    pub(super) fn takes(&self, key: &NoteKey) -> bool {
        if !self.is_on(key.group, key.channel) || self.on.key != key.key {
            return false;
        }
        match key.id {
            Some(id) => self.on.id == id,
            None => !self.on.id.is_hosts() && !self.detached,
        }
    }

    /// Returns the note's rank when a place must be taken, lowest first.
    pub(super) fn rank(&self) -> (u8, u64) {
        let hold = match self.hold {
            Hold::Released | Hold::Struck => 1,
            Hold::Pedal(_) => 2,
            Hold::Key => 3,
        };
        (hold, self.started)
    }

    /// Returns the note's damper, given its sustain pedal.
    ///
    /// It calls `sustain` only for a note whose key is up and that the
    /// sostenuto pedal doesn't hold, because rendering reads every note's
    /// damper in every block, and most notes are held by their keys.
    pub(super) fn damper(&self, sustain: impl FnOnce() -> Pedal) -> f32 {
        match self.hold {
            Hold::Key => 0.0,
            Hold::Struck => 1.0,
            _ if self.sostenuto => 0.0,
            _ => 1.0 - sustain().depth(),
        }
    }

    /// Returns whether a pedal holds the note once its key is up, given its
    /// `sustain` pedal.
    pub(super) fn pedal_holds(&self, sustain: Pedal) -> bool {
        self.sostenuto || sustain.is_down()
    }

    /// Lets go of the note's key with `off` as its note-off, so that a pedal
    /// holds it or it is released, and returns the event that reports it.
    ///
    /// A note on an MPE member channel keeps its channel's bend, pressure and
    /// timbre from here on, because MPE gives the channel to the next note
    /// once a note-off has come, while a pedal may still hold this one.
    pub(super) fn key_up<'a>(
        &'a mut self,
        index: usize,
        off: NoteOff,
        shared: &'a Shared,
    ) -> NoteEvent<'a> {
        let (group, channel) = (self.on.group, self.on.channel);
        if master_of(shared.mpe.as_ref(), group, channel).is_some() {
            self.kept = Some(Kept::of(shared.channels.of(group, channel)));
        }
        if self.pedal_holds(shared.sustain(group, channel)) {
            self.hold = Hold::Pedal(off);
            let note = TrackedNote::new(index, self, shared);
            NoteEvent::KeyUp { note, off }
        } else {
            self.release(index, off, shared)
        }
    }

    /// Releases the note, and returns the event that reports it.
    pub(super) fn release<'a>(
        &'a mut self,
        index: usize,
        off: NoteOff,
        shared: &'a Shared,
    ) -> NoteEvent<'a> {
        self.hold = Hold::Released;
        let note = TrackedNote::new(index, self, shared);
        NoteEvent::Release { note, off }
    }
}

/// The state that all of a tracker's notes share.
#[derive(Debug)]
pub(super) struct Shared {
    pub(super) channels: Channels,
    pub(super) tuning: Tuning,
    /// Each group's MPE zones, or `None` while MPE is off.
    pub(super) mpe: Option<Mpe>,
}

impl Shared {
    /// Returns a channel's state and, in an MPE zone, its master's.
    pub(super) fn sources(
        &self,
        group: Group,
        channel: Channel,
    ) -> (&ChannelState, Option<&ChannelState>) {
        let master = master_of(self.mpe.as_ref(), group, channel);
        (
            self.channels.of(group, channel),
            master.map(|master| self.channels.of(group, master)),
        )
    }

    /// Returns a channel's sustain pedal or its zone master's, whichever is
    /// further down.
    // Inlined, because a move of the pedal calls it for each note that it
    // holds.
    #[inline]
    pub(super) fn sustain(&self, group: Group, channel: Channel) -> Pedal {
        let (own, master) = self.sources(group, channel);
        let own = own.read(controller::SUSTAIN);
        match master.map(|master| master.read(controller::SUSTAIN)) {
            Some(zone) if zone.depth() > own.depth() => zone,
            _ => own,
        }
    }

    /// Returns whether a message on `channel` of `group` reaches `note`, from
    /// the note's own channel or, with MPE on, its zone's master.
    pub(super) fn reaches(&self, group: Group, channel: Channel, note: &Sounding) -> bool {
        note.on.group == group
            && (note.on.channel == channel
                || master_of(self.mpe.as_ref(), group, note.on.channel) == Some(channel))
    }
}
