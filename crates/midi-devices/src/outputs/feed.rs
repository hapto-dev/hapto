//! What an output's thread does with its ring, whatever the system. It sends
//! each event once it is due, in the MIDI that the device takes, joins a
//! SysEx to send it whole, and keeps what the device holds down, so that a
//! loss or a close ends it.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hapto_ump::{Bytes, Downgrade, Event, EventList, MessageType, Upgrade};

use super::sysex::OutgoingSysex;
use crate::Instant;
use crate::group::on_group_1;
use crate::held::Held;
use crate::id::DeviceId;
use crate::ring::Consumer;

/// The MIDI that a device takes, which decides what the feed sends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only Windows MIDI Services sends packets")
)]
pub(crate) enum Takes {
    /// MIDI 1.0 with no groups, as a device that takes bytes does. Each
    /// message is downgraded, and every group's messages count on one set of
    /// channels.
    Midi1,
    /// MIDI 1.0 packets, each on its own group, as a UMP device whose
    /// protocol is MIDI 1.0 takes them. Each message is downgraded.
    Midi1Packets,
    /// MIDI 2.0 packets, as they came.
    Midi2,
    /// MIDI 2.0 packets for a device that declares the MIDI 2.0 Protocol
    /// alone and no jitter-reduction timestamps, as the app's own endpoint
    /// does. A MIDI 1.0 channel voice message is upgraded to MIDI 2.0, and a
    /// utility message, such as a JR Timestamp, and a UMP Stream message,
    /// which the endpoint replies to itself, are dropped and counted.
    #[cfg_attr(
        not(any(windows, target_os = "macos", test)),
        expect(
            dead_code,
            reason = "only Windows and macOS make the app's own endpoint"
        )
    )]
    Midi2Only,
}

/// What an output's thread sends with: its device, as the system reaches
/// it.
pub(crate) trait Sink {
    /// Sends `words`, one packet that is no part of a 7-bit SysEx, and
    /// returns whether the device took it.
    fn packet(&mut self, words: [u32; 4]) -> bool;

    /// Sends `bytes`, a whole SysEx from its start (0xF0) to its end (0xF7)
    /// that came on `group`, and returns whether the device took all of it.
    ///
    /// A sink whose driver keeps the buffer takes its memory out of `bytes`.
    fn sysex(&mut self, group: u8, bytes: &mut Vec<u8>) -> bool;

    /// Returns whether a send found the device gone, so it takes nothing more.
    fn has_left(&self) -> bool;
}

/// A sink that sends MIDI 1.0 bytes, which carry no group.
///
/// Its feed takes [`Takes::Midi1`], so the feed hands it only messages that
/// bytes carry. It counts any other packet as refused.
pub(crate) trait ByteSink {
    /// Sends `bytes`, one MIDI 1.0 message other than a SysEx, its status
    /// first, and returns whether the device took it.
    fn short(&mut self, bytes: &[u8]) -> bool;

    /// Sends `bytes`, a whole SysEx from its start (0xF0) to its end (0xF7),
    /// and returns whether the device took all of it.
    ///
    /// A sink whose driver keeps the buffer takes its memory out of `bytes`.
    fn sysex(&mut self, bytes: &mut Vec<u8>) -> bool;

    /// Returns whether a send found the device gone, so it takes nothing more.
    fn has_left(&self) -> bool;
}

impl<S: ByteSink> Sink for S {
    fn packet(&mut self, words: [u32; 4]) -> bool {
        Bytes::of(words).is_some_and(|bytes| self.short(&bytes))
    }

    fn sysex(&mut self, _group: u8, bytes: &mut Vec<u8>) -> bool {
        ByteSink::sysex(self, bytes)
    }

    fn has_left(&self) -> bool {
        ByteSink::has_left(self)
    }
}

/// The most messages that one MIDI 1.0 message becomes in an upgrade.
const UPGRADED: usize = 4;

/// How long until a note-off that the device refused is sent again.
const AGAIN: Duration = Duration::from_millis(10);

/// How long a close goes on sending what the device refuses.
const CLOSE_TRIES: Duration = Duration::from_millis(200);

/// What devices still held when their outputs closed, because they had left
/// or took nothing, for the next output that opens on each. A synth behind a
/// MIDI interface keeps its power, and its notes, while the interface is
/// unplugged.
///
/// The process keeps it and not the app's `Outputs`, because an app may make
/// those anew when the same unplug took its audio device.
static STILL_ON: Mutex<Vec<(DeviceId, Held)>> = Mutex::new(Vec::new());

fn still_on() -> MutexGuard<'static, Vec<(DeviceId, Held)>> {
    STILL_ON.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What an output's thread does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// Goes on at once.
    Now,
    /// Waits for the signal, because nothing waits to be sent.
    ///
    /// A step that sent something returns [`Now`](Self::Now) instead. Its send
    /// may have waited for the device and taken a signal that came meanwhile,
    /// so the thread looks at its stop and its ring again.
    Signal,
    /// Waits this long, until the next event is due, or for the signal.
    After(Duration),
}

/// An output's thread's side of its ring.
pub(crate) struct Feed {
    device: DeviceId,
    takes: Takes,
    /// What the device holds down of what the output sent it, or may hold,
    /// because a message that it refused can still reach it.
    held: Held,
    /// What the events so far leave down, whether or not the device took
    /// them. What it holds beside this, it refused to end.
    wanted: Held,
    /// Whether the device refused a message since it last ended all that it
    /// was to end.
    owed: bool,
    sysex: OutgoingSysex,
    /// The upgrade of MIDI 1.0 for [`Takes::Midi2Only`], and the room for
    /// what one message becomes, both allocated once.
    upgrade: Upgrade,
    upgraded: EventList,
}

impl Feed {
    /// Returns a feed that has sent nothing, for `device`, which takes
    /// `takes`, with the room of a SysEx and of an upgrade allocated, on the
    /// output's thread.
    ///
    /// Its first steps end what the last output on the device couldn't.
    pub(crate) fn new(device: DeviceId, takes: Takes) -> Feed {
        let mut still_on = still_on();
        let held = still_on
            .iter()
            .position(|(id, _)| *id == device)
            .map(|at| still_on.swap_remove(at).1);
        Feed {
            device,
            takes,
            owed: held.is_some(),
            held: held.unwrap_or(Held::EMPTY),
            wanted: Held::new(),
            sysex: OutgoingSysex::new(),
            upgrade: Upgrade::new(),
            upgraded: EventList::with_capacity(UPGRADED),
        }
    }

    /// Sends through `sink` what the event at the head of `ring` becomes in
    /// the MIDI that the device takes, once it is due by `now`, and returns
    /// what to do next.
    ///
    /// An event whose time has passed goes at once, and none is dropped for
    /// being late. A loss in the ring before the event, or after the last one
    /// with nothing pushed since, first ends every note and pedal that the
    /// device holds down and drops a SysEx under way.
    ///
    /// A note-off or a pedal's release that the device refused goes out
    /// before the next event, or [`AGAIN`] later if none comes.
    pub(crate) fn step(&mut self, ring: &mut Consumer, now: Instant, sink: &mut impl Sink) -> Next {
        if self.owed {
            self.end_unwanted(sink);
            if !self.owed {
                return Next::Now;
            }
        }
        let Some(entry) = ring.peek() else {
            if ring.take_loss_at_end() {
                self.lose(sink);
                return Next::Now;
            }
            return if self.owed {
                Next::After(AGAIN)
            } else {
                Next::Signal
            };
        };
        if entry.at > now {
            let wait = entry.at.since(now);
            return Next::After(if self.owed { wait.min(AGAIN) } else { wait });
        }
        let before = ring.last();
        ring.pop();
        if entry.mark.lost_since(before) {
            self.lose(sink);
        }
        self.send(entry.words, ring, sink);
        Next::Now
    }

    /// Sets the MIDI that the device takes to `takes`, for the events that
    /// come next, as when the device settles its protocol after it opened.
    /// The notes and pedals that it holds down still end on their groups.
    #[cfg(any(windows, test))]
    pub(crate) fn set_takes(&mut self, takes: Takes) {
        self.takes = takes;
    }

    /// Sends through `sink` the messages that end every note and pedal that
    /// the device holds down, as the output closes, and counts on `ring` those
    /// that the device didn't take within [`CLOSE_TRIES`]. The next output on
    /// the device sends those.
    pub(crate) fn close(&mut self, ring: &Consumer, sink: &mut impl Sink) {
        self.close_by(ring, sink, Instant::now, std::thread::sleep);
    }

    /// Closes as [`close`](Self::close) says, by the clock that `now` reads
    /// and `sleep` waits on, so that a test can give it a clock of its own.
    fn close_by(
        &mut self,
        ring: &Consumer,
        sink: &mut impl Sink,
        now: impl Fn() -> Instant,
        sleep: impl Fn(Duration),
    ) {
        self.release(sink);
        let start = now();
        while self.owed && !sink.has_left() && now().since(start) < CLOSE_TRIES {
            sleep(AGAIN);
            self.end_unwanted(sink);
        }
        if !self.owed {
            return;
        }
        still_on().push((self.device.clone(), self.held.clone()));
        self.held.release(&Held::EMPTY, |_| {
            ring.count_dropped();
            true
        });
        self.owed = false;
    }

    /// Ends what the device holds after the ring lost events, which may have
    /// been note-offs, and drops a SysEx that may have lost a packet.
    fn lose(&mut self, sink: &mut impl Sink) {
        self.release(sink);
        self.sysex.cut();
    }

    /// Ends everything that the device holds.
    fn release(&mut self, sink: &mut impl Sink) {
        self.wanted = Held::new();
        self.end_unwanted(sink);
    }

    /// Ends what the device holds and the events so far don't leave down,
    /// until the device refuses one.
    fn end_unwanted(&mut self, sink: &mut impl Sink) {
        let takes = self.takes;
        self.owed = false;
        let owed = &mut self.owed;
        self.held.release(&self.wanted, |ending| {
            let words = match takes {
                Takes::Midi1 | Takes::Midi1Packets => ending.midi1(),
                Takes::Midi2 | Takes::Midi2Only => ending.midi2(),
            };
            let taken = takes_packet(sink, words);
            *owed = !taken;
            taken
        });
    }

    /// Sends what the event `words` becomes in the MIDI that the device
    /// takes, and counts on `ring` what MIDI 1.0 has no message for.
    fn send(&mut self, words: [u32; 4], ring: &Consumer, sink: &mut impl Sink) {
        let event = Event::new(0, words);
        match self.takes {
            Takes::Midi1 | Takes::Midi1Packets => {
                let untranslated =
                    Downgrade::translate(&event, |packet| self.pass(packet, ring, sink));
                ring.count_untranslated(untranslated);
            }
            Takes::Midi2 => self.pass(event, ring, sink),
            Takes::Midi2Only => {
                let kind = event.message_type();
                if kind == MessageType::UTILITY || kind == MessageType::STREAM {
                    ring.count_dropped();
                    return;
                }
                // The list is taken out while its packets go, and an empty
                // list allocates nothing.
                let mut upgraded =
                    std::mem::replace(&mut self.upgraded, EventList::with_capacity(0));
                upgraded.clear();
                self.upgrade.event(&event, &mut upgraded);
                for packet in upgraded.as_slice() {
                    self.pass(*packet, ring, sink);
                }
                self.upgraded = upgraded;
            }
        }
    }

    /// Sends `packet`, or the SysEx that it ends once it is whole, and keeps
    /// what it holds down.
    fn pass(&mut self, packet: Event, ring: &Consumer, sink: &mut impl Sink) {
        let sysex = &mut self.sysex;
        if sysex.join(&packet, ring) && !sink.sysex(packet.group(), &mut sysex.bytes) {
            ring.count_dropped();
        }
        if packet.message_type() == MessageType::SYSEX7 {
            return;
        }
        let counted = match self.takes {
            Takes::Midi1 => on_group_1(packet.words),
            Takes::Midi1Packets | Takes::Midi2 | Takes::Midi2Only => packet.words,
        };
        self.wanted.read(counted);
        if takes_packet(sink, packet.words) {
            self.held.read(counted);
        } else {
            self.held.read_refused(counted);
            self.owed = true;
            ring.count_dropped();
        }
    }
}

/// Sends `words` through `sink` and returns whether the device took them. One
/// that left takes nothing, though ALSA and CoreMIDI answer that it did.
fn takes_packet(sink: &mut impl Sink, words: [u32; 4]) -> bool {
    !sink.has_left() && sink.packet(words)
}

#[cfg(test)]
mod tests;
