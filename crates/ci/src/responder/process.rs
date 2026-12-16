//! The responder's replies to Process Inquiry.

use super::{Device, Responder};
use crate::{Address, Body, Message, ReportKinds, ReportRequest, nak, report};

impl Responder {
    /// Returns the kinds that the device reports, without the bits that
    /// MIDI-CI reserves.
    pub(super) fn reported(&self) -> ReportKinds {
        self.config.report.intersection(ReportKinds::ALL)
    }

    /// Replies to an Inquiry: Process Inquiry Capabilities, from the function
    /// block, which MIDI-CI sends it to, or refuses it for a device that
    /// reports nothing.
    pub(super) fn process_capabilities(
        &mut self,
        message: &Message<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if self.reported().is_empty() {
            return self.refuse(message, nak::MESSAGE_NOT_SUPPORTED, [0; 5], out);
        }
        let features = report::FEATURE;
        let reply = self.reply_to(
            message,
            Address::FunctionBlock,
            Body::ProcessCapabilitiesReply { features },
        );
        self.emit(&reply, out);
    }

    /// Replies to an Inquiry: MIDI Message Report.
    ///
    /// The reply's kinds are those that the inquiry asks for and the device
    /// reports, and system messages only at the function block. Every report
    /// goes to the device, a report of no data too, so that the device sends
    /// each in the order asked, in the stream that carries its own MIDI. A
    /// reserved Message Data Control gets a NAK, and so does a channel that
    /// the device doesn't use.
    pub(super) fn report_inquiry<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        control: u8,
        asked: ReportKinds,
        device: &mut D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let reported = self.reported();
        if reported.is_empty() {
            return self.refuse(message, nak::MESSAGE_NOT_SUPPORTED, [0; 5], out);
        }
        if !matches!(control, report::NONE | report::CHANGED | report::FULL) {
            return self.refuse(message, nak::NAK, [0; 5], out);
        }
        let channels = self.config.channels;
        let in_use = |channel: u8| {
            1_u16
                .checked_shl(u32::from(channel))
                .is_some_and(|bit| channels & bit != 0)
        };
        if let Address::Channel(channel) = message.address
            && !in_use(channel)
        {
            return self.refuse(message, nak::ADDRESS_NOT_IN_USE, [0; 5], out);
        }
        let mut request = ReportRequest {
            group: message.group,
            address: message.address,
            responder: self.muid,
            initiator: message.source,
            control,
            kinds: asked.intersection(reported),
            first_group: self.config.first_group,
            groups: self.config.groups,
            channels,
        };
        if message.address != Address::FunctionBlock {
            request.kinds.system = 0;
        }
        // The device sends the report from the responder's MUID.
        self.used = true;
        if !device.report(&request) {
            self.refuse(message, nak::ERROR, [0; 5], out);
        }
    }
}
