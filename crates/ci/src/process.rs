//! Process Inquiry's MIDI Message Report.

/// The kinds of MIDI message that a MIDI Message Report covers, a bitmap for
/// each part of MIDI (MIDI-CI sections 9.5 and 9.6).
///
/// The inquiry says which kinds the initiator asks for, and the reply's
/// beginning says which the responder will send.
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
/// let kinds = ReportKinds { system: 0, channel: 0b0000_0110, note: 0b0000_1001 };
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

/// What a MIDI Message Report inquiry asks the responder to report (MIDI-CI
/// Table 44).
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
}
