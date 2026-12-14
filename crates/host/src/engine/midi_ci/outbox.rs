//! The replies that wait on the main thread for room in the replies' queue,
//! and the port that each initiator's messages come in on.
//!
//! A block sends at most [`ROOM`](super::ROOM) packets of replies, so a reply
//! of Property Exchange in several chunks may not fit one block. The chunks
//! that don't fit wait here, in order, and the next ticks push them as the
//! blocks drain the queue, so a reply spans blocks and the audio thread
//! allocates nothing. While any wait, every later reply waits behind them,
//! so nothing overtakes a chunk.
//!
//! Each message goes to the port of the last message from its destination's
//! MUID, which for a reply is the message that it replies to, and each
//! message to the broadcast MUID to every port. The responder sends some
//! messages beside its replies, such as a notify to a subscriber at a tick
//! or within another initiator's Get, and each of those goes to its own
//! destination's port too. A message to a MUID that the outbox hasn't heard
//! from goes to every port.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use hapto_ci::{Body, Message, Muid};
use hapto_ump::SysEx7;

use super::{CiQueues, To, reply_offset};
use crate::boundary::queue::Timed;

/// The most packets of replies that wait, 131,072, which carry 768 KiB of
/// SysEx. A reply past it while no block plays is dropped whole, and its
/// initiator times out.
pub(super) const WAITING: usize = 1 << 17;

/// The most initiators whose port the outbox keeps.
const PEERS: usize = 32;

/// The replies that wait for room, and the ports of the initiators.
#[derive(Debug, Default)]
pub(super) struct Outbox {
    /// Each message's packets, which carry its destination.
    waiting: VecDeque<Vec<Timed>>,
    /// The packets that `waiting` holds.
    packets: usize,
    /// The port of the last message from each initiator, the latest last.
    ports: Vec<(Muid, u8)>,
    /// The message in several chunks whose chunks the outbox drops, from
    /// its first on, because it had no room to wait whole.
    dropping: Option<Chunked>,
}

/// A message of Property Exchange in several chunks: its destination,
/// Sub-ID#2 and request id.
type Chunked = (Muid, u8, u8);

impl Outbox {
    /// Keeps the port that a message from its source's MUID came in on.
    pub(super) fn heard(&mut self, sysex: &[u8], to: To) {
        let (Some(source), To::Port(port)) = (muid_at(sysex, 5), to) else {
            return;
        };
        self.ports.retain(|&(muid, _)| muid != source);
        if self.ports.len() >= PEERS {
            self.ports.remove(0);
        }
        self.ports.push((source, port));
    }

    /// Returns where the responder's message `bytes` goes: every port for
    /// the broadcast MUID, the port of the last message from its
    /// destination, or every port when the outbox has heard nothing from
    /// that MUID. `to` is where a message whose destination can't be read
    /// goes.
    pub(super) fn destination(&self, bytes: &[u8], to: To) -> To {
        match muid_at(bytes, 9) {
            Some(Muid::BROADCAST) => To::Every,
            Some(muid) => self
                .ports
                .iter()
                .find(|&&(known, _)| known == muid)
                .map_or(To::Every, |&(_, port)| To::Port(port)),
            None => to,
        }
    }

    /// Sends a message of the responder's on `group` as
    /// [`destination`](Self::destination) says, building its packets in
    /// `packets`. It waits behind any that wait already, or when the queue
    /// has no room for it whole.
    ///
    /// A message of Property Exchange in several chunks goes whole or not
    /// at all: its first chunk is dropped unless the outbox has room for as
    /// many chunks of that size as it has, because no later chunk is larger,
    /// and each later chunk of a message whose first was dropped is dropped
    /// too.
    pub(super) fn send(
        &mut self,
        queues: &CiQueues,
        packets: &mut Vec<Timed>,
        group: u8,
        bytes: &[u8],
        to: To,
    ) {
        let chunked = chunked(group, bytes);
        if let Some((message, number, _)) = chunked
            && number != 1
            && self.dropping == Some(message)
        {
            return;
        }
        let to = self.destination(bytes, to);
        packets.clear();
        SysEx7::packets(group, bytes, |words| {
            packets.push(Timed { offset: 0, words })
        });
        // Each packet carries its destination and how many of the reply's
        // packets are left from it, so a block under a budget can send part
        // of the reply and leave the rest for the next.
        let length = u32::try_from(packets.len()).unwrap_or(u32::MAX);
        for (packet, rest) in packets.iter_mut().zip((1..=length).rev()) {
            packet.offset = reply_offset(to, rest);
        }
        let mut room = packets.len();
        if let Some((message, 1, count)) = chunked {
            self.dropping = None;
            room = room.saturating_mul(usize::from(count.max(1)));
            if self.packets.saturating_add(room) > WAITING {
                self.dropping = Some(message);
                return;
            }
        }
        let pushed = self.waiting.is_empty() && queues.replies.push_whole(packets);
        if !pushed {
            if self.packets.saturating_add(packets.len()) > WAITING {
                self.dropping = chunked.map(|(message, ..)| message);
                return;
            }
            self.packets = self.packets.saturating_add(packets.len());
            self.waiting.push_back(packets.clone());
        }
        // Counted once taken, so a block continues while any wait.
        let count = u32::try_from(packets.len()).unwrap_or(u32::MAX);
        queues.pushed.fetch_add(count, Ordering::Release);
    }

    /// Pushes the replies that wait, in order, as far as the queue has
    /// room for each whole.
    pub(super) fn flush(&mut self, queues: &CiQueues) {
        while let Some(packets) = self.waiting.front() {
            if !queues.replies.push_whole(packets) {
                return;
            }
            self.packets = self.packets.saturating_sub(packets.len());
            self.waiting.pop_front();
        }
    }
}

/// Returns the message that `bytes` carries a chunk of, with the chunk's
/// number and the count of chunks, for a message of Property Exchange in
/// more than one chunk.
fn chunked(group: u8, bytes: &[u8]) -> Option<(Chunked, u16, u16)> {
    let message = Message::read(group, bytes).ok()?;
    let chunk = match message.body {
        Body::PropertyGetReply(chunk)
        | Body::PropertySetReply(chunk)
        | Body::Subscription(chunk)
        | Body::SubscriptionReply(chunk) => chunk,
        _ => return None,
    };
    let reply = (message.destination, message.body.sub_id(), chunk.request);
    (chunk.chunks != 1).then_some((reply, chunk.chunk, chunk.chunks))
}

/// Returns the MUID at `at` in a MIDI-CI message's bytes: the source at 5,
/// the destination at 9, after `7E`, the Device ID, `0D`, the Sub-ID#2 and
/// the version.
fn muid_at(bytes: &[u8], at: usize) -> Option<Muid> {
    let muid = bytes.get(at..at.checked_add(4)?)?;
    Muid::from_bytes(muid.try_into().ok()?)
}
