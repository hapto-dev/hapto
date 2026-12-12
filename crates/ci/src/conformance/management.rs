//! The suite's checks of management: Discovery, Endpoint Information, NAKs,
//! Invalidate MUID and the rules that every message follows.

use alloc::format;
use alloc::vec::Vec;

use super::{NOBODY_S, OUTPUT_PATH, Outcome, Port, Suite, UNDEFINED, read};
use crate::{Address, Body, Discovered, Message, Muid, ReadError, nak};

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Sends a Discovery and returns the first device that replied.
    pub(super) fn discovery(&mut self) -> Option<Discovered> {
        const RULE: &str = "A device replies to a Discovery on the group that it came on";
        let replies = self.exchange(
            Address::FunctionBlock,
            Muid::BROADCAST,
            Body::Discovery(self.discovery_body()),
        );
        let me = self.me;
        let Some((reply, device, function_block)) = replies.iter().find_map(|received| {
            let message = read(received)?;
            match message.body {
                Body::DiscoveryReply {
                    device,
                    function_block,
                } if message.destination == me => Some((message, device, function_block)),
                _ => None,
            }
        }) else {
            let outcome = Outcome::Failed("no Reply to Discovery came back".into());
            self.record(RULE, "MIDI-CI section 5.6", outcome);
            return None;
        };
        self.them = reply.source;
        let outcome = if reply.group == self.group {
            Outcome::Passed
        } else {
            Outcome::Failed(format!("the reply came on group {}", reply.group))
        };
        self.record(RULE, "MIDI-CI sections 5.2 and 5.6", outcome);
        let outcome = if reply.version < 2 {
            Outcome::Skipped("the device sends MIDI-CI version 1, which has no output path".into())
        } else if device.output_path == OUTPUT_PATH {
            Outcome::Passed
        } else {
            Outcome::Failed(format!(
                "output path {} for {OUTPUT_PATH}",
                device.output_path
            ))
        };
        self.record(
            "A Reply to Discovery repeats the Discovery's output path",
            "MIDI-CI section 5.6.1",
            outcome,
        );
        Some(Discovered {
            muid: reply.source,
            group: reply.group,
            version: reply.version,
            device,
            function_block,
        })
    }

    /// Sends a Discovery of MIDI-CI version 1, which the device must still
    /// read.
    pub(super) fn discovery_of_version_1(&mut self) {
        let discovery = Message {
            version: 0x01,
            ..Message::new(
                self.group,
                Address::FunctionBlock,
                self.me,
                Muid::BROADCAST,
                Body::Discovery(self.discovery_body()),
            )
        };
        let replies = self.exchange_message(discovery);
        let reply = self.reply(&replies, |body| matches!(body, Body::DiscoveryReply { .. }));
        let outcome = match reply {
            Some(source) if source == self.them => Outcome::Passed,
            Some(source) => Outcome::Failed(format!(
                "the reply came from MUID {:#09X}, not {:#09X}",
                source.value(),
                self.them.value()
            )),
            None => Outcome::Failed("no Reply to Discovery came back".into()),
        };
        self.record(
            "A device replies to a Discovery of MIDI-CI version 1",
            "MIDI-CI section 5.4",
            outcome,
        );
    }

    /// Asks for the product instance id.
    pub(super) fn endpoint(&mut self) {
        let replies = self.exchange(
            Address::FunctionBlock,
            self.them,
            Body::EndpointInquiry { status: 0 },
        );
        let me = self.me;
        let answer = replies.iter().filter_map(read).find(|message| {
            message.destination == me
                && matches!(message.body, Body::EndpointReply { .. } | Body::Nak(_))
        });
        let outcome = match answer {
            Some(reply) => match reply.check_rules() {
                Ok(()) => Outcome::Passed,
                Err(error) => Outcome::Failed(format!("the reply breaks a rule: {error}")),
            },
            None => Outcome::Warned("neither a reply nor a NAK came back".into()),
        };
        self.record(
            "An Inquiry: Endpoint Information gets the product instance id or a NAK",
            "MIDI-CI section 5.8",
            outcome,
        );
    }

    /// Sends a message that MIDI-CI doesn't define.
    pub(super) fn undefined_message(&mut self) {
        let body = Body::Unknown {
            sub_id: UNDEFINED,
            data: &[],
        };
        let replies = self.exchange(Address::FunctionBlock, self.them, body);
        let outcome = self.expect_nak(&replies, UNDEFINED, nak::MESSAGE_NOT_SUPPORTED, false);
        self.record(
            "A message that the device doesn't support gets NAK 0x01",
            "MIDI-CI section 5.11",
            outcome,
        );
    }

    /// Sends a message whose version sets a reserved bit.
    pub(super) fn reserved_version(&mut self) {
        let inquiry = Message {
            version: 0x12,
            ..Message::new(
                self.group,
                Address::FunctionBlock,
                self.me,
                self.them,
                Body::EndpointInquiry { status: 0 },
            )
        };
        let replies = self.exchange_message(inquiry);
        let outcome = self.expect_nak(&replies, 0x72, nak::VERSION_NOT_SUPPORTED, true);
        self.record(
            "A message whose version sets a reserved bit gets NAK 0x02",
            "MIDI-CI section 5.3",
            outcome,
        );
    }

    /// Sends a Profile Details Inquiry cut off before its target.
    pub(super) fn malformed(&mut self) {
        let inquiry = Message::new(
            self.group,
            Address::Channel(0),
            self.me,
            self.them,
            Body::DetailsInquiry {
                profile: NOBODY_S,
                target: 0,
            },
        );
        let mut bytes = Vec::new();
        let _ = inquiry.write(&mut bytes);
        bytes.pop();
        let replies = self.exchange_bytes(&bytes);
        let outcome = self.expect_nak(&replies, 0x28, nak::MALFORMED, false);
        self.record(
            "A malformed message gets NAK 0x41",
            "MIDI-CI section 5.11",
            outcome,
        );
    }

    /// Sends a Profile Inquiry to a MUID that isn't the device's.
    pub(super) fn another_device_s(&mut self) {
        let other = Muid::from_random(self.them.value() ^ 0x0555_5555);
        let replies = self.exchange(Address::FunctionBlock, other, Body::ProfileInquiry);
        let answered = replies
            .iter()
            .filter_map(read)
            .any(|message| !message.destination.is_broadcast());
        let outcome = if answered {
            Outcome::Failed("the device answered a message for another MUID".into())
        } else {
            Outcome::Passed
        };
        self.record(
            "A device ignores a message for another device's MUID",
            "MIDI-CI section 3.3",
            outcome,
        );
    }

    /// Invalidates the device's MUID, and checks that it takes a new one.
    pub(super) fn invalidate(&mut self) {
        let body = Body::InvalidateMuid { target: self.them };
        let replies = self.exchange(Address::FunctionBlock, Muid::BROADCAST, body);
        let me = self.me;
        let answered = replies
            .iter()
            .filter_map(read)
            .any(|message| message.destination == me);
        let rediscovered = self.exchange(
            Address::FunctionBlock,
            Muid::BROADCAST,
            Body::Discovery(self.discovery_body()),
        );
        let reply = self.reply(&rediscovered, |body| {
            matches!(body, Body::DiscoveryReply { .. })
        });
        let outcome = match reply {
            _ if answered => Outcome::Failed("the device replied to the Invalidate MUID".into()),
            Some(muid) if muid == self.them => Outcome::Failed("the device kept its MUID".into()),
            Some(_) => Outcome::Passed,
            None => Outcome::Failed("no Reply to Discovery came back afterwards".into()),
        };
        self.record(
            "An Invalidate MUID for the device's MUID makes it take a new one, without a reply",
            "MIDI-CI section 5.9",
            outcome,
        );
    }

    /// Checks every message that the device sent against MIDI-CI's rules.
    pub(super) fn rules(&mut self) {
        let mut outcome = Outcome::Passed;
        for received in &self.seen {
            let broken = match Message::read(received.0, &received.1) {
                Ok(message) => message
                    .check_rules()
                    .err()
                    .map(|error| format!("message {:#04X}: {error}", message.body.sub_id())),
                Err(ReadError::NotCi | ReadError::NotSevenBit) => None,
                Err(error) => Some(format!("a SysEx that can't be read: {error}")),
            };
            if let Some(reason) = broken {
                outcome = Outcome::Failed(reason);
                break;
            }
        }
        self.record(
            "Every message that the device sends follows MIDI-CI's rules",
            "MIDI-CI sections 3.3 and 5.4, and Appendix E",
            outcome,
        );
    }
}
