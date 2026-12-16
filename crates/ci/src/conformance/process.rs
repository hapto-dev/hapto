//! The suite's checks of Process Inquiry.

use alloc::format;
use alloc::vec::Vec;

use super::{Outcome, Port, Suite, read};
use crate::{Address, Body, ReportKinds, report};

/// A rule that the suite checks, and where the specifications state it.
type Rule = (&'static str, &'static str);

const CAPABILITIES: Rule = (
    "An Inquiry: Process Inquiry Capabilities gets a reply from the function block, which \
     sets no feature that MIDI-CI reserves",
    "MIDI-CI section 9.3 and Table 42",
);
const FRAMING: Rule = (
    "A MIDI Message Report of no data gets one reply, which announces no kind that the \
     inquiry didn't ask for and keeps its reserved byte at 0, and then one end, both from \
     the address that it went to",
    "MIDI-CI sections 9.5.1, 9.6 and 9.8",
);

/// The kinds that the suite's report asks for: every kind but one of each
/// bitmap, so that a reply that announces a kind not asked for fails.
const ASKED: ReportKinds = ReportKinds {
    system: ReportKinds::ALL.system & !ReportKinds::SONG_SELECT.system,
    channel: ReportKinds::ALL.channel & !ReportKinds::CHANNEL_PRESSURE.channel,
    note: ReportKinds::ALL.note & !ReportKinds::NOTE_ASSIGNABLE.note,
};

/// Where a Reply to MIDI Message Report's reserved byte sits, after the
/// header's 13 bytes and the system messages' bitmap.
const RESERVED_BYTE: usize = 14;

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Runs the checks of Process Inquiry, or records them as skipped for a
    /// device that doesn't announce it.
    ///
    /// The report asks for no data, so the device sends only SysEx, which a
    /// [`Port`] carries, and changes nothing.
    pub(super) fn process_inquiry(&mut self, announced: bool) {
        if !announced {
            let reason = "the device doesn't announce Process Inquiry";
            for rule in [CAPABILITIES, FRAMING] {
                self.check_process(rule, Outcome::Skipped(reason.into()));
            }
            return;
        }
        let reports = self.capabilities();
        self.framing(reports);
    }

    /// Records the check of `rule`.
    fn check_process(&mut self, (rule, source): Rule, outcome: Outcome) {
        self.record(rule, source, outcome);
    }

    /// Sends an Inquiry: Process Inquiry Capabilities, and returns whether
    /// the reply announces the MIDI Message Report.
    fn capabilities(&mut self) -> bool {
        let replies = self.exchange(Address::FunctionBlock, self.them, Body::ProcessCapabilities);
        let reply = self.to_me(&replies).find_map(|message| match message.body {
            Body::ProcessCapabilitiesReply { features } => Some((message.address, features)),
            _ => None,
        });
        let outcome = match reply {
            Some((Address::FunctionBlock, features)) if features & !report::FEATURE == 0 => {
                Outcome::Passed
            }
            Some((Address::FunctionBlock, features)) => {
                Outcome::Failed(format!("the reply sets reserved features, {features:#04X}"))
            }
            Some((address, _)) => Outcome::Failed(format!("the reply came from {address:?}")),
            None => Outcome::Failed("no reply came back".into()),
        };
        self.check_process(CAPABILITIES, outcome);
        reply.is_some_and(|(_, features)| features & report::FEATURE != 0)
    }

    /// Sends an Inquiry: MIDI Message Report of no data to the function
    /// block, for the kinds in [`ASKED`], and checks its reply and end.
    fn framing(&mut self, reports: bool) {
        if !reports {
            let reason = "the device doesn't announce the MIDI Message Report";
            return self.check_process(FRAMING, Outcome::Skipped(reason.into()));
        }
        let asked = ASKED;
        let inquiry = Body::ReportInquiry {
            control: report::NONE,
            kinds: asked,
        };
        let replies = self.exchange(Address::FunctionBlock, self.them, inquiry);
        let (me, them) = (self.me, self.them);
        let reserved = replies.iter().find_map(|received| {
            let message = read(received)?;
            let reply = matches!(message.body, Body::ReportReply(_));
            let mine = message.source == them && message.destination == me;
            (reply && mine).then(|| received.1.get(RESERVED_BYTE).copied())
        });
        let report: Vec<_> = self
            .to_me(&replies)
            .filter(|message| {
                matches!(
                    message.body,
                    Body::ReportReply(_) | Body::ReportEnd | Body::Nak(_)
                )
            })
            .map(|message| (message.address, message.body))
            .collect();
        let outcome = match report.as_slice() {
            [(_, Body::ReportReply(kinds)), ..] if !asked.contains(*kinds) => {
                Outcome::Failed(format!("the reply announces {kinds:?}"))
            }
            [(_, Body::ReportReply(_)), ..] if reserved != Some(Some(0)) => {
                Outcome::Failed("the reply's reserved byte isn't 0".into())
            }
            [
                (Address::FunctionBlock, Body::ReportReply(_)),
                (Address::FunctionBlock, Body::ReportEnd),
            ] => Outcome::Passed,
            [] => Outcome::Failed("no reply came back".into()),
            other => Outcome::Failed(format!(
                "the device sent {}",
                other
                    .iter()
                    .map(|(address, body)| format!("{:#04X} from {address:?}", body.sub_id()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
        self.check_process(FRAMING, outcome);
    }
}
