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
//!
//! An output on one of the app's own endpoints sends on the endpoint's
//! source instead, MIDI 2.0 as the plugin sent it, each message on its own
//! group.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use hapto_ump::{MessageType, SysEx7};
use objc2::rc::autoreleasepool;
use objc2_core_midi::MIDITimeStamp;

use super::client::OutputPort;
use super::endpoint::{Endpoint, Presence, Protocol};
use super::events::Outgoing;
use super::own::{self, Shared};
use super::signal::Signal;
use super::time;
use crate::Instant;
use crate::error::OpenError;
use crate::group::on_group_1;
use crate::id::{Device, DeviceId, Direction};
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
    /// Where the output sends, which says when it has left.
    watched: Watched,
}

/// What says that an output's device has left.
#[derive(Debug)]
enum Watched {
    /// A device's destination, which leaves CoreMIDI's list.
    Device(Presence),
    /// One of the app's own endpoints, which is dropped.
    Own(Arc<Shared>),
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
        let left = Arc::new(AtomicBool::new(false));
        let (target, watched) = if let Some(shared) = own::find(device.id()) {
            (Target::Own(Arc::clone(&shared)), Watched::Own(shared))
        } else {
            let Some(presence) = Presence::find(Direction::Output, device.id()) else {
                return Err((OpenError::Gone, Some(consumer)));
            };
            let port = match OutputPort::new(&format!("out: {}", device.name())) {
                Ok(port) => port,
                Err(why) => return Err((why, Some(consumer))),
            };
            (
                Target::Port(port, presence.endpoint()),
                Watched::Device(presence),
            )
        };
        let stop = Stop::default();
        let thread_stop = stop.clone();
        // One of the app's own endpoints ends the output before it goes.
        let running = match &target {
            Target::Own(shared) => Some(shared.add_output(stop.clone(), Arc::clone(&signal))),
            Target::Port(..) => None,
        };
        let sender = Sender::new(Line::new(target), Arc::clone(&left));
        let wake = Arc::clone(&signal);
        let id = device.id().clone();
        Worker::spawn("hapto midi out", stop, wake, move || {
            let (_reading, _running) = (reading, running);
            run(id, sender, consumer, &signal, &thread_stop)
        })
        .map(|worker| Output {
            worker,
            left,
            watched,
        })
        .ok_or((OpenError::NoMemory, None))
    }

    /// Returns whether the device left while open, or the app's own
    /// endpoint was dropped.
    pub(crate) fn has_left(&self) -> bool {
        self.left.load(Ordering::Acquire)
            || match &self.watched {
                Watched::Device(presence) => presence.has_left(),
                Watched::Own(shared) => shared.is_dropped(),
            }
    }

    /// Tells the thread to end, which [`close`](Self::close) then waits for.
    pub(crate) fn begin_close(&mut self) {
        // CoreMIDI may take a send to a device that is offline, so the
        // thread is told that it ends no note there.
        if self.has_left() {
            self.left.store(true, Ordering::Release);
        }
        self.worker.begin_stop();
    }

    /// Closes the device, dropping what it hadn't sent, and returns its
    /// ring's consumer.
    ///
    /// The thread ends the notes that the device holds down before it
    /// returns.
    pub(crate) fn close(mut self) -> Option<Consumer> {
        self.begin_close();
        self.worker.stop()
    }
}

/// Runs the output's thread, which sends each event when it is due, ends
/// what the device holds down when `stop` is set, and returns the ring's
/// consumer.
fn run(
    device: DeviceId,
    mut sender: Sender,
    mut ring: Consumer,
    signal: &Signal,
    stop: &Stop,
) -> Consumer {
    let mut feed = Feed::new(device, sender.line.takes);
    while !stop.is_set() {
        // A pool for what CoreMIDI may autorelease in a send, which would stay
        // until the thread ends.
        match autoreleasepool(|_| feed.step(&mut ring, Instant::now(), &mut sender)) {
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
    /// Sends the packet `words` on group 1 to a MIDI 1.0 device, or as it is
    /// to a MIDI 2.0 one or the app's own endpoint.
    fn packet(&mut self, words: [u32; 4]) -> bool {
        let words = match self.line.takes {
            Takes::Midi1 => on_group_1(words),
            _ => words,
        };
        self.send(|line| line.add(words))
    }

    /// Sends the SysEx in 7-bit packets, on group 1 to a MIDI 1.0 device and
    /// on its own group to any other. A SysEx longer than one list goes out
    /// across lists, and the first list that CoreMIDI refuses drops the rest.
    fn sysex(&mut self, group: u8, bytes: &mut Vec<u8>) -> bool {
        let group = match self.line.takes {
            Takes::Midi1 => 0,
            _ => group,
        };
        let data = bytes.get(1..bytes.len().saturating_sub(1)).unwrap_or(&[]);
        self.send(|line| {
            let mut sent = Ok(());
            SysEx7::packets(group, data, |packet| {
                if sent.is_ok() {
                    sent = line.add(packet);
                }
            });
            sent
        })
    }

    fn has_left(&self) -> bool {
        self.left.load(Ordering::Acquire)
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

/// Where an output sends.
enum Target {
    /// A device's destination, through a port of the app's client.
    Port(OutputPort, Endpoint),
    /// One of the app's own endpoints, whose source the app sends on.
    Own(Arc<Shared>),
}

/// Where an output sends, and the list that it fills for each send.
struct Line {
    target: Target,
    /// The MIDI that the lists carry.
    takes: Takes,
    list: Outgoing,
}

impl Line {
    /// Returns a line to `target`, with lists of MIDI 1.0 for a device,
    /// which CoreMIDI upgrades for a MIDI 2.0 one, and of MIDI 2.0 for the
    /// app's own endpoint. A MIDI 2.0 device gets each message on its own
    /// group, because the list shows no other way to its groups.
    fn new(target: Target) -> Line {
        let (protocol, takes) = match &target {
            Target::Port(_, device) if device.is_whole_device() => {
                (Protocol::Midi1, Takes::Midi1Packets)
            }
            Target::Port(..) => (Protocol::Midi1, Takes::Midi1),
            Target::Own(_) => (Protocol::Midi2, Takes::Midi2Only),
        };
        Line {
            target,
            takes,
            list: Outgoing::new(protocol),
        }
    }

    /// Adds the packet `words`, after sending the list if it is full.
    fn add(&mut self, words: [u32; 4]) -> Result<(), OpenError> {
        let length = MessageType::of(words[0]).words();
        if !self.list.has_room(length) {
            self.flush()?;
        }
        // A port's destination reads 0 as now. A virtual source, as the
        // app's own endpoint's is, reads it as 0, so the source stamps
        // what it sends with the host's time.
        let stamp = match self.target {
            Target::Port(..) => NOW,
            Target::Own(_) => time::host_now(),
        };
        self.list.push(stamp, &words[..length]);
        Ok(())
    }

    /// Sends what the list holds, and empties it even if CoreMIDI returns an
    /// error.
    fn flush(&mut self) -> Result<(), OpenError> {
        if self.list.is_empty() {
            return Ok(());
        }
        let sent = match &self.target {
            Target::Port(port, destination) => port.send(*destination, &self.list),
            Target::Own(shared) => shared.send(&self.list),
        };
        self.list.clear();
        sent
    }
}
