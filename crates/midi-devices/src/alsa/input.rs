//! One open input, with its sequencer client subscribed to the device's port
//! and the thread that reads what the device sends into the input's ring.
//!
//! A MIDI 1.0 device's events become bytes, which a `ByteStream` reads as it
//! does WinMM's, and the reader upgrades them by Hapto's own rules. A
//! MIDI 2.0 device's packets go into the ring on their own groups, through a
//! `UmpFeed`, which keeps each group's SysEx in one piece.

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
use crate::ump_feed::UmpFeed;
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
fn open_client(listed: &Listed, device: &Device) -> Result<(Client, Parser), OpenError> {
    let client = Client::open(Streams::Input, listed.version)
        .or_else(|_| Client::open(Streams::Input, Version::Legacy))?
        .with_input_room()
        .for_device(listed.address);
    let port = client.port(
        &format!("in: {}", device.name()),
        Caps::WRITE | Caps::NO_EXPORT,
    )?;
    client.connect_from(port, ANNOUNCE)?;
    client.connect_from(port, listed.address)?;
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
            }
            Incoming::Overrun => reading.cut(at),
            Incoming::Announced(_) | Incoming::Other => {}
        });
    }
    reading.into_producer()
}

/// The feed into the ring that an input reads into, which takes a MIDI 2.0
/// device's packets, with a MIDI 1.0 device's byte stream, read onto group 1
/// as a host merges devices.
struct Reading {
    feed: UmpFeed,
    stream: ByteStream,
}

impl Reading {
    fn new(producer: Producer) -> Reading {
        Reading {
            feed: UmpFeed::new(producer),
            stream: ByteStream::new(0),
        }
    }

    fn bytes(&mut self, at: Instant, bytes: &[u8]) {
        let ring = self.feed.ring();
        self.stream.read(bytes, |words| ring.push(at, words));
    }

    fn packet(&mut self, at: Instant, words: [u32; 4]) {
        self.feed.push(at, trimmed(words));
    }

    /// Ends any SysEx under way with the part that came, and drops the rest
    /// of it.
    ///
    /// It runs after an overrun, so the reader never holds a SysEx with a
    /// gap, as after a WinMM driver's error.
    fn cut(&mut self, at: Instant) {
        let ring = self.feed.ring();
        self.stream.cut(|words| ring.push(at, words));
        self.feed.cut(at);
    }

    /// Returns the ring's producer.
    ///
    /// A SysEx under way is left as it came, with no end, because the
    /// close's mark that follows breaks it in the reader, as on WinMM.
    fn into_producer(self) -> Producer {
        self.feed.into_ring()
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
