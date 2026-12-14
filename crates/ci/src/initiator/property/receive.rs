//! What the initiator does with a device's Property Exchange messages: the
//! replies to its requests joined and decoded, and a device's Subscription
//! messages replied to.

use alloc::vec::Vec;
use core::time::Duration;

use super::{
    Incoming, PropertyEvent, PropertyFailure, PropertyReply, PropertyRequest, TIMEOUT, failed,
};
use crate::initiator::Initiator;
use crate::message::sub;
use crate::property::assembly::{Assembly, Step};
use crate::property::{DataError, Header, details, status};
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
                let theirs = &mut self.property.theirs;
                theirs.retain(|&(muid, _)| muid != device);
                theirs.push((device, capabilities.requests));
                self.property.events.push(PropertyEvent::Capabilities {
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
            None => match Assembly::start(chunk, cap) {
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
            (Step::Whole, Some(assembly)) => reply_event(device, chunk.request, kind, assembly),
            (Step::Incomplete, _) => failed(&pending, PropertyFailure::Incomplete),
            _ => {
                let refusal = Acknowledgement {
                    original: message.body.sub_id(),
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
        self.property.events.push(event);
    }

    /// Takes a chunk of a device's Subscription message, and replies once
    /// it's whole.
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
            None => match Assembly::start(chunk, cap) {
                Some((assembly, Step::More)) => {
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
        let header = Header::read(&assembly.header).ok();
        // A reply says the message came, whether or not the initiator can
        // use its data (the common rules for Property Exchange, section
        // 11.2).
        let mut reply = Header::reply(if step == Step::Whole {
            status::OK
        } else {
            status::BAD_DATA
        });
        reply.subscribe_id = header
            .as_ref()
            .and_then(|header| header.subscribe_id.clone());
        let mut line = Vec::new();
        reply.write(&mut line);
        let body = Body::SubscriptionReply(PropertyChunk {
            request: chunk.request,
            header: &line,
            chunks: 1,
            chunk: 1,
            data: &[],
        });
        let _ = self.send(message.group, Address::FunctionBlock, device, body, out);
        if step == Step::Whole {
            let event = match reply_event(
                device,
                chunk.request,
                PropertyRequest::Subscription,
                assembly,
            ) {
                PropertyEvent::Reply(update) => PropertyEvent::Update(update),
                other => other,
            };
            self.property.events.push(event);
        }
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
        let events = &mut self.property.events;
        self.property.pending.retain(|pending| {
            let ends = pending.device == device
                && pending.request == request
                && kind.is_none_or(|kind| kind == pending.kind);
            if ends {
                events.push(failed(pending, failure));
            }
            !ends
        });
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
/// data can't be read.
fn reply_event(
    device: Muid,
    request: u8,
    kind: PropertyRequest,
    assembly: Assembly,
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
    match encoding.decode(&assembly.data, assembly.cap()) {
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
