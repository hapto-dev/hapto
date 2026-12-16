//! The MIDI Message Report that a processor writes its state into, and
//! where each message goes in it.

use hapto_ci::{ReportKinds, ReportRequest};
use hapto_midi::{Channel, Group, Message, MidiOut};
use hapto_ump::{ChannelMessage, Event, EventList, MessageType};

/// What a processor reports of its state for MIDI-CI's MIDI Message Report,
/// which [`Processor::report`](crate::Processor::report) writes.
///
/// The processor sends the messages that would set another device to its
/// state, in any order. The report keeps a message only of a kind in
/// [`kinds`](Self::kinds), on a channel that [`covers`](Self::covers)
/// accepts, or a system message on a group that
/// [`covers_group`](Self::covers_group) accepts, and drops the rest as the
/// processor sends them, so only what the report keeps takes its room. Each
/// message reports this kind:
///
/// | Message | Kind |
/// | --- | --- |
/// | [`Message::NoteOn`] | [`ReportKinds::NOTES`] |
/// | [`Message::NotePressure`] | [`ReportKinds::POLY_PRESSURE`] |
/// | [`Message::NoteBend`] | [`ReportKinds::NOTE_PITCH_BEND`] |
/// | [`Message::NotePitch`], [`Message::NoteControl`] | [`ReportKinds::NOTE_REGISTERED`] |
/// | [`Message::NoteAssignable`] | [`ReportKinds::NOTE_ASSIGNABLE`] |
/// | [`Message::Bend`] | [`ReportKinds::PITCH_BEND`] |
/// | [`Message::Control`] | [`ReportKinds::CONTROL_CHANGE`] |
/// | [`Message::BendRange`], [`Message::Registered`] | [`ReportKinds::REGISTERED`] |
/// | [`Message::Assignable`] | [`ReportKinds::ASSIGNABLE`] |
/// | [`Message::Program`] | [`ReportKinds::PROGRAM`] |
/// | [`Message::Pressure`] | [`ReportKinds::CHANNEL_PRESSURE`] |
///
/// The report drops these:
///
/// - a note-off, because the engine sends one after each note-on, at the end
///   of the note's channel
/// - per-note management, a relative controller and a SysEx, which hold no
///   state that a report carries
/// - bank select (0 and 32), which a program change carries, and data entry
///   (6 and 38) and the parameter numbers (98 to 101), which a registered or
///   an assignable controller carries, as MIDI-CI asks of a report
/// - All Sound Off (120), Reset All Controllers (121) and All Notes Off (123),
///   which act rather than hold a value
///
/// The engine sends what the report keeps in the order that MIDI-CI gives:
///
/// - each group's system messages first, then each channel's messages before
///   the next channel's, and on a channel the kinds in the order of their
///   bits
/// - control changes 0 to 63 in the order sent, so a processor that reads 32
///   to 63 as the low bytes of 0 to 31 sends each high byte followed by its
///   low byte, and one that doesn't sends them by number, as MIDI-CI asks of
///   each. Then 64 to 127 by number.
/// - the rest of a kind in the order sent
///
/// The processor sends what it holds now: the controllers that it read,
/// each note that it holds with its velocity and attribute as they came, the
/// program with its bank, and of the mode messages only the current mode's,
/// one of Omni Off (124) and Omni On (125) and one of Mono On (126), with its
/// number of channels, and Poly On (127). [`is_full`](Self::is_full) says
/// whether it sends every controller or only those away from their defaults.
///
/// A report goes out whole in one block, so what it keeps must fit the
/// replies' room, as [`Processor::report`](crate::Processor::report) says.
///
/// # Examples
///
/// A test of what a synth reports, through the list that its report fills:
///
/// ```
/// use hapto_host::ci::{Address, ReportKinds, ReportRequest, report};
/// use hapto_host::midi::{Channel, Group, Key, Message, NoteOn};
/// use hapto_host::{EventList, MidiReport};
///
/// let kinds = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
/// let request = ReportRequest::new(Address::Channel(1), report::CHANGED, kinds);
/// let mut sent = EventList::with_capacity(8);
/// let mut report = MidiReport::new(&request, &mut sent);
/// let channel = Channel::number(2);
/// assert!(report.covers(Group::FIRST, channel));
/// assert!(!report.covers(Group::FIRST, Channel::number(3)));
/// assert!(!report.is_full(), "a report of what changed");
/// report.send(Message::Control { group: Group::FIRST, channel, controller: 7, value: 0.5 });
/// let mut note = NoteOn::new(Key::A4, 0.75);
/// note.channel = channel;
/// report.send(note);
/// // A channel that the report doesn't cover, and a kind that it doesn't
/// // ask for, take no room.
/// report.send(Message::Control { group: Group::FIRST, channel: Channel::number(3), controller: 7, value: 0.5 });
/// report.send(Message::Pressure { group: Group::FIRST, channel, value: 0.5 });
/// assert_eq!(sent.as_slice().len(), 2);
/// ```
#[derive(Debug)]
pub struct MidiReport<'a> {
    request: ReportRequest,
    out: MidiOut<'a>,
}

impl<'a> MidiReport<'a> {
    /// Returns a report for `request` whose messages go into `packets`.
    ///
    /// The engine makes one for each report. A test makes one to read what
    /// a processor reports: `packets` then holds what the report keeps, as
    /// the engine sends it, apart from the order, the note-offs that the
    /// engine adds, and the null parameter numbers that it adds for a host
    /// that takes MIDI 1.0.
    pub fn new(request: &ReportRequest, packets: &'a mut EventList) -> MidiReport<'a> {
        MidiReport {
            request: *request,
            out: MidiOut::new(packets),
        }
    }

    /// Returns the kinds to report, those that the initiator asked for and
    /// the plugin declares in
    /// [`Plugin::MIDI_REPORT`](crate::Plugin::MIDI_REPORT).
    #[must_use]
    pub fn kinds(&self) -> ReportKinds {
        self.request.kinds
    }

    /// Returns whether to report every controller of the kinds at its value
    /// now, rather than only those away from their defaults.
    ///
    /// A full report covers every controller of the kinds on each channel
    /// that it covers, the notes held, and the per-note controllers of the
    /// notes held and of any key away from its defaults. A report of what
    /// changed covers the controllers and per-note controllers away from
    /// their defaults, and the notes held. Neither covers a key that no note
    /// holds, as the engine sends the notes held alone.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.request.is_full()
    }

    /// Returns whether the report covers `channel` of `group`, so a
    /// processor can skip the channels that it doesn't.
    #[must_use]
    pub fn covers(&self, group: Group, channel: Channel) -> bool {
        self.request.covers(group.wire(), channel.wire())
    }

    /// Returns whether the report covers `group`'s system messages, which it
    /// does only at the function block.
    #[must_use]
    pub fn covers_group(&self, group: Group) -> bool {
        self.request.kinds.system != 0 && self.request.covers_group(group.wire())
    }

    /// Sends `message`, as [`MidiOut::send`] does at frame 0, if the report
    /// keeps it.
    ///
    /// Thread: audio. Allocates nothing.
    pub fn send<'m>(&mut self, message: impl Into<Message<'m>>) {
        let message = message.into();
        let kept = kind_of(&message).is_some_and(|(kind, group, channel)| {
            self.request.kinds.contains(kind) && self.covers(group, channel)
        });
        if kept {
            self.out.send(0, message);
        }
    }

    /// Sends `packet` at frame 0, its words unchanged, if the report keeps
    /// it, for a processor that keeps its own packets or reports a system
    /// message, such as Song Position.
    ///
    /// The report reads MIDI 2.0 channel voice packets and system messages,
    /// and drops any other, such as MIDI 1.0's.
    ///
    /// Thread: audio. Allocates nothing.
    pub fn send_packet(&mut self, packet: Event) {
        if place(&packet, &self.request).is_some() {
            self.out.send_packet(Event {
                offset: 0,
                ..packet
            });
        }
    }
}

/// Returns the kind that `message` reports, with its group and channel, or
/// `None` for a message that no report carries.
fn kind_of(message: &Message<'_>) -> Option<(ReportKinds, Group, Channel)> {
    let kind = match *message {
        Message::NoteOn(_) => ReportKinds::NOTES,
        Message::NotePressure { .. } => ReportKinds::POLY_PRESSURE,
        Message::NoteBend { .. } => ReportKinds::NOTE_PITCH_BEND,
        Message::NotePitch { .. } | Message::NoteControl { .. } => ReportKinds::NOTE_REGISTERED,
        Message::NoteAssignable { .. } => ReportKinds::NOTE_ASSIGNABLE,
        Message::Bend { .. } => ReportKinds::PITCH_BEND,
        Message::Control { controller, .. } if !is_left_out(controller) => {
            ReportKinds::CONTROL_CHANGE
        }
        Message::BendRange { .. } | Message::Registered { .. } => ReportKinds::REGISTERED,
        Message::Assignable { .. } => ReportKinds::ASSIGNABLE,
        Message::Program { .. } => ReportKinds::PROGRAM,
        Message::Pressure { .. } => ReportKinds::CHANNEL_PRESSURE,
        _ => return None,
    };
    Some((kind, message.group(), message.channel()?))
}

/// Returns whether a report leaves out a control change of `controller`:
/// bank select, data entry, the parameter numbers, and the control changes
/// that act rather than hold a value.
const fn is_left_out(controller: u8) -> bool {
    matches!(controller, 0 | 6 | 32 | 38 | 98..=101 | 120 | 121 | 123)
}

/// Where a message goes in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// Its group, 0 to 15.
    pub(crate) group: u8,
    /// 0 for a system message, and one more than the channel for a
    /// channel's.
    pub(crate) lane: u8,
    /// Its kind's rank in MIDI-CI's order, which is its bit in its bitmap,
    /// and 6 more for a note's than for a channel's.
    pub(crate) rank: u8,
    /// What orders it among its kind: a control change's number from 64,
    /// and 0 for any other, which keeps the order sent.
    pub(crate) number: u8,
}

/// The rank of registered controllers, after whose last on a channel a
/// report to MIDI 1.0 sends the null parameter number.
pub(crate) const REGISTERED_RANK: u8 = 2;

/// The rank of assignable controllers, likewise.
pub(crate) const ASSIGNABLE_RANK: u8 = 3;

/// Returns where `event` goes in a report for `request`, or `None` for a
/// packet that the report leaves out.
pub(crate) fn place(event: &Event, request: &ReportRequest) -> Option<Place> {
    let (group, lane, rank, number, kind, covered) = if let Some(voice) = event.channel_voice() {
        let (rank, kind, number) = rank(&voice.message)?;
        let covered = request.covers(voice.group, voice.channel);
        let lane = voice.channel.saturating_add(1);
        (voice.group, lane, rank, number, kind, covered)
    } else if event.message_type() == MessageType::SYSTEM {
        let group = event.group();
        let (rank, system) = match event.words[0] >> 16 & 0xFF {
            0xF1 => (0, ReportKinds::MTC_QUARTER_FRAME),
            0xF2 => (1, ReportKinds::SONG_POSITION),
            0xF3 => (2, ReportKinds::SONG_SELECT),
            _ => return None,
        };
        (group, 0, rank, 0, system, request.covers_group(group))
    } else {
        return None;
    };
    (covered && request.kinds.contains(kind)).then_some(Place {
        group,
        lane,
        rank,
        number,
    })
}

/// Returns a channel's message's rank in MIDI-CI's order, the kind that it
/// reports, and the number that orders it among its kind. `None` for a
/// message that no report carries.
fn rank(message: &ChannelMessage) -> Option<(u8, ReportKinds, u8)> {
    Some(match *message {
        ChannelMessage::PitchBend { .. } => (0, ReportKinds::PITCH_BEND, 0),
        ChannelMessage::ControlChange { controller, .. } if !is_left_out(controller) => {
            let number = if controller < 64 { 0 } else { controller };
            (1, ReportKinds::CONTROL_CHANGE, number)
        }
        ChannelMessage::RegisteredController { .. } => {
            (REGISTERED_RANK, ReportKinds::REGISTERED, 0)
        }
        ChannelMessage::AssignableController { .. } => {
            (ASSIGNABLE_RANK, ReportKinds::ASSIGNABLE, 0)
        }
        ChannelMessage::ProgramChange { .. } => (4, ReportKinds::PROGRAM, 0),
        ChannelMessage::ChannelPressure { .. } => (5, ReportKinds::CHANNEL_PRESSURE, 0),
        ChannelMessage::NoteOn { .. } => (6, ReportKinds::NOTES, 0),
        ChannelMessage::PolyPressure { .. } => (7, ReportKinds::POLY_PRESSURE, 0),
        ChannelMessage::PerNotePitchBend { .. } => (8, ReportKinds::NOTE_PITCH_BEND, 0),
        ChannelMessage::RegisteredPerNoteController { .. } => (9, ReportKinds::NOTE_REGISTERED, 0),
        ChannelMessage::AssignablePerNoteController { .. } => (10, ReportKinds::NOTE_ASSIGNABLE, 0),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
