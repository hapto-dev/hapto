//! One open input, with its sequencer client subscribed to the device's port
//! and the thread that reads what the device sends into the input's ring.
//!
//! A MIDI 1.0 device's events become bytes, which a `ByteStream` reads as it
//! does WinMM's, and the reader upgrades them by Hapto's own rules. A
//! MIDI 2.0 device's packets go into the ring as they came, on their own
//! groups.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hapto_ump::{ByteStream, MessageType};

use super::Listed;
use super::seq::{ANNOUNCE, Address, Caps, Client, Incoming, Parser, Streams, Version};
use super::signal::Signal;
use super::worker::{self, Waiter};
use crate::Instant;
use crate::error::OpenError;
use crate::id::{Device, Direction};
use crate::ring::Producer;
use crate::worker::Worker;

/// An input, which reads into its ring while open and closes when it drops.
#[derive(Debug)]
pub(crate) struct Input {
    /// Set once the device's port is gone.
    left: Arc<AtomicBool>,
    worker: Worker<Producer>,
}

impl Input {
    /// Opens `device` to read into `producer`'s ring.
    ///
    /// On an error, the producer comes back, unless the thread failed to
    /// start and took it.
    pub(crate) fn open(
        device: &Device,
        producer: Producer,
    ) -> Result<Input, (OpenError, Option<Producer>)> {
        let Some(listed) = super::find(Direction::Input, device.id()) else {
            return Err((OpenError::Gone, Some(producer)));
        };
        let (client, parser) = match open_client(&listed, device) {
            Ok(opened) => opened,
            Err(why) => return Err((why, Some(producer))),
        };
        let Some(waiter) = Waiter::new(client.poll_fds(), Arc::new(Signal::new())) else {
            return Err((OpenError::NoMemory, Some(producer)));
        };
        let left = Arc::new(AtomicBool::new(false));
        let thread_left = Arc::clone(&left);
        let (address, reading) = (listed.address, Reading::new(producer));
        worker::spawn("hapto midi in", waiter, move |waiter| {
            read(client, parser, address, reading, &thread_left, waiter)
        })
        .map(|worker| Input { left, worker })
        .ok_or((OpenError::NoMemory, None))
    }

    /// Returns whether the device left while open.
    pub(crate) fn has_left(&self) -> bool {
        self.left.load(Ordering::Acquire)
    }

    /// Closes the device and returns its ring's producer.
    pub(crate) fn close(mut self) -> Option<Producer> {
        self.worker.stop()
    }
}

/// Opens a client for `device` at the device's own MIDI version.
///
/// If the kernel refuses that version, the client speaks MIDI 1.0 and the
/// kernel translates. The client's port subscribes to the System client's
/// announcements before the device's port, so it can't miss the device
/// leaving.
pub(super) fn open_client(listed: &Listed, device: &Device) -> Result<(Client, Parser), OpenError> {
    let client = Client::open(Streams::Input, listed.version)
        .or_else(|_| Client::open(Streams::Input, Version::Legacy))?
        .with_input_room();
    let port = client.port(
        &format!("in: {}", device.name()),
        Caps::WRITE | Caps::NO_EXPORT,
    )?;
    let client = client.for_device(port, listed.address);
    client.connect_from(port, ANNOUNCE)?;
    client.connect_from(port, listed.address)?;
    if !super::is_at(device, listed.address) {
        return Err(OpenError::Gone);
    }
    let parser = Parser::new().ok_or(OpenError::NoMemory)?;
    Ok((client, parser))
}

/// Runs the input's thread, which reads what the device at `address` sends
/// into the ring, stamped as it arrives, and returns the ring's producer
/// when the input stops it.
fn read(
    mut client: Client,
    mut parser: Parser,
    address: Address,
    mut reading: Reading,
    left: &AtomicBool,
    mut waiter: Waiter,
) -> Producer {
    while !waiter.is_stopping() {
        if !waiter.wait(None) {
            continue;
        }
        let at = Instant::now();
        client.read(&mut parser, |incoming| match incoming {
            Incoming::Packet(words) => reading.packet(at, words),
            Incoming::Bytes(bytes) => reading.bytes(at, bytes),
            Incoming::Announced(change) if change.ends(address) => {
                left.store(true, Ordering::Release);
                // Here as well as in the device's close, which waits for the
                // main thread, so what the device held down ends now.
                reading.producer.close(at);
            }
            Incoming::Overrun => reading.lose(),
            Incoming::Announced(_) | Incoming::Other => {}
        });
    }
    reading.into_producer()
}

/// The ring that an input reads into, with a MIDI 1.0 device's byte stream,
/// read onto group 1 as a host merges devices.
struct Reading {
    producer: Producer,
    stream: ByteStream,
}

impl Reading {
    fn new(producer: Producer) -> Reading {
        Reading {
            producer,
            stream: ByteStream::new(0),
        }
    }

    fn bytes(&mut self, at: Instant, bytes: &[u8]) {
        let producer = &mut self.producer;
        self.stream.read(bytes, |words| producer.push(at, words));
    }

    fn packet(&mut self, at: Instant, words: [u32; 4]) {
        self.producer.push(at, trimmed(words));
    }

    /// Tells the reader that messages were lost, which ends what the device
    /// holds down and drops the SysEx under way.
    fn lose(&mut self) {
        self.stream = ByteStream::new(0);
        self.producer.lose();
    }

    /// Closes the device in the ring, and returns the ring's producer.
    ///
    /// The thread does it before the client closes, which may take the kernel
    /// longer than the input's close waits. A SysEx under way is left as it
    /// came, with no end, because the close breaks it in the reader, as on
    /// WinMM.
    fn into_producer(mut self) -> Producer {
        self.producer.close(Instant::now());
        self.producer
    }
}

/// Returns the packet that `words` hold, with the words past its length
/// zeroed.
fn trimmed(mut words: [u32; 4]) -> [u32; 4] {
    let length = MessageType::of(words[0]).words();
    for word in words.iter_mut().skip(length) {
        *word = 0;
    }
    words
}

#[cfg(test)]
mod tests {
    use hapto_ump::{SysEx7, SysExForm};

    use super::*;

    #[test]
    fn a_loss_ends_nothing_itself_and_forgets_a_midi_1_sysex_under_way() {
        let (producer, mut consumer) = crate::ring::ring(8);
        let mut reading = Reading::new(producer);
        reading.bytes(Instant::from_nanos(1), &[0xF0, 1, 2, 3, 4, 5, 6, 7]);
        let before = consumer.pop().expect("the SysEx's start").mark;
        reading.lose();
        // The rest of the SysEx, and then a note.
        reading.bytes(Instant::from_nanos(2), &[8, 9, 0xF7]);
        reading.bytes(Instant::from_nanos(3), &[0x90, 0x3C, 100]);
        let note = consumer.pop().expect("the note");
        assert_eq!(note.words[0], 0x2090_3C64);
        assert!(note.mark.lost_since(before));
        assert_eq!(consumer.dropped(), 1);
    }

    #[test]
    fn a_close_leaves_a_sysex_under_way_with_no_end() {
        let (producer, mut consumer) = crate::ring::ring(8);
        let mut reading = Reading::new(producer);
        // Seven data bytes: a start of six goes into the ring, and the
        // seventh waits for the SysEx's next byte.
        reading.bytes(Instant::from_nanos(1), &[0xF0, 1, 2, 3, 4, 5, 6, 7]);
        let _producer = reading.into_producer();
        let forms: Vec<SysExForm> = std::iter::from_fn(|| consumer.pop())
            .filter_map(|entry| SysEx7::decode(entry.words).map(|packet| packet.form))
            .collect();
        assert_eq!(forms, [SysExForm::Start], "the close's mark ends it");
    }
}
