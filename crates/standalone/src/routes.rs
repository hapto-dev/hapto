//! Where the player sends what the plugin sent: the outputs that the
//! plugin's own MIDI goes to, and the output that pairs with each input, for
//! MIDI-CI's replies. The main thread works out the routes from the open
//! devices ([`opens`], [`pairs`], [`own`]) and stores them, and the audio
//! thread reads them each block.
//!
//! The routes are atomics that the main thread stores one by one, so a block
//! that reads them meanwhile may follow some old routes and some new ones.
//! Before the main thread closes an output, it stores routes that leave the
//! output's slot out, and only then may another device open in that slot.
//! So the plugin's MIDI reaches a device that opened in a closed one's slot
//! only from a block that read the routes before they left the slot out and
//! still writes after the new device opened, across the whole close and
//! open.

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU8, AtomicU16, Ordering};
use std::time::Instant as SystemInstant;

use hapto_host::standalone::{Port, ReplyTo, Sent};
use hapto_midi_devices::{
    Device, DeviceId, InputSlot, Instant, MAX_INPUTS, MAX_OUTPUTS, OutputSlot, OutputsWriter,
};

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

    /// Stores routes that send the plugin's own MIDI to the outputs in `own`,
    /// and the replies to each input's port to the output that `pairs` pairs
    /// it with, or to none for an input that `pairs` leaves out. Thread:
    /// main.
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

    /// Stores routes that send nothing anywhere, for when the devices close.
    /// Thread: main.
    pub(crate) fn clear(&self) {
        self.set([], []);
    }

    /// Returns whether the routes send nothing anywhere.
    #[cfg(all(test, hapto_app))]
    pub(crate) fn is_clear(&self) -> bool {
        self.own().next().is_none() && self.every_paired().next().is_none()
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
    /// pairs with the input that its inquiry came on, a message for every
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
                ReplyTo::Every => {
                    for slot in self.every_paired() {
                        writer.write_to(slot, start, rate, packets);
                    }
                }
                // A destination added to `ReplyTo` after this code goes
                // nowhere, because any output could be a device that the
                // message isn't meant for.
                _ => {}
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

/// Returns whether the app opens `output`: for the plugin's own MIDI when the
/// plugin `sends` MIDI and `filter` passes the output, and for MIDI-CI's
/// replies when `paired`, the outputs that pair with the open inputs, holds
/// it, whatever the filter says.
pub(crate) fn opens(
    output: &Device,
    sends: bool,
    filter: &dyn Fn(&Device) -> bool,
    paired: &[DeviceId],
) -> bool {
    (sends && filter(output)) || paired.contains(output.id())
}

/// Returns the slots of the open `outputs` that the plugin's own MIDI goes
/// to: those that `filter` passes, when the plugin `sends` MIDI. An output
/// that the app opened for MIDI-CI's replies alone isn't among them.
pub(crate) fn own(
    outputs: &[(OutputSlot, &Device)],
    sends: bool,
    filter: &dyn Fn(&Device) -> bool,
) -> Vec<OutputSlot> {
    outputs
        .iter()
        .filter(|(_, device)| sends && filter(device))
        .map(|&(slot, _)| slot)
        .collect()
}

/// An open input, and the open output that pairs with it, if one does.
pub(crate) type Pair<'a> = (InputSlot, &'a Device, Option<(OutputSlot, &'a Device)>);

/// Returns each of the open `inputs` with the open output among `outputs`
/// that pairs with it in `devices`, if one does.
pub(crate) fn pairs<'a>(
    inputs: &[(InputSlot, &'a Device)],
    outputs: &[(OutputSlot, &'a Device)],
    devices: &[Device],
    departed: &[(DeviceId, SystemInstant)],
) -> Vec<Pair<'a>> {
    inputs
        .iter()
        .map(|&(slot, input)| {
            let output = pair_of(input, devices, departed).and_then(|output| {
                outputs
                    .iter()
                    .find(|(_, open)| open.id() == output.id())
                    .copied()
            });
            (slot, input, output)
        })
        .collect()
}

/// Returns the output that `input` pairs with in `devices`, unless it is one
/// that left and is kept out.
pub(crate) fn pair_of<'a>(
    input: &Device,
    devices: &'a [Device],
    departed: &[(DeviceId, SystemInstant)],
) -> Option<&'a Device> {
    input
        .pair_among(devices)
        .filter(|output| !departed.iter().any(|(id, _)| id == output.id()))
}

/// The output that the last line said each open input's MIDI-CI replies go
/// to, so a line says each change once.
#[derive(Debug, Default)]
pub(crate) struct RepliesSaid(Vec<(DeviceId, Option<String>)>);

impl RepliesSaid {
    /// Returns a line for each input in `pairs` whose replies go to another
    /// output than the last line said, or to one where none was said, and
    /// keeps what it said for the inputs in `pairs` alone. `name` is the
    /// plugin's.
    pub(crate) fn lines(&mut self, name: &str, pairs: &[Pair<'_>]) -> Vec<String> {
        let mut lines = Vec::new();
        let mut said = Vec::new();
        for &(_, input, output) in pairs {
            let goes_to = output.map(|(_, output)| output.name().to_owned());
            let before = self.0.iter().find(|(id, _)| id == input.id());
            if before.is_none_or(|(_, said)| *said != goes_to) {
                lines.push(replies_line(name, input, goes_to.as_deref()));
            }
            said.push((input.id().clone(), goes_to));
        }
        self.0 = said;
        lines
    }
}

/// Returns the line that says where MIDI-CI's replies to `input` go, to the
/// output named `output`, or nowhere.
pub(crate) fn replies_line(name: &str, input: &Device, output: Option<&str>) -> String {
    match output {
        Some(output) => format!(
            "{name}: MIDI-CI's replies to {} go out to {output}",
            input.name()
        ),
        None => format!(
            "{name}: MIDI-CI's replies to {} go nowhere, because no open output pairs with it",
            input.name()
        ),
    }
}
