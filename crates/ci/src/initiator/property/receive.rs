//! What the initiator does with a device's Property Exchange messages: the
//! replies to its requests joined and decoded, and a device's Subscription
//! messages replied to.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use super::{
    INCOMING, Incoming, PropertyEvent, PropertyFailure, PropertyReply, PropertyRequest, REQUESTS,
    TIMEOUT, failed, wire_cap,
};
use crate::initiator::Initiator;
use crate::message::sub;
use crate::property::assembly::{Assembly, Step};
use crate::property::{Command, DataError, Header, details, status};
use crate::{Acknowledgement, Address, Body, Message, Muid, PropertyChunk, ack, nak};

impl Initiator {
    /// Follows a Property Exchange message from a device to the initiator.
    pub(in crate::initiator) fn property_received(
        &mut self,
        message: &Message<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let device = message.source;
        match message.body {
            Body::PropertyCapabilitiesReply(capabilities) => {
                self.property.announced(device, capabilities.requests);
                self.property.event(PropertyEvent::Capabilities {
                    device,
                    capabilities,
                });
            }
            Body::PropertyGetReply(chunk) => {
                self.replied(message, PropertyRequest::Get, &chunk, out)
            }
            Body::PropertySetReply(chunk) => {
                self.replied(message, PropertyRequest::Set, &chunk, out)
            }
            Body::SubscriptionReply(chunk) => {
                self.replied(message, PropertyRequest::Subscription, &chunk, out);
            }
            Body::Subscription(chunk) => self.updated(message, &chunk, out),
            Body::Notify(chunk) => self.notified(device, &chunk),
            // An ACK of Profile Configuration carries a profile's ID where
            // Property Exchange's carries the request id.
            Body::Ack(acknowledgement)
                if acknowledgement.status == ack::TIMEOUT_WAIT
                    && matches!(acknowledgement.original, 0x30..=0x3F) =>
            {
                let wait = Duration::from_millis(100)
                    .saturating_mul(u32::from(acknowledgement.status_data));
                self.wait_longer(device, acknowledgement.details[0], wait);
            }
            Body::Nak(refusal) => self.refused(device, &refusal),
            _ => {}
        }
    }

    /// Takes a chunk of a reply to one of the initiator's requests.
    pub(super) fn replied(
        &mut self,
        message: &Message<'_>,
        kind: PropertyRequest,
        chunk: &PropertyChunk<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let device = message.source;
        let Some(index) = self.property.pending.iter().position(|pending| {
            pending.device == device && pending.request == chunk.request && pending.kind == kind
        }) else {
            return;
        };
        let cap = self.property.cap;
        let deadline = self.property.now.saturating_add(TIMEOUT);
        let Some(pending) = self.property.pending.get_mut(index) else {
            return;
        };
        pending.deadline = deadline;
        let step = match &mut pending.assembly {
            Some(assembly) => assembly.push(chunk),
            None => match Assembly::start(chunk, wire_cap(cap)) {
                Some((assembly, step)) => {
                    pending.assembly = Some(assembly);
                    step
                }
                None => Step::OutOfSequence,
            },
        };
        if step == Step::More {
            return;
        }
        let mut pending = self.property.pending.remove(index);
        let event = match (step, pending.assembly.take()) {
            (Step::Whole, Some(assembly)) => {
                reply_event(device, chunk.request, kind, assembly, cap)
            }
            (Step::Incomplete, _) => failed(&pending, PropertyFailure::Incomplete),
            _ => {
                // A NAK names the transaction by its inquiry's Sub-ID#2.
                let refusal = Acknowledgement {
                    original: kind.sub_id(),
                    status: nak::OUT_OF_SEQUENCE,
                    details: details(chunk.request, chunk.chunk),
                    ..Acknowledgement::default()
                };
                // A NAK has fields of fixed width, so it can be written.
                let _ = self.send(
                    message.group,
                    Address::FunctionBlock,
                    device,
                    Body::Nak(refusal),
                    out,
                );
                failed(&pending, PropertyFailure::OutOfSequence)
            }
        };
        self.property.event(event);
    }

    /// Takes a chunk of a device's Subscription message, and replies once
    /// it's whole.
    ///
    /// The initiator follows at most [`REQUESTS`] such messages in several
    /// chunks from each device, as its capabilities inquiry announced, and
    /// [`INCOMING`] from every device, and refuses one more with status 343.
    pub(super) fn updated(
        &mut self,
        message: &Message<'_>,
        chunk: &PropertyChunk<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let device = message.source;
        let cap = self.property.cap;
        let deadline = self.property.now.saturating_add(TIMEOUT);
        let under_way =
            self.property.incoming.iter().position(|incoming| {
                incoming.device == device && incoming.request == chunk.request
            });
        let (step, assembly) = match under_way {
            Some(index) => {
                let Some(incoming) = self.property.incoming.get_mut(index) else {
                    return;
                };
                incoming.deadline = deadline;
                let step = incoming.assembly.push(chunk);
                if step == Step::More {
                    return;
                }
                (step, Some(self.property.incoming.remove(index).assembly))
            }
            None => match Assembly::start(chunk, wire_cap(cap)) {
                Some((assembly, Step::More)) => {
                    let incoming = &self.property.incoming;
                    let theirs = incoming
                        .iter()
                        .filter(|incoming| incoming.device == device)
                        .count();
                    if theirs >= usize::from(REQUESTS) || incoming.len() >= INCOMING {
                        let busy = (
                            status::TOO_MANY_REQUESTS,
                            "The initiator takes no more Subscription messages now.",
                        );
                        return self.answer(message, chunk.request, busy, None, out);
                    }
                    self.property.incoming.push(Incoming {
                        device,
                        request: chunk.request,
                        assembly,
                        deadline,
                    });
                    return;
                }
                Some((assembly, step)) => (step, Some(assembly)),
                None => (Step::OutOfSequence, None),
            },
        };
        let (Step::Whole | Step::Incomplete, Some(assembly)) = (step, assembly) else {
            let refusal = Acknowledgement {
                original: sub::SUBSCRIPTION,
                status: nak::OUT_OF_SEQUENCE,
                details: details(chunk.request, chunk.chunk),
                ..Acknowledgement::default()
            };
            let _ = self.send(
                message.group,
                Address::FunctionBlock,
                device,
                Body::Nak(refusal),
                out,
            );
            return;
        };
        let header = Header::read(&assembly.header);
        // A reply says whether the message came whole and could be read,
        // whether or not the initiator can use its data (the common rules
        // for Property Exchange, section 11.2).
        let answer = match (step, &header) {
            (Step::Incomplete, _) => (status::BAD_DATA, "The data ended early."),
            (_, Err(_)) => (
                status::BAD_REQUEST,
                "The header isn't one that the initiator can read.",
            ),
            (_, Ok(header)) => match header.command {
                None => (status::BAD_REQUEST, "The header names no command."),
                Some(Command::Start) => (
                    status::BAD_REQUEST,
                    "Only an initiator starts a subscription.",
                ),
                Some(_) => (status::OK, ""),
            },
        };
        let id = header.ok().and_then(|header| header.subscribe_id);
        self.answer(message, chunk.request, answer, id, out);
        if step == Step::Whole {
            let kind = PropertyRequest::Subscription;
            let event = match reply_event(device, chunk.request, kind, assembly, cap) {
                PropertyEvent::Reply(update) => PropertyEvent::Update(update),
                other => other,
            };
            self.property.event(event);
        }
    }

    /// Sends a Reply to Subscription with the status and text of `answer`,
    /// and the subscription `id`, to a device's Subscription message.
    fn answer(
        &mut self,
        message: &Message<'_>,
        request: u8,
        (code, text): (u16, &str),
        id: Option<String>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let mut reply = Header::reply(code);
        reply.subscribe_id = id;
        if !text.is_empty() {
            reply.message = Some(text.into());
        }
        let mut line = Vec::new();
        reply.write(&mut line);
        let body = Body::SubscriptionReply(PropertyChunk {
            request,
            header: &line,
            chunks: 1,
            chunk: 1,
            data: &[],
        });
        // A reply without data fits any SysEx that MIDI-CI allows.
        let _ = self.send(
            message.group,
            Address::FunctionBlock,
            message.source,
            body,
            out,
        );
    }

    /// Follows a device's Notify, which MIDI-CI keeps for devices of earlier
    /// versions.
    pub(super) fn notified(&mut self, device: Muid, chunk: &PropertyChunk<'_>) {
        let Ok(header) = Header::read(chunk.header) else {
            return;
        };
        match header.status {
            Some(144) => self.end_pending(device, chunk.request, None, PropertyFailure::Ended),
            Some(408) => self.end_pending(device, chunk.request, None, PropertyFailure::Timeout),
            Some(100) => self.wait_longer(device, chunk.request, TIMEOUT),
            _ => {}
        }
    }

    /// Follows a device's NAK of one of the initiator's requests.
    pub(super) fn refused(&mut self, device: Muid, refusal: &Acknowledgement<'_>) {
        let kind = match refusal.original {
            sub::PROPERTY_GET => PropertyRequest::Get,
            sub::PROPERTY_SET => PropertyRequest::Set,
            sub::SUBSCRIPTION => PropertyRequest::Subscription,
            _ => return,
        };
        let failure = match refusal.status {
            nak::TERMINATE => PropertyFailure::Ended,
            nak::TIMEOUT => PropertyFailure::Timeout,
            nak::OUT_OF_SEQUENCE => PropertyFailure::OutOfSequence,
            code => PropertyFailure::Nak(code),
        };
        self.end_pending(device, refusal.details[0], Some(kind), failure);
    }

    /// Ends the pending request `request` to `device`, of `kind` if given,
    /// with `failure`.
    pub(super) fn end_pending(
        &mut self,
        device: Muid,
        request: u8,
        kind: Option<PropertyRequest>,
        failure: PropertyFailure,
    ) {
        let mut ended = Vec::new();
        self.property.pending.retain(|pending| {
            let ends = pending.device == device
                && pending.request == request
                && kind.is_none_or(|kind| kind == pending.kind);
            if ends {
                ended.push(failed(pending, failure));
            }
            !ends
        });
        for event in ended {
            self.property.event(event);
        }
    }

    /// Adds `wait` to the time that the request `request` to `device` has.
    pub(super) fn wait_longer(&mut self, device: Muid, request: u8, wait: Duration) {
        for pending in &mut self.property.pending {
            if pending.device == device && pending.request == request {
                pending.deadline = pending.deadline.saturating_add(wait);
            }
        }
    }
}

/// Returns the event of a whole reply: the reply, or why its header or its
/// data can't be read, or is larger than `cap` bytes.
fn reply_event(
    device: Muid,
    request: u8,
    kind: PropertyRequest,
    assembly: Assembly,
    cap: usize,
) -> PropertyEvent {
    let fail = |failure| PropertyEvent::Failed {
        device,
        request,
        kind,
        failure,
    };
    if assembly.too_large {
        return fail(PropertyFailure::Data(DataError::TooLarge));
    }
    let header = match Header::read(&assembly.header) {
        Ok(header) => header,
        Err(error) => return fail(PropertyFailure::Header(error)),
    };
    let encoding = header.mutual_encoding.unwrap_or_default();
    match encoding.decode(&assembly.data, cap) {
        Ok(data) => PropertyEvent::Reply(PropertyReply {
            device,
            request,
            kind,
            header,
            data,
        }),
        Err(error) => fail(PropertyFailure::Data(error)),
    }
}
