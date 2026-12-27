//! One open output, which sends to one of an endpoint's devices through the
//! endpoint's connection.
//!
//! As a WinMM output does, it sends from a thread of its own, which takes
//! each event from its ring when the event is due and sends it through the
//! shared [`Feed`], in the MIDI that the endpoint takes. Each message goes in
//! a send of its own, and a SysEx goes whole, in as few sends as the
//! connection's limit on one send allows.
//!
//! A close ends the notes and pedals that the output left on, and nothing
//! else, because the service shares an endpoint among apps, and turning
//! every note off would also cut off another app's notes.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hapto_ump::{MessageType, SysEx7};

use super::bindings::MidiSendMessageResults;
use super::connections::Share;
use super::detect::detect;
use super::endpoints::{Place, Route};
use super::watch;
use crate::Instant;
use crate::error::OpenError;
use crate::id::{Device, DeviceId, Direction};
use crate::outputs::{Feed, Next, SYSEX_BYTES, Sink, Takes};
use crate::ring::{Consumer, Reading};
use crate::thread::{Join, Thread};
use crate::windows_backend::{Signal, Timer, raise_priority};

/// How long a close waits for the output's thread to end, before it leaves
/// the thread behind.
const CLOSE_WAIT: Duration = Duration::from_secs(1);

/// The most words that a SysEx's packets take, two for each six of the
/// longest SysEx's bytes.
const SYSEX_WORDS: usize = SYSEX_BYTES.div_ceil(6) * 2;

/// What the output shares with its thread.
#[derive(Default)]
struct Shared {
    /// Set when the output closes, which ends the thread.
    stop: AtomicBool,
    /// Set when a send found the connection closed.
    left: AtomicBool,
}

/// An output, which sends from its ring while open, and closes when it
/// drops.
pub(crate) struct Output {
    device: DeviceId,
    /// Where the device was in the service when it opened.
    place: Place,
    shared: Arc<Shared>,
    /// The output's thread, until the output closes.
    thread: Option<Thread<Consumer>>,
    signal: Arc<Signal>,
    /// Marks the ring as read until the output closes, so the writer hands
    /// a thread that the close leaves behind nothing more.
    reading: Option<Reading>,
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("device", &self.device)
            .field("open", &self.thread.is_some())
            .finish_non_exhaustive()
    }
}

impl Output {
    /// Opens `device` to send what `consumer`'s ring holds, with `reading`
    /// marking the ring as read while the thread runs and `signal` waking
    /// the thread.
    ///
    /// On an error, the consumer comes back, unless the thread failed to
    /// start and took it.
    pub(crate) fn open(
        device: &Device,
        consumer: Consumer,
        reading: Reading,
        signal: Arc<Signal>,
    ) -> Result<Output, (OpenError, Option<Consumer>)> {
        let (Ok(detected), Some(place)) = (detect(), super::place(device.id())) else {
            return Err((OpenError::Gone, Some(consumer)));
        };
        let share = match Share::new(detected, &place) {
            Ok(share) => share,
            Err(why) => return Err((why, Some(consumer))),
        };
        let shared = Arc::new(Shared::default());
        let sender = Sender::new(
            share,
            place.clone(),
            detected.send_now(),
            Arc::clone(&shared),
        );
        let until_close = consumer.reading();
        let thread_signal = Arc::clone(&signal);
        let id = device.id().clone();
        let thread = Thread::spawn("hapto midi out", move || {
            let _reading = reading;
            send(id, sender, &thread_signal, consumer)
        });
        // A thread that didn't start dropped its sender, and so its share.
        let Some(thread) = thread else {
            return Err((OpenError::NoMemory, None));
        };
        Ok(Output {
            device: device.id().clone(),
            place,
            shared,
            thread: Some(thread),
            signal,
            reading: Some(until_close),
        })
    }

    /// Returns whether the device left while open, which it has if a send
    /// found the connection closed, or the list or the app's own endpoint no
    /// longer holds the device where it opened.
    pub(crate) fn has_left(&self) -> bool {
        self.shared.left.load(Ordering::Acquire) || !super::holds(Direction::Output, &self.place)
    }

    /// Tells the thread to end, which [`close`](Self::close) then waits for.
    pub(crate) fn begin_close(&mut self) {
        if let Some(thread) = &mut self.thread {
            thread.ask();
        }
        self.shared.stop.store(true, Ordering::Release);
        drop(self.reading.take());
        self.signal.set();
    }

    /// Closes the device, dropping what it hadn't sent, and returns its
    /// ring's consumer.
    ///
    /// The thread ends the notes that the device holds down before it
    /// returns.
    pub(crate) fn close(mut self) -> Option<Consumer> {
        self.shut()
    }

    /// Ends the thread, waiting for it at most [`CLOSE_WAIT`].
    ///
    /// A send waits up to a second for room in the service's queue, so a
    /// thread can still be in one then. It is left behind, the writer hands
    /// it nothing more, and it gives up its share of the connection when it
    /// ends.
    fn shut(&mut self) -> Option<Consumer> {
        self.begin_close();
        let thread = self.thread.take()?;
        match thread.join_within(CLOSE_WAIT) {
            Join::Ended(consumer) => consumer,
            Join::StillRunning => None,
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.shut();
    }
}

/// Runs the output's thread, which sends each event when it is due, in the
/// MIDI that the endpoint takes. Once the output closes, it ends what the
/// device holds down and returns the ring's consumer.
fn send(device: DeviceId, mut sender: Sender, signal: &Signal, mut ring: Consumer) -> Consumer {
    raise_priority();
    let timer = Timer::new();
    // The count is read before the protocol, so a change between the two
    // is followed at the first wake.
    let mut changes = watch::changes();
    // The app's own endpoint declares the MIDI 2.0 Protocol alone.
    let own = sender.place.route == Route::Own;
    let takes = if own {
        Takes::Midi2Only
    } else {
        sender.takes().unwrap_or(Takes::Midi2)
    };
    let mut feed = Feed::new(device, takes);
    while !sender.is_stopped() {
        match feed.step(&mut ring, Instant::now(), &mut sender) {
            Next::Now => continue,
            Next::Signal => timer.wait(signal, None),
            Next::After(wait) => timer.wait(signal, Some(wait)),
        }
        // The service can settle the endpoint's protocol after it lists the
        // endpoint, so the feed follows the list whenever it changes.
        let latest = watch::changes();
        if latest != changes {
            changes = latest;
            if let Some(takes) = sender.takes().filter(|_| !own) {
                feed.set_takes(takes);
            }
        }
    }
    feed.close(&ring, &mut sender);
    ring
}

/// What the output's thread sends with.
struct Sender {
    share: Share,
    /// Where the device is in the service.
    place: Place,
    /// The timestamp that has the service send a message at once.
    now: u64,
    /// The most words that one send of a SysEx holds.
    per_send: usize,
    /// A SysEx's packets, as they go out, whose room is allocated once.
    words: Vec<u32>,
    shared: Arc<Shared>,
}

impl Sender {
    fn new(share: Share, place: Place, now: u64, shared: Arc<Shared>) -> Sender {
        let limit = share.connection().GetSupportedMaxMidiWordsPerTransmission();
        Sender {
            share,
            place,
            now,
            per_send: per_send(limit),
            words: Vec::with_capacity(SYSEX_WORDS),
            shared,
        }
    }

    fn is_stopped(&self) -> bool {
        self.shared.stop.load(Ordering::Acquire)
    }

    /// Returns the MIDI that the endpoint takes, or `None` if the list no
    /// longer holds it or never did, as for the app's own endpoint, which
    /// takes MIDI 2.0.
    fn takes(&self) -> Option<Takes> {
        watch::takes(&self.place.endpoint)
    }

    /// Sends `words`, whole messages, and returns whether the service took
    /// them.
    ///
    /// A send waits until the service has read the message, or for up to a
    /// second for room in a full queue. One that the service reads too late
    /// counts as not taken, though it still goes out. A result that says the
    /// connection is closed marks the output left.
    fn send(&self, words: &[u32]) -> bool {
        let Ok(count) = u32::try_from(words.len()) else {
            return false;
        };
        let sent = self
            .share
            .connection()
            .SendMultipleMessagesWordArray(self.now, 0, count, words);
        if sent.contains(MidiSendMessageResults::EndpointConnectionClosedOrInvalid) {
            self.shared.left.store(true, Ordering::Release);
        }
        sent.contains(MidiSendMessageResults::Succeeded)
    }
}

impl Sink for Sender {
    fn packet(&mut self, words: [u32; 4]) -> bool {
        let words = self.place.route.onto(words);
        let [first, ..] = words;
        words
            .get(..MessageType::of(first).words())
            .is_some_and(|message| self.send(message))
    }

    /// Sends the SysEx in 7-bit packets on its group, or on the cable's, in
    /// as few sends as the connection's limit allows. A send holds only
    /// whole packets. The first send that fails drops the rest, and so does
    /// a close, which the thread sees between two sends.
    fn sysex(&mut self, group: u8, bytes: &mut Vec<u8>) -> bool {
        let data = bytes.get(1..bytes.len().saturating_sub(1)).unwrap_or(&[]);
        let route = self.place.route;
        self.words.clear();
        SysEx7::packets(group, data, |packet| {
            self.words.extend(route.onto(packet).into_iter().take(2));
        });
        self.words
            .chunks(self.per_send)
            .all(|chunk| !self.is_stopped() && self.send(chunk))
    }

    fn has_left(&self) -> bool {
        self.shared.left.load(Ordering::Acquire)
    }
}

/// The most words in one send of a SysEx, which a synth on a DIN cable takes
/// in a sixth of a second.
///
/// The service refuses a send once nothing has left its queue for a second. A
/// send as long as a connection allows takes such a synth two thirds of
/// that, and longer while another app plays it.
const SEND_WORDS: usize = 170;

/// Returns how many words one send of a SysEx holds under the connection's
/// `limit` on one send and [`SEND_WORDS`]. That is a whole number of 7-bit
/// packets, of two words each, and at least one packet.
fn per_send(limit: u32) -> usize {
    let limit = usize::try_from(limit).map_or(SEND_WORDS, |limit| limit.min(SEND_WORDS));
    (limit / 2).max(1) * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_of_a_sysex_holds_whole_packets_and_at_least_one() {
        assert_eq!(per_send(684), SEND_WORDS);
        assert_eq!(per_send(101), 100);
        assert_eq!(per_send(1), 2);
        assert_eq!(per_send(0), 2);
    }
}
