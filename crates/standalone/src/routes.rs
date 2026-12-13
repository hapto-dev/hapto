//! Where the player sends what the plugin sent: the outputs that the
//! plugin's own MIDI goes to, and the output that pairs with each input, for
//! MIDI-CI's replies.
//!
//! The main thread sets the routes as devices open and close, and the audio
//! thread reads them each block. The routes are atomics that the main thread
//! stores one by one, so a block that reads them meanwhile may follow some
//! old routes and some new ones. The writer sends only to an output that a
//! device reads, so the block's MIDI never reaches a closed device. It may
//! reach a device that opened in a closed one's slot during that block.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU8, AtomicU16, Ordering};

use hapto_host::standalone::{Port, ReplyTo, Sent};
use hapto_midi_devices::{InputSlot, Instant, MAX_INPUTS, MAX_OUTPUTS, OutputSlot, OutputsWriter};

// Each output slot is a bit of an `AtomicU16`.
const _: () = assert!(MAX_OUTPUTS <= 16);

/// The outputs that the plugin's MIDI and MIDI-CI's replies go to.
#[derive(Debug)]
pub(crate) struct Routes {
    /// Whether the plugin replies to MIDI-CI, so its blocks carry the port
    /// of each packet, and its replies go to the outputs that pair with the
    /// inputs.
    replies: bool,
    /// The output slots that the plugin's own MIDI goes to, a bit each.
    own: AtomicU16,
    /// The output slot that pairs with each input slot, plus one, or 0 for
    /// none.
    pairs: [AtomicU8; MAX_INPUTS],
}

impl Routes {
    /// Returns routes that send nothing yet, for a plugin that replies to
    /// MIDI-CI if `replies`.
    pub(crate) fn new(replies: bool) -> Routes {
        Routes {
            replies,
            own: AtomicU16::new(0),
            pairs: std::array::from_fn(|_| AtomicU8::new(0)),
        }
    }

    /// Returns whether the plugin replies to MIDI-CI.
    pub(crate) fn replies(&self) -> bool {
        self.replies
    }

    /// Sends the plugin's own MIDI to the outputs in `own`, and the replies
    /// to each input's port to the output that `pairs` pairs it with, and to
    /// none for an input that it leaves out. Thread: main.
    pub(crate) fn set(
        &self,
        own: impl IntoIterator<Item = OutputSlot>,
        pairs: impl IntoIterator<Item = (InputSlot, OutputSlot)>,
    ) {
        let own = own
            .into_iter()
            .fold(0_u16, |bits, slot| bits | 1 << slot.index());
        self.own.store(own, Ordering::Relaxed);
        let mut paired = [0_u8; MAX_INPUTS];
        for (input, output) in pairs {
            // A slot's index is below 16, so one more fits a byte.
            paired[input.index()] = output.index() as u8 + 1;
        }
        for (pair, slot) in self.pairs.iter().zip(paired) {
            pair.store(slot, Ordering::Relaxed);
        }
    }

    /// Sends nothing, as when the devices close. Thread: main.
    pub(crate) fn clear(&self) {
        self.set([], []);
    }

    /// Returns the output that pairs with the input on `port`, if one does.
    fn paired(&self, port: Port) -> Option<OutputSlot> {
        let slot = self.pairs.get(usize::from(port.0))?.load(Ordering::Relaxed);
        OutputSlot::new(usize::from(slot.checked_sub(1)?))
    }

    /// Returns each output that pairs with an input, once.
    fn every_paired(&self) -> impl Iterator<Item = OutputSlot> {
        let bits = self
            .pairs
            .iter()
            .filter_map(|pair| pair.load(Ordering::Relaxed).checked_sub(1))
            .fold(0_u16, |bits, slot| bits | 1 << slot);
        slots(bits)
    }

    /// Returns the outputs that the plugin's own MIDI goes to.
    fn own(&self) -> impl Iterator<Item = OutputSlot> {
        slots(self.own.load(Ordering::Relaxed))
    }

    /// Hands what a block sent to `writer`, each event due at `start` plus
    /// its frame at `rate`: each of MIDI-CI's replies to the output that
    /// pairs with the input that its inquiry came on, a report for every
    /// device to every output that pairs with an input, and the plugin's own
    /// MIDI to its outputs. Thread: audio. Allocates nothing.
    pub(crate) fn send(
        &self,
        writer: &mut OutputsWriter,
        start: Instant,
        rate: f64,
        sent: Sent<'_>,
    ) {
        for (to, packets) in sent.replies() {
            match to {
                ReplyTo::Port(port) => {
                    if let Some(slot) = self.paired(port) {
                        writer.write_to(slot, start, rate, packets);
                    }
                }
                _ => {
                    for slot in self.every_paired() {
                        writer.write_to(slot, start, rate, packets);
                    }
                }
            }
        }
        for slot in self.own() {
            writer.write_to(slot, start, rate, sent.own());
        }
    }
}

/// Returns the output slots whose bits `bits` sets, in order.
fn slots(bits: u16) -> impl Iterator<Item = OutputSlot> {
    (0..MAX_OUTPUTS)
        .filter(move |index| bits & 1 << index != 0)
        .filter_map(OutputSlot::new)
}

/// Returns the port of the input in `slot`, which MIDI-CI's replies to its
/// messages go back to.
pub(crate) fn port(slot: InputSlot) -> Port {
    // A slot's index is below 16.
    Port(slot.index() as u8)
}
