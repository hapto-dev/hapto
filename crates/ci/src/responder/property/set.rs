//! The responder's side of a Set: its chunks joined, its reply once it is
//! whole, and its end when no chunk comes in time.

use alloc::vec::Vec;
use core::time::Duration;

use super::{Kind, Refusal, TIMEOUT, unreadable};
use crate::message::sub;
use crate::property::assembly::{Assembly, Step};
use crate::property::{Header, status};
use crate::responder::{Responder, request_of};
use crate::{Acknowledgement, Address, Body, Message, Muid, PropertyChunk, nak};

/// A Set from an initiator that came in several chunks and isn't whole yet.
#[derive(Debug)]
pub(super) struct Inbound {
    pub(super) from: Muid,
    pub(super) group: u8,
    pub(super) request: u8,
    pub(super) assembly: Assembly,
    /// The reply that the Set gets once it's whole.
    pub(super) refusal: Refusal,
    pub(super) deadline: Duration,
}

impl Responder {
    /// Takes a chunk of a Set, and replies once the Set is whole.
    ///
    /// No resource that the responder serves can be set, so the data is
    /// dropped, and the reply says why the Set is refused. A Set's chunks
    /// are followed until the last, because only then does the initiator
    /// wait for the reply.
    pub(super) fn set(
        &mut self,
        message: &Message<'_>,
        chunk: &PropertyChunk<'_>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let from = message.source;
        let under_way = self
            .property
            .inbound
            .iter()
            .position(|inbound| inbound.from == from && inbound.request == chunk.request);
        let (refusal, step) = match under_way {
            Some(index) => {
                let Some(inbound) = self.property.inbound.get_mut(index) else {
                    return;
                };
                let step = inbound.assembly.push(chunk);
                inbound.deadline = self.property.now.saturating_add(TIMEOUT);
                let refusal = inbound.refusal;
                if step != Step::More {
                    self.property.inbound.remove(index);
                }
                (refusal, step)
            }
            None => {
                let Some((assembly, step)) = Assembly::start(chunk, 0) else {
                    return self.refuse(message, nak::OUT_OF_SEQUENCE, request_of(chunk), out);
                };
                let refusal = match Header::read(&assembly.header) {
                    Ok(header) => set_refusal(&header),
                    Err(error) => unreadable(error),
                };
                if step == Step::More {
                    if !self.take_inbound(from, message.group, chunk.request, assembly, refusal) {
                        let busy = (
                            status::TOO_MANY_REQUESTS,
                            "The device takes no more requests now.",
                        );
                        return self.refuse_property(
                            message,
                            Kind::SetReply,
                            chunk.request,
                            busy,
                            out,
                        );
                    }
                    return;
                }
                (refusal, step)
            }
        };
        match step {
            Step::More => {}
            Step::OutOfSequence => {
                self.refuse(message, nak::OUT_OF_SEQUENCE, request_of(chunk), out)
            }
            Step::Whole | Step::Incomplete => {
                self.refuse_property(message, Kind::SetReply, chunk.request, refusal, out);
            }
        }
    }

    /// Keeps a Set that came in several chunks, if the initiator has room
    /// for another, and returns whether it did.
    pub(super) fn take_inbound(
        &mut self,
        from: Muid,
        group: u8,
        request: u8,
        assembly: Assembly,
        refusal: Refusal,
    ) -> bool {
        let ours = self
            .config
            .property_exchange
            .as_ref()
            .map_or(1, |pe| pe.requests);
        let under_way = self
            .property
            .inbound
            .iter()
            .filter(|inbound| inbound.from == from)
            .count();
        if under_way >= usize::from(ours) {
            return false;
        }
        let deadline = self.property.after(TIMEOUT);
        self.property.inbound.push(Inbound {
            from,
            group,
            request,
            assembly,
            refusal,
            deadline,
        });
        true
    }

    /// Ends each Set whose next chunk hasn't come in time, with a NAK that
    /// says so to its initiator.
    pub(super) fn expire_sets(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        let now = self.property.now;
        let mut expired = Vec::new();
        self.property.inbound.retain(|inbound| {
            let alive = inbound.deadline > now;
            if !alive {
                expired.push((
                    inbound.from,
                    inbound.group,
                    inbound.request,
                    inbound.assembly.last,
                ));
            }
            alive
        });
        for (from, group, request, last) in expired {
            let refusal = Acknowledgement {
                original: sub::PROPERTY_SET,
                status: nak::TIMEOUT,
                details: crate::property::details(request, last),
                ..Acknowledgement::default()
            };
            let nak = Message::new(
                group,
                Address::FunctionBlock,
                self.muid,
                from,
                Body::Nak(refusal),
            );
            self.emit(&nak, out);
        }
    }
}

/// Returns why a Set of the resource that `header` names is refused, since
/// the responder serves no resource that can be set.
pub(super) fn set_refusal(header: &Header) -> Refusal {
    match header.resource.as_deref() {
        None => (status::BAD_REQUEST, "The header names no resource."),
        Some("ResourceList" | "DeviceInfo" | "ChannelList") => {
            (status::NOT_ALLOWED, "The resource can't be set.")
        }
        Some(_) => (status::NOT_FOUND, "The device has no such resource."),
    }
}
