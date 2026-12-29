//! One open input, which is an input port of the app's client connected to
//! the device's source. CoreMIDI calls the port's block with what the device
//! sends, on a thread of its own.
//!
//! The port receives the source's own MIDI version, so CoreMIDI translates
//! nothing. A MIDI 1.0 source's messages go into the ring on group 1, as a
//! host merges devices, and the reader upgrades them by Hapto's own rules.
//! A MIDI 2.0 source's packets go into the ring on their own groups, through
//! a `UmpFeed`, which keeps each group's SysEx in one piece. Each message
//! keeps the time that CoreMIDI stamped it with, and a MIDI 2.0 source's
//! SysEx the time of its end.
//!
//! The block takes a lock that a close also takes, so CoreMIDI's thread may
//! wait briefly while a close takes the ring back.
//!
//! An input on one of the app's own endpoints has no port. The block of the
//! endpoint's destination reads into its ring, as `own` says.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hapto_ump::Packets;
use objc2_core_midi::MIDITimeStamp;

use super::client::InputPort;
use super::endpoint::{Presence, Protocol};
use super::own::{self, Shared};
use super::{events, time};
use crate::error::OpenError;
use crate::group::on_group_1;
use crate::id::{Device, Direction};
use crate::ring::Producer;
use crate::ump_feed::UmpFeed;

/// An input, which reads into its ring while open.
pub(crate) struct Input(From);

/// Where an input reads from.
enum From {
    /// A device's source, through a port of the app's client.
    Device {
        /// The port, which stops reading when it drops.
        port: InputPort,
        /// What the port's block reads into, taken back at the close.
        reading: Arc<Mutex<Option<Reading>>>,
        presence: Presence,
    },
    /// One of the app's own endpoints, whose block reads into the ring.
    Own(Arc<Shared>),
}

impl Input {
    /// Opens `device` to read into `producer`'s ring.
    ///
    /// On an error, the producer comes back.
    pub(crate) fn open(
        device: &Device,
        producer: Producer,
    ) -> Result<Input, (OpenError, Option<Producer>)> {
        if let Some(shared) = own::find(device.id()) {
            return match shared.attach(producer) {
                Ok(()) => Ok(Input(From::Own(shared))),
                Err(producer) => Err((OpenError::InUse, Some(producer))),
            };
        }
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
            Ok(port) => Ok(Input(From::Device {
                port,
                reading,
                presence,
            })),
            Err(why) => Err((why, lock(&reading).take().map(Reading::into_producer))),
        }
    }

    /// Returns whether the device left while open, or the app's own
    /// endpoint was dropped.
    pub(crate) fn has_left(&self) -> bool {
        match &self.0 {
            From::Device { presence, .. } => presence.has_left(),
            From::Own(shared) => shared.is_dropped(),
        }
    }

    /// Closes the device and returns its ring's producer.
    pub(crate) fn close(self) -> Option<Producer> {
        match self.0 {
            From::Device { port, reading, .. } => {
                drop(port);
                // A call of the block after this finds no reading, so it
                // pushes nothing.
                let reading = lock(&reading).take();
                reading.map(Reading::into_producer)
            }
            From::Own(shared) => shared.detach(),
        }
    }
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            From::Device { port, presence, .. } => f
                .debug_struct("Input")
                .field("port", port)
                .field("presence", presence)
                .finish_non_exhaustive(),
            From::Own(_) => f.debug_struct("Input").finish_non_exhaustive(),
        }
    }
}

fn lock(reading: &Mutex<Option<Reading>>) -> MutexGuard<'_, Option<Reading>> {
    reading.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The feed into the ring that an input reads into, and the MIDI version its
/// source speaks.
struct Reading {
    feed: UmpFeed,
    protocol: Protocol,
}

impl Reading {
    fn new(producer: Producer, protocol: Protocol) -> Reading {
        Reading {
            feed: UmpFeed::new(producer),
            protocol,
        }
    }

    /// Reads one packet of a list, `words` of UMP stamped `stamp`.
    fn read(&mut self, stamp: MIDITimeStamp, words: &[u32]) {
        let at = time::instant(stamp);
        // A message that the packet's end cuts short is dropped.
        for event in Packets::new(words, 0).flatten() {
            match self.protocol {
                Protocol::Midi1 => self.feed.ring().push(at, on_group_1(event.words)),
                Protocol::Midi2 => self.feed.push(at, event.words),
            }
        }
    }

    /// Returns the ring's producer.
    ///
    /// A SysEx under way is left as it came, with no end, because the
    /// close's mark that follows breaks it in the reader, as on WinMM and
    /// ALSA.
    fn into_producer(self) -> Producer {
        self.feed.into_ring()
    }
}
