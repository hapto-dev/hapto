//! Process Inquiry's MIDI Message Report.

use core::ops::BitOr;

use crate::message::sub;
use crate::{Acknowledgement, Address, Body, Message, Muid};

/// The kinds of MIDI message that a MIDI Message Report covers, a bitmap for
/// each part of MIDI (MIDI-CI sections 9.5 and 9.6).
///
/// The inquiry says which kinds the initiator asks for, and the reply's
/// beginning says which the responder will send. The constants name each
/// bit, and [`union`](Self::union) joins them, in a constant too.
///
/// - `system`: bit 0 MIDI Time Code quarter frames, bit 1 Song Position, bit 2
///   Song Select.
/// - `channel`: bit 0 pitch bend, bit 1 control changes, bit 2 registered
///   controllers and RPNs, bit 3 assignable controllers and NRPNs, bit 4
///   program change, bit 5 channel pressure.
/// - `note`: bit 0 notes, bit 1 poly pressure, bit 2 per-note pitch bend, bit
///   3 registered per-note controllers, bit 4 assignable per-note
///   controllers.
///
/// # Examples
///
/// ```
/// use hapto_ci::{Address, Body, Message, Muid, ReportKinds, report};
///
/// // Ask a piano for its control changes, registered controllers, keys held
/// // and their per-note controllers.
/// let kinds = ReportKinds::CONTROL_CHANGE
///     .union(ReportKinds::REGISTERED)
///     .union(ReportKinds::NOTES)
///     .union(ReportKinds::NOTE_REGISTERED);
/// let ask = Body::ReportInquiry { control: report::CHANGED, kinds };
/// let inquiry = Message::new(0, Address::Channel(0), Muid::from_random(1), Muid::from_random(2), ask);
/// let mut bytes = Vec::new();
/// inquiry.write(&mut bytes)?;
/// // A reserved byte sits between the system and the channel bitmaps.
/// assert_eq!(&bytes[13..], &[0x01, 0x00, 0x00, 0x06, 0x09]);
/// # Ok::<(), hapto_ci::WriteError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct ReportKinds {
    /// The system messages.
    pub system: u8,
    /// The channel's controllers.
    pub channel: u8,
    /// The notes and their controllers.
    pub note: u8,
}

impl ReportKinds {
    /// No kind.
    pub const NONE: ReportKinds = ReportKinds::of(0, 0, 0);
    /// Every kind that MIDI-CI defines.
    pub const ALL: ReportKinds = ReportKinds::of(0x07, 0x3F, 0x1F);
    /// MIDI Time Code quarter frames, the eight that give the time.
    pub const MTC_QUARTER_FRAME: ReportKinds = ReportKinds::of(0x01, 0, 0);
    /// Song Position.
    pub const SONG_POSITION: ReportKinds = ReportKinds::of(0x02, 0, 0);
    /// Song Select.
    pub const SONG_SELECT: ReportKinds = ReportKinds::of(0x04, 0, 0);
    /// The channel's pitch bend.
    pub const PITCH_BEND: ReportKinds = ReportKinds::of(0, 0x01, 0);
    /// Control changes.
    pub const CONTROL_CHANGE: ReportKinds = ReportKinds::of(0, 0x02, 0);
    /// Registered controllers, MIDI 1.0's RPNs.
    pub const REGISTERED: ReportKinds = ReportKinds::of(0, 0x04, 0);
    /// Assignable controllers, MIDI 1.0's NRPNs.
    pub const ASSIGNABLE: ReportKinds = ReportKinds::of(0, 0x08, 0);
    /// The program, with its bank.
    pub const PROGRAM: ReportKinds = ReportKinds::of(0, 0x10, 0);
    /// The channel's pressure.
    pub const CHANNEL_PRESSURE: ReportKinds = ReportKinds::of(0, 0x20, 0);
    /// The notes that sound.
    pub const NOTES: ReportKinds = ReportKinds::of(0, 0, 0x01);
    /// Each note's pressure.
    pub const POLY_PRESSURE: ReportKinds = ReportKinds::of(0, 0, 0x02);
    /// Each note's own pitch bend.
    pub const NOTE_PITCH_BEND: ReportKinds = ReportKinds::of(0, 0, 0x04);
    /// Registered per-note controllers.
    pub const NOTE_REGISTERED: ReportKinds = ReportKinds::of(0, 0, 0x08);
    /// Assignable per-note controllers.
    pub const NOTE_ASSIGNABLE: ReportKinds = ReportKinds::of(0, 0, 0x10);

    /// Returns the kinds with these bitmaps.
    const fn of(system: u8, channel: u8, note: u8) -> ReportKinds {
        ReportKinds {
            system,
            channel,
            note,
        }
    }

    /// Returns the kinds in `self` or in `other`.
    #[must_use]
    pub const fn union(self, other: ReportKinds) -> ReportKinds {
        ReportKinds::of(
            self.system | other.system,
            self.channel | other.channel,
            self.note | other.note,
        )
    }

    /// Returns the kinds in both `self` and `other`.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::ReportKinds;
    ///
    /// // A reply announces what the inquiry asked for and the device reports.
    /// let asked = ReportKinds::ALL;
    /// let reported = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    /// assert_eq!(asked.intersection(reported), reported);
    /// ```
    #[must_use]
    pub const fn intersection(self, other: ReportKinds) -> ReportKinds {
        ReportKinds::of(
            self.system & other.system,
            self.channel & other.channel,
            self.note & other.note,
        )
    }

    /// Returns whether every kind of `other` is in `self`.
    #[must_use]
    pub const fn contains(self, other: ReportKinds) -> bool {
        self.system & other.system == other.system
            && self.channel & other.channel == other.channel
            && self.note & other.note == other.note
    }

    /// Returns whether there is no kind at all.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.system == 0 && self.channel == 0 && self.note == 0
    }
}

impl BitOr for ReportKinds {
    type Output = ReportKinds;

    fn bitor(self, other: ReportKinds) -> ReportKinds {
        self.union(other)
    }
}

/// The values of the MIDI Message Report: what an inquiry asks the responder
/// to report (MIDI-CI Table 44), and the bit that announces the report.
pub mod report {
    /// Only the report's beginning and end, which tells the initiator what the
    /// responder would report.
    pub const NONE: u8 = 0x00;
    /// Only what differs from the defaults: controllers away from their
    /// defaults, the notes held, and per-note controllers away from theirs.
    pub const CHANGED: u8 = 0x01;
    /// Every kind of message that the inquiry's
    /// [`ReportKinds`](crate::ReportKinds) names.
    pub const FULL: u8 = 0x7F;
    /// The bit of a Reply to Process Inquiry Capabilities' features that
    /// announces the MIDI Message Report (MIDI-CI Table 42).
    pub const FEATURE: u8 = 0x01;
}

/// A MIDI Message Report that a responder accepted, for its device to send.
///
/// The device sends [`begin`](Self::begin), then the messages that would set
/// another device to its state, then [`end`](Self::end), in that order and
/// in one stream, so that the report's SysEx and its channel messages reach
/// the initiator in the order sent (MIDI-CI section 9.8.2). A request that
/// [`is_empty`](Self::is_empty) takes the beginning and the end alone. The
/// messages are of the kinds in `kinds`, at the places that
/// [`covers`](Self::covers) accepts, in this order (MIDI-CI section 9.7.1):
///
/// - each group in ascending order, its system messages first
/// - each channel of the group in ascending order, all of its messages before
///   the next channel's
/// - on a channel, the kinds in the order of their bits, channel controllers
///   before note data
///
/// For each note-on that the report sends, it sends a matching note-off
/// before the end. A device that can't send the whole report sends
/// [`nak`](Self::nak) in its place, or after the messages that it sent,
/// instead of the end.
///
/// A responder makes each request, so the struct can gain fields. A test
/// makes one with [`new`](Self::new) and sets the fields that it needs.
///
/// # Examples
///
/// A device that sends its report at once, with the volume of channel 1:
///
/// ```
/// use hapto_ci::{Address, Body, Message, ReportKinds, ReportRequest, report};
///
/// let request = ReportRequest::new(Address::Channel(0), report::FULL, ReportKinds::CONTROL_CHANGE);
/// // The device's MIDI 1.0 stream, in the order sent.
/// let mut stream: Vec<u8> = Vec::new();
/// let mut sysex = |message: Message<'_>, stream: &mut Vec<u8>| {
///     stream.push(0xF0);
///     message.write(stream).expect("a report's message");
///     stream.push(0xF7);
/// };
/// sysex(request.begin(), &mut stream);
/// let begin = stream.len();
/// if !request.is_empty() && request.covers(0, 0) {
///     stream.extend([0xB0, 7, 100]);
/// }
/// sysex(request.end(), &mut stream);
/// assert_eq!(&stream[begin..begin + 3], &[0xB0, 7, 100]);
/// let end = Message::read(0, &stream[begin + 4..stream.len() - 1])?;
/// assert_eq!((end.address, end.body), (Address::Channel(0), Body::ReportEnd));
/// # Ok::<(), hapto_ci::ReadError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ReportRequest {
    /// The group that the inquiry came on, which the beginning and the end go
    /// out on.
    pub group: u8,
    /// The address that the inquiry went to, which the beginning and the end
    /// repeat.
    pub address: Address,
    /// The responder's MUID, which sends the report.
    pub responder: Muid,
    /// The initiator's MUID, which the report goes to.
    pub initiator: Muid,
    /// What to report, one of the values in [`report`]: nothing but the
    /// beginning and the end ([`report::NONE`]), only what differs from the
    /// defaults ([`report::CHANGED`]), or every controller of the kinds
    /// ([`report::FULL`]).
    pub control: u8,
    /// The kinds to report, which the beginning announces: those that the
    /// inquiry asked for and the device reports. A request names system
    /// messages only at the function block.
    pub kinds: ReportKinds,
    /// The first group that the responder replies on.
    pub first_group: u8,
    /// How many groups it replies on, from the first, which a report at the
    /// function block covers.
    pub groups: u8,
    /// The channels that the device uses on each of its groups, a bit each
    /// with channel 1 the lowest.
    pub channels: u16,
}

impl ReportRequest {
    /// Returns a request for a report of `control` and `kinds` at `address`
    /// on group 1, for a device that replies on that group alone and uses
    /// every channel, between the MUIDs that [`Muid::from_random`] makes of
    /// 1, the responder's, and 2, the initiator's.
    ///
    /// A responder fills in every field from the inquiry. A test of what a
    /// device or a plugin's processor reports makes one here, and sets any
    /// other field that it needs.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, ReportKinds, ReportRequest, report};
    ///
    /// let mut request = ReportRequest::new(Address::Group, report::CHANGED, ReportKinds::NOTES);
    /// // A device that plays on channels 1 and 2 alone.
    /// request.channels = 0b11;
    /// assert!(request.covers(0, 1) && !request.covers(0, 2));
    /// assert!(!request.is_full() && !request.is_empty());
    /// ```
    #[must_use]
    pub const fn new(address: Address, control: u8, kinds: ReportKinds) -> ReportRequest {
        ReportRequest {
            group: 0,
            address,
            responder: Muid::from_random(1),
            initiator: Muid::from_random(2),
            control,
            kinds,
            first_group: 0,
            groups: 1,
            channels: 0xFFFF,
        }
    }

    /// Returns whether the report covers every controller of its kinds,
    /// as [`report::FULL`] asks, rather than only those away from their
    /// defaults.
    #[must_use]
    pub const fn is_full(&self) -> bool {
        self.control == report::FULL
    }

    /// Returns whether the report holds only its beginning and its end,
    /// because it asks for no data ([`report::NONE`]) or of no kind.
    ///
    /// Such a report tells the initiator which kinds the device reports.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.control == report::NONE || self.kinds.is_empty()
    }

    /// Returns the Reply to MIDI Message Report, which begins the report.
    #[must_use]
    pub const fn begin(&self) -> Message<'static> {
        self.message(Body::ReportReply(self.kinds))
    }

    /// Returns the End of MIDI Message Report.
    #[must_use]
    pub const fn end(&self) -> Message<'static> {
        self.message(Body::ReportEnd)
    }

    /// Returns the NAK that ends a report that the device can't send whole
    /// (MIDI-CI section 9.8.1), with `status`
    /// [`nak::TERMINATE`](crate::nak::TERMINATE) for a report that won't
    /// fit at all, or [`nak::ERROR`](crate::nak::ERROR) for one that may
    /// fit if the initiator asks again later.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, Body, ReportKinds, ReportRequest, nak, report};
    ///
    /// let request = ReportRequest::new(Address::FunctionBlock, report::FULL, ReportKinds::ALL);
    /// let Body::Nak(refusal) = request.nak(nak::TERMINATE).body else {
    ///     return Err("not a NAK".into());
    /// };
    /// // The NAK names the inquiry that it ends.
    /// assert_eq!((refusal.original, refusal.status), (0x42, nak::TERMINATE));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub const fn nak(&self, status: u8) -> Message<'static> {
        let refusal = Acknowledgement {
            original: sub::REPORT_INQUIRY,
            status,
            status_data: 0,
            details: [0; 5],
            text: &[],
        };
        self.message(Body::Nak(refusal))
    }

    /// Returns whether the report covers `channel` of `group`, 0 to 15 each.
    ///
    /// At a channel it covers that channel of the inquiry's group, at a group
    /// each channel that the device uses on the inquiry's group, and at the
    /// function block each channel that the device uses on each group that
    /// the responder replies on.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, ReportKinds, ReportRequest, report};
    ///
    /// // A device that plays on channels 1 and 2 of groups 1 and 2.
    /// let mut request = ReportRequest::new(Address::Group, report::CHANGED, ReportKinds::NOTES);
    /// (request.group, request.groups, request.channels) = (1, 2, 0b11);
    /// assert!(request.covers(1, 1));
    /// assert!(!request.covers(1, 2), "a channel that the device doesn't use");
    /// assert!(!request.covers(0, 0), "another group than the inquiry's");
    /// ```
    #[must_use]
    pub const fn covers(&self, group: u8, channel: u8) -> bool {
        let used = match 1_u16.checked_shl(channel as u32) {
            Some(bit) => self.channels & bit != 0,
            None => false,
        };
        match self.address {
            Address::Channel(asked) => group == self.group && channel == asked,
            Address::Group => group == self.group && used,
            Address::FunctionBlock => self.covers_group(group) && used,
        }
    }

    /// Returns whether the report covers `group`, which takes the group's
    /// system messages. It covers the inquiry's group, or at the function
    /// block each group that the responder replies on.
    #[must_use]
    pub const fn covers_group(&self, group: u8) -> bool {
        match (self.address, group.checked_sub(self.first_group)) {
            (Address::FunctionBlock, Some(index)) => index < self.groups,
            (Address::FunctionBlock, None) => false,
            (Address::Channel(_) | Address::Group, _) => group == self.group,
        }
    }

    /// Returns a message of the report from the responder to the initiator.
    const fn message(&self, body: Body<'static>) -> Message<'static> {
        Message::new(
            self.group,
            self.address,
            self.responder,
            self.initiator,
            body,
        )
    }
}
