//! What a channel's controllers do to its notes: the pedals, the channel
//! mode messages, the registered controllers and MPE's zones.

use super::note::Hold;
use super::{NoteEvent, NoteTracker, TrackedNote, notes_mut, reset_bend_ranges};
use crate::controller::{self, ControllerValue, number};
use crate::values::{Centred, Channel, Group};
use crate::voices::mpe::Zones;
use crate::voices::state::Kept;

impl NoteTracker {
    /// Sets the bend range of `channel` or, on an MPE member channel, of
    /// every member of its zone, since MPE keeps one range for a zone's
    /// members.
    pub(super) fn bend_range(&mut self, group: Group, channel: Channel, semitones: f32) {
        let zones = self
            .shared
            .mpe
            .as_ref()
            .and_then(|mpe| mpe.get(group.index()));
        if let Some(&zones) = zones
            && let Some(master) = zones.master(channel)
        {
            for member in zones.members(master) {
                self.shared.channels.of_mut(group, member).bend_range = semitones;
            }
        } else {
            self.shared.channels.of_mut(group, channel).bend_range = semitones;
        }
    }

    pub(super) fn registered(
        &mut self,
        group: Group,
        channel: Channel,
        index: u8,
        value: f32,
        report: &mut impl FnMut(NoteEvent<'_>),
    ) {
        // The MPE Configuration Message, whose top 7 data bits are the count
        // of member channels.
        if index == 6
            && let Some(zones) = self
                .shared
                .mpe
                .as_mut()
                .and_then(|mpe| mpe.get_mut(group.index()))
        {
            let members = (value * 128.0).floor().clamp(0.0, 15.0) as u8;
            let old = *zones;
            if zones.configure(channel, members) {
                let new = *zones;
                // The ranges reset after the notes end, so a note on a member
                // channel that the change releases keeps its bend at the range
                // it sounded at.
                self.end_changed_zone(group, old, new, report);
                reset_bend_ranges(&mut self.shared.channels, group, new, channel);
            }
            return;
        }
        let state = self.shared.channels.of_mut(group, channel);
        match index {
            // A semitone each way.
            1 => state.fine = Centred::from_unit(value).get(),
            // Whole semitones in the top 7 bits, with 64 for none. The bits
            // below them are undefined.
            2 => state.coarse = (value * 128.0).floor().min(127.0) - 64.0,
            // Semitones in 7.25 fixed point, so the top 7 bits are whole ones.
            7 => state.note_bend_range = value * 128.0,
            _ => {}
        }
    }

    pub(super) fn control(
        &mut self,
        group: Group,
        channel: Channel,
        controller: u8,
        value: f32,
        report: &mut impl FnMut(NoteEvent<'_>),
    ) {
        let state = self.shared.channels.of_mut(group, channel);
        let held = state.read(controller::SOSTENUTO).is_down();
        state.set_control(controller, value);
        let holds = state.read(controller::SOSTENUTO).is_down();
        match controller {
            number::SUSTAIN => self.pedal_up(group, channel, report),
            number::SOSTENUTO if holds && !held => self.catch(group, channel),
            number::SOSTENUTO if held && !holds => {
                self.let_go(group, channel);
                self.pedal_up(group, channel, report);
            }
            number::ALL_SOUND_OFF => self.all_sound_off(group, channel, report),
            number::RESET_ALL_CONTROLLERS => self.reset_controllers(group, channel, report),
            // All Notes Off, and the mode messages, which end notes too.
            number::ALL_NOTES_OFF..=127 => self.all_notes_off(group, channel, report),
            _ => {}
        }
    }

    /// Ends every note on the channel at once, with no release.
    fn all_sound_off(
        &mut self,
        group: Group,
        channel: Channel,
        report: &mut impl FnMut(NoteEvent<'_>),
    ) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(note) = slot.take_if(|note| self.shared.reaches(group, channel, note)) {
                let note = TrackedNote::new(index, &note, &self.shared);
                report(NoteEvent::Cut { note });
            }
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
    fn end_changed_zone(
        &mut self,
        group: Group,
        old: Zones,
        new: Zones,
        report: &mut impl FnMut(NoteEvent<'_>),
    ) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(note) = slot
                && note.on.group == group
                && old.changes(new, note.on.channel)
            {
                let off = match note.hold {
                    Hold::Key => {
                        // A note on a member channel keeps what the channel
                        // had, as at its note-off, so the channel's next note
                        // doesn't move its tail.
                        if old.master(note.on.channel).is_some() {
                            let channel = self.shared.channels.of(group, note.on.channel);
                            note.kept = Some(Kept::of(channel));
                        }
                        note.on.off(0.5)
                    }
                    Hold::Pedal(off) => off,
                    Hold::Released | Hold::Struck => continue,
                };
                note.sostenuto = false;
                report(note.release(index, off, &self.shared));
            }
        }
        for channel in (0..16).map(Channel::from_wire) {
            let master = new.master(channel);
            if old.master(channel) != master {
                let state = self.shared.channels.of_mut(group, channel);
                state.rest();
                if master.is_none() {
                    state.bend_range = 2.0;
                }
            }
        }
    }

    /// Releases the notes on the channel whose keys are up and that no
    /// pedal holds any more.
    fn pedal_up(&mut self, group: Group, channel: Channel, report: &mut impl FnMut(NoteEvent<'_>)) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(note) = slot
                && let Hold::Pedal(off) = note.hold
                && self.shared.reaches(group, channel, note)
                && !note.pedal_holds(self.shared.sustain(group, note.on.channel))
            {
                report(note.release(index, off, &self.shared));
            }
        }
    }

    /// Marks the notes whose keys are down as held, because the sostenuto
    /// pedal went down.
    fn catch(&mut self, group: Group, channel: Channel) {
        for note in notes_mut(&mut self.slots) {
            if note.hold == Hold::Key && self.shared.reaches(group, channel, note) {
                note.sostenuto = true;
            }
        }
    }

    /// Lets go of the notes, because the sostenuto pedal came up.
    fn let_go(&mut self, group: Group, channel: Channel) {
        for note in notes_mut(&mut self.slots) {
            if self.shared.reaches(group, channel, note) {
                note.sostenuto = false;
            }
        }
    }

    /// Ends every note on the channel whose key is held, as its note-off
    /// would at MIDI's default note-off velocity, but a pedal still holds
    /// the notes it holds.
    fn all_notes_off(
        &mut self,
        group: Group,
        channel: Channel,
        report: &mut impl FnMut(NoteEvent<'_>),
    ) {
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if let Some(note) = slot
                && note.hold == Hold::Key
                && self.shared.reaches(group, channel, note)
            {
                let off = note.on.off(0.5);
                report(note.key_up(index, off, &self.shared));
            }
        }
    }

    /// Acts on Reset All Controllers as MIDI 1.0's recommended practice says.
    ///
    /// The bend, the channel's and its notes' pressure, the modulation wheel,
    /// expression and the four pedals return to their defaults. Volume, pan,
    /// the sound controllers, the ranges and the tunings stay, and so do
    /// MIDI 2.0's per-note controllers other than pressure.
    fn reset_controllers(
        &mut self,
        group: Group,
        channel: Channel,
        report: &mut impl FnMut(NoteEvent<'_>),
    ) {
        let state = self.shared.channels.of_mut(group, channel);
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
        self.pedal_up(group, channel, report);
    }
}
