//! One open input, which is an input port of the app's client connected to
//! the device's source. CoreMIDI calls the port's block with what the device
//! sends, on a thread of its own.
//!
//! The port receives the source's own MIDI version, so CoreMIDI translates
//! nothing. A MIDI 1.0 source's messages go into the ring on group 1, as a
//! host merges devices, and the reader upgrades them by Hapto's own rules.
//! A MIDI 2.0 source's packets go into the ring as they came, on their own
//! groups. Each message keeps the time that CoreMIDI stamped it with.
//!
//! The block takes a lock that a close also takes, so CoreMIDI's thread may
//! wait briefly while a close takes the ring back.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hapto_ump::Packets;
use objc2_core_midi::MIDITimeStamp;

use super::client::InputPort;
use super::endpoint::{Presence, Protocol};
use super::{events, time};
use crate::error::OpenError;
use crate::group::on_group_1;
use crate::id::{Device, Direction};
use crate::ring::Producer;

/// An input, which reads into its ring while open.
pub(crate) struct Input {
    /// The port, which stops reading when it drops.
    port: InputPort,
    /// What the port's block reads into, taken back at the close.
    reading: Arc<Mutex<Option<Reading>>>,
    presence: Presence,
}

impl Input {
    /// Opens `device` to read into `producer`'s ring.
    ///
    /// On an error, the producer comes back.
    pub(crate) fn open(
        device: &Device,
        producer: Producer,
    ) -> Result<Input, (OpenError, Option<Producer>)> {
        let Some(presence) = Presence::find(Direction::Input, device.id()) else {
            return Err((OpenError::Gone, Some(producer)));
        };
        let source = presence.endpoint();
        let protocol = source.protocol();
        let reading = Arc::new(Mutex::new(Some(Reading::new(producer, protocol))));
        let block_reading = Arc::clone(&reading);
        let port = InputPort::connect(
            &format!("in: {}", device.name()),
            source,
            protocol,
            move |list| {
                if let Some(reading) = lock(&block_reading).as_mut() {
                    // SAFETY: CoreMIDI hands the block a whole list that
                    // lives through the call.
                    unsafe {
                        events::for_each_packet(list, |stamp, words| reading.read(stamp, words))
                    };
                }
            },
        );
        match port {
            Ok(port) => Ok(Input {
                port,
                reading,
                presence,
            }),
            Err(why) => Err((why, lock(&reading).take().map(Reading::into_producer))),
        }
    }

    /// Returns whether the device left while open.
    pub(crate) fn has_left(&self) -> bool {
        self.presence.has_left()
    }

    /// Closes the device and returns its ring's producer.
    pub(crate) fn close(self) -> Option<Producer> {
        let Input { port, reading, .. } = self;
        drop(port);
        // A call of the block after this finds no reading, so it pushes
        // nothing.
        let reading = lock(&reading).take();
        reading.map(Reading::into_producer)
    }
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("port", &self.port)
            .field("presence", &self.presence)
            .finish_non_exhaustive()
    }
}

fn lock(reading: &Mutex<Option<Reading>>) -> MutexGuard<'_, Option<Reading>> {
    reading.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The ring that an input reads into, and the MIDI version its source
/// speaks.
struct Reading {
    producer: Producer,
    protocol: Protocol,
}

impl Reading {
    fn new(producer: Producer, protocol: Protocol) -> Reading {
        Reading { producer, protocol }
    }

    /// Reads one packet of a list, `words` of UMP stamped `stamp`.
    fn read(&mut self, stamp: MIDITimeStamp, words: &[u32]) {
        let at = time::instant(stamp);
        // A message that the packet's end cuts short is dropped.
        for event in Packets::new(words, 0).flatten() {
            let words = match self.protocol {
                Protocol::Midi1 => on_group_1(event.words),
                Protocol::Midi2 => event.words,
            };
            self.producer.push(at, words);
        }
    }

    /// Returns the ring's producer.
    ///
    /// A SysEx under way is left as it came, with no end, because the
    /// close's mark that follows breaks it in the reader, as on WinMM and
    /// ALSA.
    fn into_producer(self) -> Producer {
        self.producer
    }
}
