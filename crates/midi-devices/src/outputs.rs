//! The app's MIDI out, with devices opened on the main thread and each
//! block's MIDI handed to them on the audio thread.
//!
//! Each device's own thread sends each message at its frame's time, in the
//! MIDI that the device takes.

// A panic on the audio path ends the app's audio, so indexing, unwrap,
// expect, panic and unchecked arithmetic are denied. A provably safe site
// gives its reason in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use hapto_ump::Event;

use crate::Instant;
use crate::backend;
use crate::error::OpenError;
use crate::id::{Device, DeviceId, Direction};
use crate::ports::{OpenDevices, OutputSlot, Port, Ports};
use crate::ring::{Consumer, Producer, ring};

// What a backend's output thread does with its ring, which only a backend
// has.
#[cfg(any(hapto_backend, test))]
mod feed;
#[cfg(any(hapto_backend, test))]
mod sysex;

#[cfg(hapto_backend)]
pub(crate) use feed::{Feed, Next, Takes};
// WinMM and ALSA send bytes, and CoreMIDI and Windows MIDI Services packets.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) use feed::ByteSink;
#[cfg(any(windows, target_os = "macos"))]
pub(crate) use feed::Sink;
#[cfg(windows)]
pub(crate) use sysex::SYSEX_BYTES;

/// How many outputs may be open at once.
pub const MAX_OUTPUTS: usize = 16;

/// Makes the app's MIDI out, with room in each output for `room` events
/// waiting to go, and splits it into [`Outputs`] for the main thread and
/// [`OutputsWriter`] for the audio thread.
///
/// Every output's room is allocated here, so opening a device later
/// allocates only on the main thread and the device's own thread. The events
/// of a block wait in an output's room until their frames' times, while the
/// next block's arrive, so the room holds two blocks of the most MIDI a
/// block can send.
///
/// What a slow device hasn't taken yet waits in the room too. An event holds
/// six bytes of a SysEx, so a dump of 24 KB to a synth on a DIN cable needs
/// room for 4,096 events. An event that finds no room is dropped and counted.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, Event, Instant, outputs};
///
/// // Two blocks of up to 2,048 events.
/// let (mut outputs, mut writer) = outputs(2 * 2048);
/// // On the main thread, a virtual port found by name.
/// for device in Devices::new().outputs() {
///     if device.name().starts_with("loopMIDI") {
///         let _ = outputs.open(device);
///     }
/// }
///
/// // On the audio thread, once per block, a MIDI 2.0 note-on at frame 0,
/// // which goes out when its time comes, in the MIDI that the device takes.
/// let sent = [Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
/// writer.write(Instant::now(), 48_000.0, &sent);
/// ```
#[must_use]
pub fn outputs(room: usize) -> (Outputs, OutputsWriter) {
    let (producers, consumers): (Vec<_>, Vec<_>) = (0..MAX_OUTPUTS).map(|_| ring(room)).unzip();
    let signals: Vec<Arc<backend::Signal>> = (0..MAX_OUTPUTS)
        .map(|_| Arc::new(backend::Signal::new()))
        .collect();
    let outputs = Outputs {
        ports: Ports::new(consumers),
        signals: signals.iter().map(Arc::clone).collect(),
        _shared: crate::OneThreadAtATime::default(),
    };
    let writer = OutputsWriter {
        rings: producers.into_iter().zip(signals).collect(),
    };
    (outputs, writer)
}

/// The main thread's side of the app's MIDI out, with the open devices.
///
/// [`OutputsWriter::write`] hands every device what the plugin sends, and
/// [`OutputsWriter::write_to`] the device in one [`OutputSlot`]. A device
/// takes every message that it is handed, whatever its group. A MIDI 1.0
/// device has no groups, and a MIDI 2.0 device through Windows MIDI Services
/// or CoreMIDI takes each message on its own group.
///
/// Open the outputs that the player chose, not every one that the list has. A
/// virtual port that is both an input and an output, such as the "Midi
/// Through" that nearly every Linux has, sends the plugin's MIDI back to it.
/// A plugin that passes on what it gets then plays one note for good.
///
/// - A device found gone when the output sends to it closes at the next
///   [`tick`](Self::tick).
/// - One that leaves while nothing is sent closes once the system's list
///   drops it.
/// - Every output closes when this drops. An app that ends through
///   `std::process::exit`, or on macOS through AppKit's Quit, drops nothing by
///   itself, so it drops this first, or the notes that are on stay on.
/// - However a device closes, its thread first ends every note and pedal
///   that the device holds down of what it sent, as [`OutputsWriter`]
///   says. What it can't end, as when the device left, ends once an output
///   opens on that device again.
///
/// A close waits up to two seconds for the device's thread to end. Past
/// that, the thread is stuck in the driver, so the close leaves it behind
/// with the device and the output's room, and returns. When several outputs
/// close as this drops, they all wait at the same time.
///
/// Open: with Windows 10's WDM driver, unplugging a device during a long
/// SysEx leaves the send stuck in the driver for good, and every later read
/// of WinMM's device list waits behind it. A close goes on past it, and
/// [`Devices::tick`](crate::Devices::tick) waits a second for the read once
/// and then keeps the last list. So until the app starts again, devices that
/// come or go aren't seen, and none opens through WinMM. Short messages are
/// safe, and any app that sends a long message through WinMM meets the same
/// hang.
///
/// Thread: main.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, outputs};
///
/// let mut devices = Devices::new();
/// let (mut outputs, _writer) = outputs(2 * 2048);
///
/// // At each tick, close the devices that went.
/// for device in &devices.tick().removed {
///     outputs.close(device.id());
/// }
/// for device in outputs.tick() {
///     println!("{} left", device.name());
/// }
/// // First of all and then once a second, open those of the player's choice
/// // that aren't open. One that left may be back before the list misses it,
/// // and another app may let go of one that it held.
/// for device in devices.outputs() {
///     if device.name().starts_with("loopMIDI") {
///         let _ = outputs.open(device);
///     }
/// }
/// ```
pub struct Outputs {
    ports: Ports<backend::Output>,
    /// The signal that wakes each output's thread, set by the writer.
    signals: Box<[Arc<backend::Signal>]>,
    _shared: crate::OneThreadAtATime,
}

impl Port for backend::Output {
    type Room = Consumer;

    fn has_left(&self) -> bool {
        backend::Output::has_left(self)
    }

    fn begin_close(&mut self) {
        backend::Output::begin_close(self);
    }

    fn close(self) -> Option<Consumer> {
        backend::Output::close(self)
    }
}

impl fmt::Debug for Outputs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.devices()).finish()
    }
}

impl Outputs {
    /// Opens `device`, unless it is already open.
    ///
    /// # Errors
    ///
    /// Returns an [`OpenError`] if the device did not open.
    pub fn open(&mut self, device: &Device) -> Result<(), OpenError> {
        if device.direction() != Direction::Output {
            return Err(OpenError::NotAnOutput);
        }
        let signals = &self.signals;
        self.ports.open(device, |index, mut consumer| {
            let Some(signal) = signals.get(index) else {
                return Err((OpenError::NoRoom, Some(consumer)));
            };
            // A device doesn't send what a block pushed before it came.
            consumer.clear();
            // The ring counts as read from now on, so the next block's MIDI
            // reaches the device however late its thread starts.
            let reading = consumer.reading();
            backend::Output::open(device, consumer, reading, Arc::clone(signal))
        })
    }

    /// Closes the device that `id` names, if it is open, dropping what it
    /// has not sent, and returns whether it was open.
    pub fn close(&mut self, id: &DeviceId) -> bool {
        self.ports.close(id)
    }

    /// Returns whether the device that `id` names is open.
    pub fn is_open(&self, id: &DeviceId) -> bool {
        self.ports.is_open(id)
    }

    /// Returns the open devices.
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.ports.devices()
    }

    /// Returns the slot of the device that `id` names, or `None` if it isn't
    /// open.
    pub fn slot(&self, id: &DeviceId) -> Option<OutputSlot> {
        self.ports.index_of(id).and_then(OutputSlot::new)
    }

    /// Returns the device open in `slot`, if any.
    pub fn device(&self, slot: OutputSlot) -> Option<&Device> {
        self.ports.device_at(slot.index())
    }

    /// Closes and returns the devices that left while open.
    ///
    /// Call it once per tick. A device that is soon back may never leave the
    /// list, so [`Devices::tick`](crate::Devices::tick) doesn't tell of it.
    /// Open it again while the list has it, as the example of [`Outputs`]
    /// does.
    pub fn tick(&mut self) -> Vec<Device> {
        self.ports.tick()
    }

    /// Takes every event waiting in output `output`'s room, as its device
    /// would, and marks the room read so the writer hands it the next blocks,
    /// or returns `None` if a device is open there.
    ///
    /// A hook for tests, which have no device to send to.
    #[doc(hidden)]
    pub fn take(&mut self, output: usize) -> Option<Vec<(Instant, [u32; 4])>> {
        let consumer = self.ports.free_mut(output)?;
        consumer.set_reading(true);
        let mut taken = Vec::new();
        while let Some(entry) = consumer.pop() {
            taken.push((entry.at, entry.words));
        }
        Some(taken)
    }
}

impl OpenDevices for Outputs {
    fn devices(&self) -> impl Iterator<Item = &Device> {
        Outputs::devices(self)
    }

    fn open(&mut self, device: &Device) -> Result<(), OpenError> {
        Outputs::open(self, device)
    }

    fn close(&mut self, id: &DeviceId) -> bool {
        Outputs::close(self, id)
    }

    fn tick(&mut self) -> Vec<Device> {
        Outputs::tick(self)
    }
}

/// The audio thread's side of the app's MIDI out, which hands each block's
/// MIDI to every open output, each message due at its frame's time.
///
/// Each output queues the plugin's events, one in each slot of its room, in
/// the order the plugin sent them. Its own thread sends each in the MIDI
/// that the device takes:
///
/// - MIDI 1.0, by the specification's Default Translation, to a MIDI 1.0
///   device, and on Linux and macOS to every device, which the kernel or
///   CoreMIDI upgrades again for a MIDI 2.0 one.
/// - The plugin's MIDI 2.0 as it is, through Windows MIDI Services, to a
///   MIDI 2.0 device that takes MIDI 2.0.
///
/// The thread sends each when its time comes, or at once if that has passed,
/// so none goes early or is dropped for being late. On Linux, a burst or a
/// long SysEx goes no faster than the device takes one. A device's first
/// message always begins a message that the plugin sent, however late in a
/// block the device opened.
///
/// - What MIDI 1.0 has no message for is dropped and counted in
///   [`untranslated`](Self::untranslated).
/// - An event past an output's room, a message that its device refused, and
///   a SysEx that it couldn't send whole are dropped and counted in
///   [`dropped`](Self::dropped).
/// - The thread keeps what the device holds down of what it sent. When the
///   output closes, or its room dropped events, which may have been
///   note-offs, it sends a note-off for each note still on and lifts the
///   sostenuto and the damper, and drops a SysEx that a loss broke.
/// - A note-off or a pedal's release that the device refused goes out again
///   until the device takes it, or for a fifth of a second as the output
///   closes.
///
/// Once a block has handed an output its MIDI, the writer wakes the output's
/// thread with a signal that never blocks, so the block's first message
/// leaves as soon as its time comes.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{Event, Instant, outputs};
///
/// let (_outputs, mut writer) = outputs(2 * 2048);
/// // Each block, on the audio thread, once the plugin has played it. The
/// // block's first frame is due now, at 48 kHz, so this controller is due
/// // 10 ms later.
/// let sent = [Event::new(480, [0x40B0_0700, u32::MAX, 0, 0])];
/// writer.write(Instant::now(), 48_000.0, &sent);
/// assert_eq!((writer.dropped(), writer.untranslated()), (0, 0));
/// ```
pub struct OutputsWriter {
    /// Each output's ring, and the signal that wakes its thread.
    rings: Box<[(Producer, Arc<backend::Signal>)]>,
}

impl fmt::Debug for OutputsWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutputsWriter")
            .field("dropped", &self.dropped())
            .field("untranslated", &self.untranslated())
            .finish_non_exhaustive()
    }
}

impl OutputsWriter {
    /// Hands `sent`, a block's MIDI, to every open output, each event due at
    /// `start` (the block's first frame) plus its frame at `rate` frames a
    /// second.
    ///
    /// Each output sends the events in the order of `sent`, so an event at an
    /// earlier frame than the one before it waits behind that one. An output
    /// that its device starts to read while the block is handed over takes
    /// the next block on, so it never takes a block from its middle. An event
    /// past an output's room is dropped and counted in
    /// [`dropped`](Self::dropped).
    ///
    /// Thread: audio. Allocates nothing, and wakes each output it handed MIDI
    /// with a signal that never blocks.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn write(&mut self, start: Instant, rate: f64, sent: &[Event]) {
        let mut read = [false; MAX_OUTPUTS];
        for (read, (ring, _)) in read.iter_mut().zip(self.rings.iter()) {
            *read = ring.is_read();
        }
        self.hand(read, start, rate, sent);
    }

    /// Hands `sent` to the output in `slot` alone, as [`write`](Self::write)
    /// hands it to every open output.
    ///
    /// An app calls it once for each output that a block's MIDI goes to, such
    /// as the output that pairs with the input that a message came from. Each
    /// call checks whether a device reads the output, so an output that a
    /// device starts to read between two calls gets the second call's MIDI
    /// and not the first's.
    ///
    /// An output holds its notes until it gets their note-offs or closes. So
    /// an app that no longer hands an output its MIDI closes it with
    /// [`Outputs::close`], or its notes go on.
    ///
    /// A slot with no open device takes nothing, and nothing is counted as
    /// dropped.
    ///
    /// Thread: audio. Allocates nothing, and wakes the output if it handed it
    /// MIDI.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi_devices::{Event, Instant, OutputSlot, outputs};
    ///
    /// let (_outputs, mut writer) = outputs(2 * 2048);
    /// // The first packet of a MIDI-CI message, for the device in the third
    /// // slot and no other.
    /// let start = [Event::new(0, [0x3016_7E7F, 0x0D70_0000, 0, 0])];
    /// let slot = OutputSlot::new(2).expect("a slot");
    /// writer.write_to(slot, Instant::now(), 48_000.0, &start);
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn write_to(&mut self, slot: OutputSlot, start: Instant, rate: f64, sent: &[Event]) {
        let mut read = [false; MAX_OUTPUTS];
        if let (Some(read), Some((ring, _))) =
            (read.get_mut(slot.index()), self.rings.get(slot.index()))
        {
            *read = ring.is_read();
        }
        self.hand(read, start, rate, sent);
    }

    /// Hands `sent` to each output that `read` marks, as
    /// [`write`](Self::write) says, and wakes each one.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    fn hand(&mut self, read: [bool; MAX_OUTPUTS], start: Instant, rate: f64, sent: &[Event]) {
        if sent.is_empty() || !read.contains(&true) {
            return;
        }
        let nanos_per_frame = if rate > 0.0 { 1e9 / rate } else { 0.0 };
        for event in sent {
            let after = (f64::from(event.offset) * nanos_per_frame) as u64;
            let due = start.after(Duration::from_nanos(after));
            for ((ring, _), &read) in self.rings.iter_mut().zip(&read) {
                if read {
                    ring.push(due, event.words);
                }
            }
        }
        for ((_, signal), &read) in self.rings.iter().zip(&read) {
            if read {
                signal.set();
            }
        }
    }

    /// Returns how many events and messages the open outputs have dropped:
    /// events past an output's room, messages that a device refused, and
    /// SysEx that a device couldn't take whole. A refused note-off counts
    /// even if the device takes it at a later try.
    ///
    /// A drop for lack of room means that the device sends too slowly for
    /// what the plugin sends.
    pub fn dropped(&self) -> u64 {
        self.rings.iter().map(|(ring, _)| ring.dropped()).sum()
    }

    /// Returns how many messages the outputs have dropped because MIDI 1.0
    /// has no message for them, counted once for each open output.
    ///
    /// These are not losses, which [`dropped`](Self::dropped) counts and
    /// after which an output ends the notes that its device holds.
    pub fn untranslated(&self) -> u64 {
        self.rings.iter().map(|(ring, _)| ring.untranslated()).sum()
    }
}

#[cfg(test)]
mod tests;
