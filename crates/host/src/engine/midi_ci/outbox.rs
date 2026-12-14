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
//! Each reply goes back to the port of the message that it replies to, and
//! each message to the broadcast MUID to every port. The responder sends
//! some messages at a tick rather than in reply, such as a notify to a
//! subscriber, and each of those goes to the port of the last message from
//! its destination's MUID.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use hapto_ci::Muid;
use hapto_ump::SysEx7;

use super::{CiQueues, To, reply_offset};
use crate::boundary::queue::Timed;

/// The most bytes of replies that wait, 1 MiB. A reply past it while no
/// block plays is dropped, and its initiator times out.
const WAITING: usize = 1 << 20;

/// The most initiators whose port the outbox keeps.
const PEERS: usize = 32;

/// The replies that wait for room, and the ports of the initiators.
#[derive(Debug, Default)]
pub(super) struct Outbox {
    /// Each reply's bytes of SysEx and its packets, which carry its
    /// destination.
    waiting: VecDeque<(usize, Vec<Timed>)>,
    /// The bytes of SysEx that `waiting` holds.
    bytes: usize,
    /// The port of the last message from each initiator, the latest last.
    ports: Vec<(Muid, u8)>,
}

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
    /// the broadcast MUID, and otherwise `to`, the port of the message that
    /// it replies to. A message sent at a tick, whose `to` is
    /// [`To::Every`], goes to its destination's port, or to every port when
    /// the outbox has heard nothing from that MUID.
    pub(super) fn destination(&self, bytes: &[u8], to: To) -> To {
        match muid_at(bytes, 9) {
            Some(Muid::BROADCAST) => To::Every,
            Some(muid) if to == To::Every => self
                .ports
                .iter()
                .find(|&&(known, _)| known == muid)
                .map_or(To::Every, |&(_, port)| To::Port(port)),
            _ => to,
        }
    }

    /// Sends a message of the responder's on `group` as
    /// [`destination`](Self::destination) says, building its packets in
    /// `packets`. It waits behind any that wait already, or when the queue
    /// has no room for it whole.
    pub(super) fn send(
        &mut self,
        queues: &CiQueues,
        packets: &mut Vec<Timed>,
        group: u8,
        bytes: &[u8],
        to: To,
    ) {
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
        let pushed = self.waiting.is_empty() && queues.replies.push_whole(packets);
        if !pushed {
            if self.bytes.saturating_add(bytes.len()) > WAITING {
                return;
            }
            self.bytes = self.bytes.saturating_add(bytes.len());
            self.waiting.push_back((bytes.len(), packets.clone()));
        }
        // Counted once taken, so a block continues while any wait.
        let count = u32::try_from(packets.len()).unwrap_or(u32::MAX);
        queues.pushed.fetch_add(count, Ordering::Release);
    }

    /// Pushes the replies that wait, in order, as far as the queue has
    /// room for each whole.
    pub(super) fn flush(&mut self, queues: &CiQueues) {
        while let Some((bytes, packets)) = self.waiting.front() {
            if !queues.replies.push_whole(packets) {
                return;
            }
            self.bytes = self.bytes.saturating_sub(*bytes);
            self.waiting.pop_front();
        }
    }
}

/// Returns the MUID at `at` in a MIDI-CI message's bytes: the source at 5,
/// the destination at 9, after `7E`, the Device ID, `0D`, the Sub-ID#2 and
/// the version.
fn muid_at(bytes: &[u8], at: usize) -> Option<Muid> {
    let muid = bytes.get(at..at.checked_add(4)?)?;
    Muid::from_bytes(muid.try_into().ok()?)
}
