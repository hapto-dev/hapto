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
/// use hapto_ci::ReportKinds;
///
/// // A piano's report: its controllers and the keys held.
/// let piano = ReportKinds { system: 0, channel: 0b0000_0110, note: 0b0000_1001 };
/// assert_eq!(piano.note & 1, 1);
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
    /// Everything that the kinds ask for.
    pub const FULL: u8 = 0x7F;
}
