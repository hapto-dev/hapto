//! What an output's thread does with its ring, whatever the system. It
//! downgrades each event to MIDI 1.0 once it is due, joins a SysEx to send it
//! whole, and keeps what the device holds down, so that a loss or a close
//! ends it.

use std::time::Duration;

use hapto_ump::{Bytes, Downgrade, Event, MessageType};

use super::sysex::OutgoingSysex;
use crate::Instant;
use crate::held::Held;
use crate::ring::Consumer;

/// What an output's thread sends with: its device, as the system reaches
/// it.
pub(crate) trait Sink {
    /// Sends `bytes`, one MIDI 1.0 message other than a SysEx, its status
    /// first, and returns whether the device took it.
    fn short(&mut self, bytes: &[u8]) -> bool;

    /// Sends `bytes`, a whole SysEx from its start (0xF0) to its end (0xF7),
    /// and returns whether the device took all of it.
    ///
    /// A sink whose driver keeps the buffer takes its memory out of `bytes`.
    fn sysex(&mut self, bytes: &mut Vec<u8>) -> bool;
}

/// What an output's thread does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// Goes on at once.
    Now,
    /// Waits for the signal, because nothing waits to be sent.
    Signal,
    /// Waits this long, until the next event is due, or for the signal.
    After(Duration),
}

/// An output's thread's side of its ring.
pub(crate) struct Feed {
    /// What the device holds down of what the output sent it.
    held: Held,
    sysex: OutgoingSysex,
}

impl Feed {
    /// Returns a feed that has sent nothing, with the room of a SysEx
    /// allocated, on the output's thread.
    pub(crate) fn new() -> Feed {
        Feed {
            held: Held::new(),
            sysex: OutgoingSysex::new(),
        }
    }

    /// Sends through `sink` what the event at the head of `ring` becomes in
    /// MIDI 1.0, once it is due by `now`, and returns what to do next.
    ///
    /// An event whose time has passed goes at once, and none is dropped for
    /// being late. A loss in the ring before the event, or after the last one
    /// with nothing pushed since, first ends every note and pedal that the
    /// device holds down and drops a SysEx under way.
    pub(crate) fn step(&mut self, ring: &mut Consumer, now: Instant, sink: &mut impl Sink) -> Next {
        let Some(entry) = ring.peek() else {
            if ring.take_loss_at_end() {
                self.lose(ring, sink);
            }
            return Next::Signal;
        };
        if entry.at > now {
            return Next::After(entry.at.since(now));
        }
        let before = ring.last();
        ring.pop();
        if entry.mark.lost_since(before) {
            self.lose(ring, sink);
        }
        self.send(entry.words, ring, sink);
        Next::Now
    }

    /// Sends through `sink` the messages that end every note and pedal that
    /// the device holds down, as the output closes.
    pub(crate) fn close(&mut self, ring: &Consumer, sink: &mut impl Sink) {
        self.release(ring, sink);
    }

    /// Ends what the device holds after the ring lost events, which may have
    /// been note-offs, and drops a SysEx that may have lost a packet.
    fn lose(&mut self, ring: &Consumer, sink: &mut impl Sink) {
        self.release(ring, sink);
        self.sysex.cut();
    }

    fn release(&mut self, ring: &Consumer, sink: &mut impl Sink) {
        self.held.release(usize::MAX, |words| {
            let sent = Bytes::of(words).is_some_and(|bytes| sink.short(&bytes));
            if !sent {
                ring.count_dropped();
            }
        });
    }

    /// Downgrades the event `words` and sends each message it becomes, and
    /// counts on `ring` what MIDI 1.0 has no message for.
    fn send(&mut self, words: [u32; 4], ring: &Consumer, sink: &mut impl Sink) {
        let Feed { held, sysex } = self;
        let untranslated = Downgrade::translate(&Event::new(0, words), |packet| {
            if sysex.join(&packet, ring) && !sink.sysex(&mut sysex.bytes) {
                ring.count_dropped();
            }
            if packet.message_type() == MessageType::SYSEX7 {
                return;
            }
            // The downgrade sends only what MIDI 1.0 bytes can carry.
            let Some(bytes) = Bytes::of(packet.words) else {
                return;
            };
            // Only what the device took holds anything down, so a refused
            // note-off still ends its note at a close.
            if sink.short(&bytes) {
                held.read(packet.words);
            } else {
                ring.count_dropped();
            }
        });
        ring.count_untranslated(untranslated);
    }
}

#[cfg(test)]
mod tests;
