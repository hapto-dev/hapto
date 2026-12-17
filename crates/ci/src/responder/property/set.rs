//! The responder's side of a Set: its chunks followed, its reply once the
//! last has come, and its end when no chunk comes in time.

use alloc::vec::Vec;
use core::time::Duration;

use super::{Kind, Refusal, TIMEOUT, unreadable};
use crate::message::sub;
use crate::property::assembly::{Step, step};
use crate::property::{Header, status};
use crate::responder::{Responder, request_of};
use crate::{Acknowledgement, Address, Body, Message, Muid, PropertyChunk, nak};

/// The most Sets in several chunks that a responder follows at once, from
/// every initiator.
pub(super) const SETS: usize = 32;

/// A Set from an initiator that came in several chunks and whose last chunk
/// hasn't come yet. Only the chunks' numbers are kept, not their header or
/// data.
#[derive(Debug)]
pub(super) struct Inbound {
    pub(super) from: Muid,
    pub(super) group: u8,
    pub(super) request: u8,
    /// The number of the last chunk that came.
    pub(super) last: u16,
    /// The reply that the Set gets once its last chunk comes.
    pub(super) refusal: Refusal,
    pub(super) deadline: Duration,
}

impl Responder {
    /// Takes a chunk of a Set, and replies once the last chunk comes.
    ///
    /// No resource that the responder serves can be set, so the data is
    /// dropped, and the reply says why the Set is refused. A Set's chunks
    /// are followed until the last, because only then does the initiator
    /// wait for the reply. A Set that asks for flow control gets its reply
    /// at once, because the responder doesn't support it.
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
                let deadline = self.property.after(TIMEOUT);
                let Some(inbound) = self.property.inbound.get_mut(index) else {
                    return;
                };
                let step = step(inbound.last, chunk);
                inbound.last = chunk.chunk;
                inbound.deadline = deadline;
                let refusal = inbound.refusal;
                if step != Step::More {
                    self.property.inbound.remove(index);
                }
                (refusal, step)
            }
            None => {
                let step = step(0, chunk);
                if step == Step::OutOfSequence {
                    return self.refuse(message, nak::OUT_OF_SEQUENCE, request_of(chunk), out);
                }
                let (refusal, flow_control) = match Header::read(chunk.header) {
                    Ok(header) => (set_refusal(&header), header.flow_control),
                    Err(error) => (unreadable(error), false),
                };
                if step == Step::More && !flow_control {
                    if let Err(busy) = self.take_inbound(message, chunk, refusal) {
                        self.refuse_property(message, Kind::SetReply, chunk.request, busy, out);
                    }
                    return;
                }
                (refusal, Step::Whole)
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

    /// Keeps a Set whose first chunk is `chunk`, if its initiator and the
    /// responder have room for another, or returns the refusal.
    pub(super) fn take_inbound(
        &mut self,
        message: &Message<'_>,
        chunk: &PropertyChunk<'_>,
        refusal: Refusal,
    ) -> Result<(), Refusal> {
        let ours = self
            .config
            .property_exchange
            .as_ref()
            .map_or(1, |pe| pe.requests);
        let inbound = &self.property.inbound;
        let theirs = inbound
            .iter()
            .filter(|inbound| inbound.from == message.source)
            .count();
        if theirs >= usize::from(ours) || inbound.len() >= SETS {
            return Err((
                status::TOO_MANY_REQUESTS,
                "The device takes no more requests now.",
            ));
        }
        let deadline = self.property.after(TIMEOUT);
        self.property.inbound.push(Inbound {
            from: message.source,
            group: message.group,
            request: chunk.request,
            last: chunk.chunk,
            refusal,
            deadline,
        });
        Ok(())
    }

    /// Ends each Set whose next chunk hasn't come in time, with a NAK that
    /// says so to its initiator.
    pub(super) fn expire_sets(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        let now = self.property.now;
        let mut expired = Vec::new();
        self.property.inbound.retain(|inbound| {
            let alive = inbound.deadline > now;
            if !alive {
                expired.push((inbound.from, inbound.group, inbound.request, inbound.last));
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

/// Returns why a Set with `header` is refused, since the responder serves no
/// resource that can be set and doesn't support flow control.
pub(super) fn set_refusal(header: &Header) -> Refusal {
    if header.flow_control {
        return (
            status::FLOW_CONTROL_NOT_SUPPORTED,
            "The device doesn't support flow control.",
        );
    }
    match header.resource.as_deref() {
        None => (status::BAD_REQUEST, "The header names no resource."),
        Some(
            "ResourceList" | "DeviceInfo" | "ChannelList" | "ProgramList" | "ChCtrlList"
            | "AllCtrlList" | "CtrlMapList",
        ) => (status::NOT_ALLOWED, "The resource can't be set."),
        Some(_) => (status::NOT_FOUND, "The device has no such resource."),
    }
}
