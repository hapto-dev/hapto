//! One open output, with its sequencer client connected to the device's port
//! and the thread that sends what the audio thread hands it, each message at
//! its frame's time.
//!
//! The audio thread never calls alsa-lib. It pushes events, each stamped with
//! its due time, into the output's ring and sets the output's signal. The
//! output's thread sleeps until the next event is due or the signal wakes it,
//! then sends what is due through the shared [`Feed`], which downgrades it to
//! the MIDI 1.0 that the client speaks.
//!
//! The kernel drops an event that doesn't fit the room left in a card's
//! buffer, and everything that an app hasn't read once more waits than the
//! app has room for. It tells the sender of neither. So everything is paced
//! by the port's [`Room`], and a send waits out the pace before it returns. A
//! SysEx goes out as one event where the port has room for it, because some
//! synths take each event for a whole SysEx, and because another app's
//! message may land between two events.
//!
//! A close ends the notes and pedals that the output left on, and nothing
//! else, because the sequencer shares a device among apps, and turning every
//! note off would also cut off another app's notes.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::Listed;
use super::backlog::Backlog;
use super::seq::{ANNOUNCE, Address, Caps, Client, Incoming, Parser, SendError, Streams, Version};
use super::signal::Signal;
use super::worker::{self, Waiter};
use crate::Instant;
use crate::error::OpenError;
use crate::id::{Device, DeviceId, Direction};
use crate::outputs::{ByteSink, Feed, Next, Takes};
use crate::ring::{Consumer, Reading};
use crate::worker::Worker;

/// How long until a card's port that had no room is asked again.
const ASK_AGAIN: Duration = Duration::from_millis(1);
/// How long a send waits for the pace once the output has begun to close,
/// before it gives up, so a device that never drains can't hold the close.
const CLOSE_WAIT: Duration = Duration::from_secs(1);
/// The longest piece of a SysEx, in bytes, that a closing output still waits
/// to send. A cable takes it in 82 ms.
const LAST_PIECE: usize = 256;

/// An output, which sends from its ring while open and closes when it drops.
#[derive(Debug)]
pub(crate) struct Output {
    /// Set once the device's port is gone.
    left: Arc<AtomicBool>,
    worker: Worker<Consumer>,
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
        let Some(listed) = super::find(Direction::Output, device.id()) else {
            return Err((OpenError::Gone, Some(consumer)));
        };
        let line = match Line::open(&listed, device) {
            Ok(line) => line,
            Err(why) => return Err((why, Some(consumer))),
        };
        let Some(waiter) = Waiter::new(line.client.poll_fds(), signal) else {
            return Err((OpenError::NoMemory, Some(consumer)));
        };
        let left = Arc::new(AtomicBool::new(false));
        let thread_left = Arc::clone(&left);
        let (id, address) = (device.id().clone(), listed.address);
        worker::spawn("hapto midi out", waiter, move |waiter| {
            // The ring is read until the thread ends, however it ends, so
            // the writer never pushes into a ring that nobody reads.
            let _reading = reading;
            let sender = Sender {
                line,
                address,
                waiter,
                left: &thread_left,
                stopping_since: None,
            };
            send(id, sender, consumer)
        })
        .map(|worker| Output { left, worker })
        .ok_or((OpenError::NoMemory, None))
    }

    /// Returns whether the device left while open.
    pub(crate) fn has_left(&self) -> bool {
        self.left.load(Ordering::Acquire)
    }

    /// Tells the thread to end, which [`close`](Self::close) then waits for.
    pub(crate) fn begin_close(&mut self) {
        self.worker.begin_stop();
    }

    /// Closes the device, dropping what it hadn't sent, and returns its
    /// ring's consumer.
    ///
    /// The thread ends the notes that the device holds down before it
    /// returns, and a send gives up a second into the close. The thread then
    /// disconnects, which the kernel may hold up for ten seconds if the device
    /// takes nothing, so the close waits for a limited time.
    pub(crate) fn close(mut self) -> Option<Consumer> {
        self.worker.stop()
    }
}

/// Runs the output's thread, which sends each event when it is due, ends
/// what the device holds down when the output stops it, and returns the
/// ring's consumer.
fn send(device: DeviceId, mut sender: Sender<'_>, mut ring: Consumer) -> Consumer {
    let mut feed = Feed::new(device, Takes::Midi1);
    while !sender.waiter.is_stopping() {
        match feed.step(&mut ring, Instant::now(), &mut sender) {
            Next::Now => {}
            Next::Signal => sender.wait(None),
            Next::After(wait) => sender.wait(Some(wait)),
        }
    }
    feed.close(&ring, &mut sender);
    let line = &sender.line;
    line.client.disconnect(line.port, sender.address);
    ring
}

/// What the output's thread sends with: its client, the device's port, and
/// what wakes the thread.
struct Sender<'a> {
    line: Line,
    /// The device's port.
    address: Address,
    waiter: Waiter,
    /// Set once the device's port is gone.
    left: &'a AtomicBool,
    /// When a send first found the output closing while it waited for the
    /// pace.
    stopping_since: Option<Instant>,
}

impl ByteSink for Sender<'_> {
    fn short(&mut self, bytes: &[u8]) -> bool {
        self.send(Outgoing::Message(bytes))
    }

    /// Sends the SysEx a piece at a time, each once the pace allows it, and
    /// returns whether all of it was sent.
    ///
    /// A close is seen between two pieces, and what is left of the SysEx is
    /// not sent, so the close waits for one piece at most. A device that
    /// takes it in pieces still has one SysEx, because only its last piece
    /// holds its end.
    fn sysex(&mut self, bytes: &mut Vec<u8>) -> bool {
        for piece in bytes.chunks(self.line.pace.room.piece) {
            if self.waiter.is_stopping() || !self.send(Outgoing::Piece(piece)) {
                return false;
            }
        }
        true
    }

    fn has_left(&self) -> bool {
        self.left.load(Ordering::Acquire)
    }
}

impl Sender<'_> {
    /// Sends `outgoing` once the pace allows it, and returns whether the
    /// device took it.
    ///
    /// The wait gives up once the device has left or the output has been
    /// closing for [`CLOSE_WAIT`]. A piece of a SysEx longer than
    /// [`LAST_PIECE`] gives up as the close begins, because it would fill the
    /// card's buffer ahead of the note-offs.
    fn send(&mut self, outgoing: Outgoing<'_>) -> bool {
        loop {
            match self.line.send(outgoing, Instant::now()) {
                Sent::Went => return true,
                Sent::Refused => return false,
                Sent::Wait(wait) => {
                    if self.waiter.is_stopping() {
                        let since = *self.stopping_since.get_or_insert_with(Instant::now);
                        if outgoing.is_piece_over(LAST_PIECE)
                            || Instant::now().since(since) >= CLOSE_WAIT
                        {
                            return false;
                        }
                    }
                    self.wait(Some(wait));
                    if self.has_left() {
                        return false;
                    }
                }
            }
        }
    }

    /// Waits until the signal is set, the client has an event to read or
    /// `timeout` passes, and marks the output left if the client read that
    /// the device left.
    fn wait(&mut self, timeout: Option<Duration>) {
        if self.waiter.wait(timeout) && self.heard_left() {
            self.left.store(true, Ordering::Release);
        }
    }

    /// Returns whether the client has read, since the last call, that the
    /// device left.
    fn heard_left(&mut self) -> bool {
        let address = self.address;
        let mut left = false;
        let Line { client, parser, .. } = &mut self.line;
        client.read(parser, |incoming| {
            if let Incoming::Announced(change) = incoming
                && change.ends(address)
            {
                left = true;
            }
        });
        left
    }
}

/// The client an output sends with, and the pace it keeps.
pub(super) struct Line {
    client: Client,
    parser: Parser,
    port: u8,
    pace: Pace,
    /// Tells what waits at a card's port, where the system does.
    backlog: Option<Backlog>,
    /// The device's port.
    address: Address,
}

/// What one send carries.
#[derive(Clone, Copy)]
enum Outgoing<'a> {
    /// A whole MIDI 1.0 message other than a SysEx.
    Message(&'a [u8]),
    /// A piece of a SysEx.
    Piece(&'a [u8]),
}

impl Outgoing<'_> {
    /// Returns whether this is a piece of a SysEx longer than `most` bytes.
    fn is_piece_over(self, most: usize) -> bool {
        matches!(self, Outgoing::Piece(piece) if piece.len() > most)
    }
}

/// What came of a send.
enum Sent {
    Went,
    /// The device has no room yet, so the send waits this long.
    Wait(Duration),
    /// Refused for good.
    Refused,
}

impl Line {
    /// Opens a MIDI 1.0 client whose port subscribes to the System client's
    /// announcements before it connects to the device at `address`, so it
    /// can't miss the device leaving.
    pub(super) fn open(listed: &Listed, device: &Device) -> Result<Line, OpenError> {
        let address = listed.address;
        let client = Client::open(Streams::Duplex, Version::Legacy)?;
        let caps = Caps::READ | Caps::WRITE | Caps::NO_EXPORT;
        let port = client.port(&format!("out: {}", device.name()), caps)?;
        let client = client.for_device(port, address);
        client.connect_from(port, ANNOUNCE)?;
        client.connect_to(port, address)?;
        if !super::is_at(device, address) {
            return Err(OpenError::Gone);
        }
        let parser = Parser::new().ok_or(OpenError::NoMemory)?;
        let backlog = Backlog::open(listed);
        let mut room = Room::of(listed);
        if let Some(app) = client.room_at(address.client) {
            room = room.holding(app.events);
        } else if listed.card.is_some() && backlog.is_none() {
            // Nothing tells what waits there, nor may alsa-lib say that the
            // card speaks MIDI 2.0. Its page then holds 512 note-offs, so half
            // as many go ahead, and a SysEx goes in small pieces.
            room.ahead = room.ahead.min(768.0);
            room.piece = room.piece.min(256);
        }
        Ok(Line {
            client,
            parser,
            port,
            pace: Pace::new(room, Instant::now()),
            backlog,
            address,
        })
    }

    /// Returns how long from `now` until `outgoing` may go, or `None` if it
    /// may go now.
    ///
    /// The pace only guesses how fast a port drains, so the kernel is asked
    /// what still waits there wherever it tells. A card's file takes longer to
    /// read than a short message to send, so for one it is read only where the
    /// pace has no room. It is read before each piece of a SysEx, because
    /// another app's messages may wait there too.
    fn wait_for(&mut self, outgoing: Outgoing<'_>, now: Instant) -> Option<Duration> {
        let units = self.pace.room.units(outgoing);
        let wait = self.pace.room_in(units, now);
        let is_message = matches!(outgoing, Outgoing::Message(_));
        if wait.is_none() && is_message && self.backlog.is_some() {
            return None;
        }
        let Some(waiting) = self.waiting() else {
            return wait;
        };
        self.pace.found(waiting);
        self.pace
            .room_in(units, now)
            .map(|wait| wait.min(ASK_AGAIN))
    }

    /// Returns how many units wait at the port now, or `None` where nothing
    /// tells.
    fn waiting(&mut self) -> Option<usize> {
        match &mut self.backlog {
            Some(card) => Some(card.waiting()?.div_ceil(self.pace.room.buffered)),
            None => {
                let app = self.client.room_at(self.address.client)?;
                Some(app.events.saturating_sub(app.free))
            }
        }
    }

    /// Sends `outgoing` if the pace allows it now.
    fn send(&mut self, outgoing: Outgoing<'_>, now: Instant) -> Sent {
        if let Some(wait) = self.wait_for(outgoing, now) {
            return Sent::Wait(wait);
        }
        let units = self.pace.room.units(outgoing);
        let sent = match outgoing {
            Outgoing::Message(message) => self.client.send(&mut self.parser, self.port, message),
            Outgoing::Piece(piece) => self.client.send_sysex(self.port, piece),
        };
        match sent {
            Ok(()) => {
                self.pace.sent(units);
                Sent::Went
            }
            // The device's buffer is full after all, so the pace treats the
            // port as full, and the send waits for it to drain.
            Err(SendError::Full) => {
                self.pace.fill(now);
                Sent::Wait(self.pace.room_in(units, now).unwrap_or_default())
            }
            Err(SendError::Refused) => Sent::Refused,
        }
    }
}

/// The room of a port for what it hasn't taken yet, counted in units of what
/// the kernel keeps it in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Room {
    /// The bytes of a SysEx that one unit holds. Any other message fits one,
    /// except in a buffer of bytes.
    unit: usize,
    /// The units that an event with a SysEx takes beside those that hold its
    /// bytes.
    header: usize,
    /// The bytes that one unit takes in a card's buffer.
    buffered: usize,
    /// The units that may wait there, less than the kernel holds, because
    /// other apps may send to the port too.
    ahead: f64,
    /// The units that the port is taken to drain in a second.
    per_second: f64,
    /// The longest piece of a SysEx sent as one event, in bytes, which fits
    /// the port once nothing else waits there.
    piece: usize,
}

impl Room {
    /// A card's port, with a page of bytes that drains as a MIDI cable does,
    /// at 31,250 baud and ten bits a byte.
    const CARD: Room = Room {
        unit: 1,
        header: 0,
        buffered: 1,
        ahead: 2048.0,
        per_second: 3125.0,
        piece: 4000,
    };
    /// A virtual card's port, which another app reads from a page of bytes.
    /// Nothing tells what waits there. The pace holds while the app reads every
    /// 80 ms, and leaves room for what other apps send.
    const VIRTUAL_CARD: Room = Room {
        ahead: 768.0,
        per_second: 38_400.0,
        piece: 256,
        ..Room::CARD
    };
    /// A MIDI 2.0 card's port, with a page of packets of up to eight bytes, of
    /// which it takes as many as a cable carries notes.
    const MIDI2_CARD: Room = Room {
        unit: 6,
        header: 0,
        buffered: 8,
        ahead: 256.0,
        per_second: 3125.0 / 3.0,
        piece: 256,
    };
    /// Another app's port, with the 200 events that the kernel holds for an
    /// app that asks for no more, and 28 bytes of a SysEx in each. The pace is
    /// a guess for a port of the kernel's own, such as Midi Through, behind
    /// which nothing tells what waits. It holds while the app there reads
    /// every 20 ms.
    const APP: Room = Room {
        unit: 28,
        header: 1,
        buffered: 1,
        ahead: 100.0,
        per_second: 5_000.0,
        piece: 4000,
    };
    /// The port of an app that speaks MIDI 2.0, for which the kernel makes a
    /// SysEx one event for each packet.
    const MIDI2_APP: Room = Room {
        unit: 6,
        header: 0,
        piece: 256,
        ..Room::APP
    };

    /// Returns the room of the port `listed`.
    fn of(listed: &Listed) -> Room {
        match (listed.card.is_some(), listed.version) {
            (true, _) if !listed.is_hardware => Room::VIRTUAL_CARD,
            (true, Version::Legacy) => Room::CARD,
            (true, Version::UmpMidi1 | Version::UmpMidi2) => Room::MIDI2_CARD,
            (false, Version::Legacy) => Room::APP,
            (false, Version::UmpMidi1 | Version::UmpMidi2) => Room::MIDI2_APP,
        }
    }

    /// Returns the room of an app for which the kernel holds `events`. A
    /// quarter of them stays free for what other apps send.
    fn holding(self, events: usize) -> Room {
        let ahead = events * 3 / 4;
        let longest = ahead.saturating_sub(self.header).max(1) * self.unit;
        Room {
            ahead: ahead as f64,
            piece: self.piece.min(longest),
            ..self
        }
    }

    /// Returns how many units `outgoing` takes.
    fn units(&self, outgoing: Outgoing<'_>) -> usize {
        match outgoing {
            Outgoing::Message(bytes) => bytes.len().div_ceil(self.unit),
            Outgoing::Piece(bytes) => self.header + bytes.len().div_ceil(self.unit),
        }
    }
}

/// How much of what a port has been sent still waits there, if it drains as
/// its [`Room`] says.
#[derive(Debug)]
struct Pace {
    room: Room,
    /// The units that wait.
    held: f64,
    at: Instant,
}

impl Pace {
    fn new(room: Room, now: Instant) -> Pace {
        Pace {
            room,
            held: 0.0,
            at: now,
        }
    }

    /// Returns how long from `now` until `units` more fit, or `None` if they
    /// fit now. An empty port takes anything.
    fn room_in(&mut self, units: usize, now: Instant) -> Option<Duration> {
        self.drain(now);
        let over = self.held + units as f64 - self.room.ahead;
        (self.held > 0.0 && over > 0.0)
            .then(|| Duration::from_secs_f64(over.min(self.held) / self.room.per_second))
    }

    fn sent(&mut self, units: usize) {
        self.held += units as f64;
    }

    /// Takes `units`, which the kernel says wait now, for what waits.
    fn found(&mut self, units: usize) {
        self.held = units as f64;
    }

    /// Treats the port as full at `now`.
    fn fill(&mut self, now: Instant) {
        self.drain(now);
        self.held = self.held.max(self.room.ahead);
    }

    fn drain(&mut self, now: Instant) {
        let gone = now.since(self.at).as_secs_f64() * self.room.per_second;
        self.held = (self.held - gone).max(0.0);
        self.at = self.at.max(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Instant = Instant::from_nanos(1_000_000_000);

    #[test]
    fn a_card_is_kept_half_a_page_ahead_of_a_cable() {
        let mut pace = Pace::new(Room::CARD, START);
        assert_eq!(pace.room_in(4000, START), None, "an empty port takes all");
        pace.sent(4000);
        // 1,953 bytes over the limit, so the wait is 1,953 / 3,125 seconds.
        assert_eq!(
            pace.room_in(1, START),
            Some(Duration::from_secs_f64(1953.0 / 3125.0))
        );
        // A second on, 875 bytes are held, and 1,173 more fit.
        let later = START.after(Duration::from_secs(1));
        assert_eq!(pace.room_in(1173, later), None);
        assert!(pace.room_in(1174, later).is_some());
        // What is longer than the limit goes once nothing waits.
        assert_eq!(
            pace.room_in(4000, later),
            Some(Duration::from_secs_f64(875.0 / 3125.0))
        );
    }

    #[test]
    fn a_virtual_card_takes_a_dense_stream_on_time_and_keeps_room_free() {
        let mut pace = Pace::new(Room::VIRTUAL_CARD, START);
        // A second of 3,000 messages a second.
        for at in 0..3000 {
            let now = START.after(Duration::from_micros(at * 333));
            assert_eq!(pace.room_in(3, now), None, "message {at}");
            pace.sent(3);
        }
        // What goes out while the app doesn't read for 80 ms fits its page.
        let room = Room::VIRTUAL_CARD;
        assert!(room.ahead + room.per_second * 0.08 < 4096.0);
    }

    #[test]
    fn only_a_virtual_card_gets_a_virtual_cards_room() {
        let card = |is_hardware, version| {
            Room::of(&Listed {
                address: Address {
                    client: 24,
                    port: 0,
                },
                name: String::new(),
                key: String::new(),
                place: 0,
                version,
                caps: Caps::WRITE,
                card: Some(1),
                is_hardware,
            })
        };
        assert_eq!(card(false, Version::Legacy), Room::VIRTUAL_CARD);
        assert_eq!(card(true, Version::Legacy), Room::CARD);
        assert_eq!(card(true, Version::UmpMidi2), Room::MIDI2_CARD);
    }

    #[test]
    fn an_app_is_kept_100_events_ahead() {
        let mut pace = Pace::new(Room::APP, START);
        for _ in 0..100 {
            assert_eq!(pace.room_in(1, START), None);
            pace.sent(1);
        }
        // One event over, at 5,000 a second.
        assert_eq!(pace.room_in(1, START), Some(Duration::from_micros(200)));
    }

    #[test]
    fn a_sysex_takes_an_event_of_its_own_beside_those_of_its_bytes() {
        let bytes = [0; 29];
        assert_eq!(Room::APP.units(Outgoing::Piece(&bytes)), 3);
        assert_eq!(Room::APP.units(Outgoing::Message(&bytes[..3])), 1);
        assert_eq!(Room::CARD.units(Outgoing::Piece(&bytes)), 29);
    }

    #[test]
    fn an_app_that_holds_few_events_gets_a_sysex_in_pieces_that_fit() {
        for events in [1, 2, 10, 200, 2000] {
            let room = Room::APP.holding(events);
            let piece = vec![0; room.piece];
            let units = room.units(Outgoing::Piece(&piece));
            assert!(units <= events.max(2), "{units} of {events}");
        }
        assert_eq!(Room::APP.holding(200).piece, 4000);
    }

    #[test]
    fn the_longest_piece_fits_what_the_kernel_holds() {
        // A page of bytes, a page of packets of eight bytes, and 200 events.
        for (room, holds) in [
            (Room::CARD, 4096.0),
            (Room::MIDI2_CARD, 512.0),
            (Room::APP, 200.0),
            (Room::MIDI2_APP, 200.0),
        ] {
            let piece = vec![0; room.piece];
            let units = room.units(Outgoing::Piece(&piece));
            assert!((units as f64) < holds, "{room:?}");
            assert!(room.ahead <= holds / 2.0, "{room:?}");
        }
    }

    #[test]
    fn a_device_that_says_it_is_full_is_given_time_to_drain() {
        let mut pace = Pace::new(Room::CARD, START);
        pace.sent(3);
        pace.fill(START);
        assert_eq!(
            pace.room_in(256, START),
            Some(Duration::from_secs_f64(256.0 / 3125.0))
        );
    }
}
