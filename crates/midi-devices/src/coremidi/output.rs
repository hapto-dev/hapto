//! One open output, which is an output port of the app's client and the
//! thread that sends what the audio thread hands it, each message at its
//! frame's time.
//!
//! The audio thread never calls CoreMIDI. It pushes events, each stamped with
//! its due time, into the output's ring and sets the output's signal. The
//! output's thread sleeps until the next event is due or the signal wakes it,
//! then sends what is due through the shared [`Feed`], which downgrades it to
//! MIDI 1.0. Unlike the ALSA backend's output, it paces nothing.
//!
//! Each list that the thread sends holds one message or one SysEx, on group
//! 1, as it would be if sent as bytes to a MIDI 1.0 device. So a packet that
//! holds part of a SysEx holds nothing else, as CoreMIDI asks. CoreMIDI
//! upgrades the lists for a MIDI 2.0 device.
//!
//! A close ends the notes and pedals that the output left on, and nothing
//! else, because CoreMIDI shares a device among apps, and turning every note
//! off would also cut off another app's notes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hapto_ump::{MessageType, SysEx7};
use objc2_core_midi::MIDITimeStamp;

use super::client::OutputPort;
use super::endpoint::{Endpoint, Presence, Protocol};
use super::events::Outgoing;
use super::signal::Signal;
use crate::Instant;
use crate::error::OpenError;
use crate::group::on_group_1;
use crate::id::{Device, Direction};
use crate::outputs::{Feed, Next, Sink, Takes};
use crate::ring::{Consumer, Reading};
use crate::worker::{Stop, Worker};

/// The stamp that CoreMIDI reads as now.
const NOW: MIDITimeStamp = 0;

/// An output, which sends from its ring while open and closes when it drops.
#[derive(Debug)]
pub(crate) struct Output {
    worker: Worker<Consumer>,
    /// Set once a send found the destination gone.
    left: Arc<AtomicBool>,
    presence: Presence,
}

impl Output {
    /// Opens `device` to send what `consumer`'s ring holds, with `reading`
    /// marking the ring as read and `signal` waking its thread.
    ///
    /// On an error, the consumer comes back, unless the thread failed to
    /// start and took it.
    pub(crate) fn open(
        device: &Device,
        consumer: Consumer,
        reading: Reading,
        signal: Arc<Signal>,
    ) -> Result<Output, (OpenError, Option<Consumer>)> {
        let Some(presence) = Presence::find(Direction::Output, device.id()) else {
            return Err((OpenError::Gone, Some(consumer)));
        };
        let port = match OutputPort::new(&format!("out: {}", device.name())) {
            Ok(port) => port,
            Err(why) => return Err((why, Some(consumer))),
        };
        let left = Arc::new(AtomicBool::new(false));
        let sender = Sender::new(Line::new(port, presence.endpoint()), Arc::clone(&left));
        let stop = Stop::default();
        let thread_stop = stop.clone();
        let wake = Arc::clone(&signal);
        Worker::spawn("hapto midi out", stop, wake, move || {
            let _reading = reading;
            run(sender, consumer, &signal, &thread_stop)
        })
        .map(|worker| Output {
            worker,
            left,
            presence,
        })
        .ok_or((OpenError::NoMemory, None))
    }

    /// Returns whether the device left while open.
    pub(crate) fn has_left(&self) -> bool {
        self.left.load(Ordering::Acquire) || self.presence.has_left()
    }

    /// Closes the device, dropping what it hadn't sent, and returns its
    /// ring's consumer.
    ///
    /// The thread ends the notes that the device holds down before it
    /// returns.
    pub(crate) fn close(mut self) -> Option<Consumer> {
        self.worker.stop()
    }
}

/// Runs the output's thread, which sends each event when it is due, ends
/// what the device holds down when `stop` is set, and returns the ring's
/// consumer.
fn run(mut sender: Sender, mut ring: Consumer, signal: &Signal, stop: &Stop) -> Consumer {
    let mut feed = Feed::new(Takes::Midi1);
    while !stop.is_set() {
        match feed.step(&mut ring, Instant::now(), &mut sender) {
            Next::Now => {}
            Next::Signal => signal.wait(None),
            Next::After(wait) => signal.wait(Some(wait)),
        }
    }
    feed.close(&ring, &mut sender);
    ring
}

/// What the output's thread sends with.
struct Sender {
    line: Line,
    /// Set once a send found the destination gone.
    left: Arc<AtomicBool>,
}

impl Sink for Sender {
    /// Sends the MIDI 1.0 packet `words` on group 1.
    fn packet(&mut self, words: [u32; 4]) -> bool {
        self.send(|line| line.add(on_group_1(words)))
    }

    /// Sends the SysEx in 7-bit packets on group 1. A SysEx longer than one
    /// list goes out across lists, and the first list that CoreMIDI refuses
    /// drops the rest.
    fn sysex(&mut self, _group: u8, bytes: &mut Vec<u8>) -> bool {
        let data = bytes.get(1..bytes.len().saturating_sub(1)).unwrap_or(&[]);
        self.send(|line| {
            let mut sent = Ok(());
            SysEx7::packets(0, data, |packet| {
                if sent.is_ok() {
                    sent = line.add(packet);
                }
            });
            sent
        })
    }
}

impl Sender {
    fn new(line: Line, left: Arc<AtomicBool>) -> Sender {
        Sender { line, left }
    }

    /// Adds one message or one whole SysEx to the list with `fill`, sends
    /// the list, and returns whether CoreMIDI took all of it. An error that
    /// says the destination is gone marks the output left.
    fn send(&mut self, fill: impl FnOnce(&mut Line) -> Result<(), OpenError>) -> bool {
        let sent = fill(&mut self.line).and_then(|()| self.line.flush());
        if sent == Err(OpenError::Gone) {
            self.left.store(true, Ordering::Release);
        }
        sent.is_ok()
    }
}

/// The port that an output sends through, its destination, and the list that
/// it fills for each send.
struct Line {
    port: OutputPort,
    destination: Endpoint,
    list: Outgoing,
}

impl Line {
    fn new(port: OutputPort, destination: Endpoint) -> Line {
        Line {
            port,
            destination,
            list: Outgoing::new(Protocol::Midi1),
        }
    }

    /// Adds the packet `words`, after sending the list if it is full.
    fn add(&mut self, words: [u32; 4]) -> Result<(), OpenError> {
        let length = MessageType::of(words[0]).words();
        if !self.list.has_room(length) {
            self.flush()?;
        }
        self.list.push(NOW, &words[..length]);
        Ok(())
    }

    /// Sends what the list holds, and empties it even if CoreMIDI returns an
    /// error.
    fn flush(&mut self) -> Result<(), OpenError> {
        if self.list.is_empty() {
            return Ok(());
        }
        let sent = self.port.send(self.destination, &self.list);
        self.list.clear();
        sent
    }
}
