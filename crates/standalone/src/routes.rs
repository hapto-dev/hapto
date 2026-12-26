//! Where the player sends what the plugin sent: the outputs that the
//! plugin's own MIDI goes to, and the output that pairs with each input, for
//! MIDI-CI's replies. The main thread works out the routes from the open
//! devices ([`pairs_to_open`], [`opens`], [`pairs`], [`own`]) and stores them
//! ([`Routes::store`]), and the audio thread reads them each block.
//!
//! Two of the author's filters decide them. The outputs' filter decides
//! which outputs get the plugin's own MIDI, and the filter of MIDI-CI's
//! outputs decides which outputs that pair with open inputs get MIDI-CI's
//! replies. The app opens each output that either filter passes.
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

    /// Stores routes that send the plugin's own MIDI to the outputs in `own`,
    /// and the replies to each input in `pairs` to its open output, or to
    /// none for an input whose replies go nowhere. Thread: main.
    pub(crate) fn store(&self, own: Vec<OutputSlot>, pairs: &[Pair<'_>]) {
        let pairs = pairs.iter().filter_map(|&(input, _, paired)| match paired {
            Paired::Open(output, _) => Some((input, output)),
            Paired::Refused(_) | Paired::NoOpenOutput => None,
        });
        self.set(own, pairs);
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

    /// Stores the routes as [`store`](Self::store) does, before outputs close,
    /// and returns each output that the plugin's own MIDI went to and that
    /// `own` leaves out. That output closes even if it opens again for the
    /// replies, so until then the replies don't go to its slot either. Thread:
    /// main.
    pub(crate) fn store_for_close(
        &self,
        own: Vec<OutputSlot>,
        pairs: &[Pair<'_>],
    ) -> Vec<OutputSlot> {
        let left: Vec<OutputSlot> = self.own().filter(|slot| !own.contains(slot)).collect();
        let closes = |paired| matches!(paired, Paired::Open(slot, _) if left.contains(&slot));
        let mut pairs = pairs.to_vec();
        pairs.retain(|&(.., paired)| !closes(paired));
        self.store(own, &pairs);
        left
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

/// Returns the outputs that the app opens as pairs of the open `inputs`,
/// for MIDI-CI's replies: the output that pairs with each in `devices`,
/// unless it left and is kept out, or `ci_outputs`, the author's filter of
/// MIDI-CI's outputs, doesn't pass it.
///
/// The filter is called only for an output that pairs with an open input,
/// each time the main thread follows the devices, so it is called for a
/// device that appears later too.
pub(crate) fn pairs_to_open<'a>(
    inputs: impl IntoIterator<Item = &'a Device>,
    devices: &[Device],
    departed: &[(DeviceId, SystemInstant)],
    ci_outputs: &dyn Fn(&Device) -> bool,
) -> Vec<DeviceId> {
    inputs
        .into_iter()
        .filter_map(|input| pair_of(input, devices, departed))
        .filter(|output| ci_outputs(output))
        .map(|output| output.id().clone())
        .collect()
}

/// Returns whether the app opens `output`: for the plugin's own MIDI when the
/// plugin `sends` MIDI and `filter`, the outputs' filter, passes the output,
/// and for MIDI-CI's replies when `paired`, which [`pairs_to_open`] returns,
/// holds it, whatever the outputs' filter says.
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

/// Where MIDI-CI's replies to an open input go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Paired<'a> {
    /// To the open output that pairs with the input.
    Open(OutputSlot, &'a Device),
    /// Nowhere, because the filter of MIDI-CI's outputs doesn't pass the
    /// output that pairs with the input, whether or not that output is open.
    Refused(&'a Device),
    /// Nowhere, because no open output pairs with the input.
    NoOpenOutput,
}

/// An open input, and where its MIDI-CI replies go.
pub(crate) type Pair<'a> = (InputSlot, &'a Device, Paired<'a>);

/// Returns each of the open `inputs` with where its MIDI-CI replies go: to
/// the open output among `outputs` that pairs with it in `devices`, unless
/// `ci_outputs`, the author's filter of MIDI-CI's outputs, doesn't pass that
/// output.
///
/// An output that the filter refuses gets no replies even while it is open
/// for the plugin's own MIDI, because the outputs' filter decides only where
/// that MIDI goes.
pub(crate) fn pairs<'a>(
    inputs: &[(InputSlot, &'a Device)],
    outputs: &[(OutputSlot, &'a Device)],
    devices: &'a [Device],
    departed: &[(DeviceId, SystemInstant)],
    ci_outputs: &dyn Fn(&Device) -> bool,
) -> Vec<Pair<'a>> {
    inputs
        .iter()
        .map(|&(slot, input)| {
            let paired = match pair_of(input, devices, departed) {
                None => Paired::NoOpenOutput,
                Some(output) if !ci_outputs(output) => Paired::Refused(output),
                Some(output) => outputs
                    .iter()
                    .find(|(_, open)| open.id() == output.id())
                    .map_or(Paired::NoOpenOutput, |&(slot, open)| {
                        Paired::Open(slot, open)
                    }),
            };
            (slot, input, paired)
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

/// The line that last said where each open input's MIDI-CI replies go, so a
/// line says each change once.
#[derive(Debug, Default)]
pub(crate) struct RepliesSaid(Vec<(DeviceId, String)>);

impl RepliesSaid {
    /// Returns a line for each input in `pairs` whose line differs from the
    /// last one said for it, or that has none yet, so each change of where
    /// its replies go, or of why they go nowhere, is said once. It keeps the
    /// lines of the inputs in `pairs` alone. `name` is the plugin's.
    pub(crate) fn lines(&mut self, name: &str, pairs: &[Pair<'_>]) -> Vec<String> {
        let mut lines = Vec::new();
        let mut said = Vec::new();
        for &(_, input, paired) in pairs {
            let line = replies_line(name, input, paired);
            let before = self.0.iter().find(|(id, _)| id == input.id());
            if before.is_none_or(|(_, said)| *said != line) {
                lines.push(line.clone());
            }
            said.push((input.id().clone(), line));
        }
        self.0 = said;
        lines
    }
}

/// Returns the line that says where MIDI-CI's replies to `input` go, as
/// `paired` says: to its open output, or nowhere, and why.
pub(crate) fn replies_line(name: &str, input: &Device, paired: Paired<'_>) -> String {
    let input = input.name();
    match paired {
        Paired::Open(_, output) => format!(
            "{name}: MIDI-CI's replies to {input} go out to {}",
            output.name()
        ),
        Paired::Refused(output) => format!(
            "{name}: MIDI-CI's replies to {input} go nowhere, because the filter of MIDI-CI's \
             outputs doesn't pass {}, the output that pairs with it",
            output.name()
        ),
        Paired::NoOpenOutput => format!(
            "{name}: MIDI-CI's replies to {input} go nowhere, because no open output pairs with it"
        ),
    }
}
