//! The keyboard that the app shows for a plugin that takes MIDI, under
//! `cargo hapto dev`: how its notes reach the plugin's blocks, and which
//! keys it lights.
//!
//! The window's page posts each key that goes down or up. The main thread
//! makes it a MIDI 2.0 note on the first group's first channel and puts it
//! in a ring, which the next block reads first, at frame 0, ahead of the
//! devices' MIDI. A second ring tells the main thread of each note that a
//! device plays, so the page lights a device's keys too.

#[cfg(test)]
mod tests;
mod window;

use std::sync::Arc;

use hapto_host::midi::Key;
use hapto_host::standalone::Port;
use hapto_host::{Event, KeySet, MAX_EVENTS};
use hapto_ump::{Attribute, ChannelMessage, ChannelVoice};

use crate::ring::{Entry, Ring};

pub(crate) use window::Keyboard;

/// The keyboard's notes that can wait for a block, more than hands play
/// between two blocks.
const PLAYED_ROOM: usize = 64;

/// The devices' notes that can wait for the main thread's tick.
const HEARD_ROOM: usize = 256;

/// The velocity of each note that the keyboard plays, 0.8 of the full
/// 65535.
const VELOCITY: u16 = 52_428;

/// A key that goes down or up, on the first group's first channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    /// The key goes down.
    On(Key),
    /// The key goes up.
    Off(Key),
}

impl Note {
    /// Reads the note of a MIDI 2.0 packet, on any group and channel, or
    /// returns `None` for any other message.
    ///
    /// Thread: any. Allocates nothing.
    pub(crate) fn read(words: [u32; 4]) -> Option<Note> {
        match ChannelVoice::decode(words)?.message {
            ChannelMessage::NoteOn { note, .. } => Some(Note::On(Key::from_wire(note))),
            ChannelMessage::NoteOff { note, .. } => Some(Note::Off(Key::from_wire(note))),
            _ => None,
        }
    }

    /// Returns the note's MIDI 2.0 packet, as the keyboard plays it.
    pub(crate) fn words(self) -> [u32; 4] {
        let message = match self {
            Note::On(key) => ChannelMessage::NoteOn {
                note: key.wire(),
                velocity: VELOCITY,
                attribute: Attribute::NONE,
            },
            Note::Off(key) => ChannelMessage::NoteOff {
                note: key.wire(),
                velocity: 0,
                attribute: Attribute::NONE,
            },
        };
        let voice = ChannelVoice {
            group: 0,
            channel: 0,
            message,
        };
        voice.words()
    }
}

/// What the keyboard's page posts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Posted {
    /// The page has loaded, and shows no key lit.
    Ready,
    /// A key went down or up, under the mouse or a key of the computer's.
    Note(Note),
}

impl Posted {
    /// Reads a message of the page's: `ready`, `down 60` or `up 60`. Any
    /// other text is `None`.
    pub(crate) fn read(text: &str) -> Option<Posted> {
        if text == "ready" {
            return Some(Posted::Ready);
        }
        let (what, number) = text.split_once(' ')?;
        let key = Key::new(number.parse().ok()?)?;
        match what {
            "down" => Some(Posted::Note(Note::On(key))),
            "up" => Some(Posted::Note(Note::Off(key))),
            _ => None,
        }
    }
}

/// The keyboard's two rings, which the main thread and the stream's audio
/// thread share. The app keeps one for its run, so each stream that it
/// starts plays the same keyboard.
#[derive(Debug)]
pub(crate) struct Link {
    /// The keyboard's notes, from the main thread to the audio thread.
    played: Ring,
    /// The devices' notes, from the audio thread to the main thread.
    heard: Ring,
}

impl Link {
    /// Makes one with nothing waiting. Allocates.
    pub(crate) fn new() -> Arc<Link> {
        Arc::new(Link {
            played: Ring::with_room(PLAYED_ROOM),
            heard: Ring::with_room(HEARD_ROOM),
        })
    }

    /// Queues `note` for frame 0 of the plugin's next block, and returns
    /// whether it fit.
    ///
    /// Thread: main.
    pub(crate) fn play(&self, note: Note) -> bool {
        self.played.push(entry(note.words()))
    }

    /// Takes each note that a device played since the last call, in order.
    ///
    /// Thread: main.
    pub(crate) fn heard(&self, mut each: impl FnMut(Note)) {
        while let Some(entry) = self.heard.pop() {
            if let Some(note) = Note::read(entry.words) {
                each(note);
            }
        }
    }
}

/// The keyboard's notes on the main thread, on their way to the link. A
/// note-off that finds the ring full is kept and sent again, so that no note
/// is left sounding.
#[derive(Debug)]
pub(crate) struct Sender {
    link: Arc<Link>,
    /// The keys whose note-off found the ring full.
    owed: KeySet,
}

impl Sender {
    /// Makes one that plays through `link`, with nothing owed.
    pub(crate) fn new(link: Arc<Link>) -> Sender {
        Sender {
            link,
            owed: KeySet::EMPTY,
        }
    }

    /// Plays `note`, after the note-offs that are owed. A note-on that
    /// finds the ring full is lost, as is one whose key still owes its
    /// note-off, and a note-off waits for [`settle`](Self::settle).
    ///
    /// Thread: main.
    pub(crate) fn play(&mut self, note: Note) {
        self.settle();
        match note {
            Note::On(key) if self.owed.contains(key) => {}
            Note::On(_) => {
                let _fit = self.link.play(note);
            }
            Note::Off(key) => {
                if !self.link.play(note) {
                    self.owed.insert(key);
                }
            }
        }
    }

    /// Sends each note-off that is owed and now fits.
    ///
    /// Thread: main.
    pub(crate) fn settle(&mut self) {
        for key in self.owed.iter() {
            if self.link.play(Note::Off(key)) {
                self.owed.remove(key);
            }
        }
    }

    /// Takes each note that a device played since the last call, in order.
    ///
    /// Thread: main.
    pub(crate) fn heard(&self, each: impl FnMut(Note)) {
        self.link.heard(each);
    }
}

/// A ring's entry that holds `words` alone.
fn entry(words: [u32; 4]) -> Entry {
    Entry {
        at: 0,
        frame: 0,
        incoming: true,
        words,
    }
}

/// Returns whether a SysEx on the first group is under way after `events`,
/// starting from `open`. Any other message on the group but a real-time one
/// ends one, as UMP's rules for SysEx say. The dev host's MIDI-CI tab holds
/// its own SysEx back by the same rule.
pub(crate) fn first_group_sysex(open: bool, events: &[Event]) -> bool {
    events.iter().fold(open, |open, event| {
        if event.group() != 0 || !event.message_type().has_group() {
            return open;
        }
        match event.sysex7() {
            Some(packet) if packet.form.begins() => !packet.form.ends(),
            Some(packet) => open && !packet.form.ends(),
            None => open && event.is_real_time(),
        }
    })
}

/// The keyboard on a stream's audio thread: it puts the keyboard's notes
/// ahead of each block's MIDI, and tells the main thread of the devices'
/// notes.
#[derive(Debug)]
pub(crate) struct KeysIn {
    link: Arc<Link>,
    /// The keyboard's notes followed by the block's own MIDI, with capacity
    /// for a block's packets from the start, so a block allocates nothing.
    midi: Vec<Event>,
    /// The port of each packet of `midi`, with the same capacity.
    ports: Vec<Port>,
    /// Whether a device's SysEx on the first group is under way at the end
    /// of the last block, so the keyboard's notes wait.
    device_sysex: bool,
}

impl KeysIn {
    /// Makes the audio side for a new stream, which starts with no note of
    /// the keyboard's waiting: a note that no stream took isn't played late.
    ///
    /// Thread: main, while no stream plays `link`. Allocates.
    pub(crate) fn new(link: &Arc<Link>) -> KeysIn {
        while link.played.pop().is_some() {}
        KeysIn {
            link: Arc::clone(link),
            midi: Vec::with_capacity(MAX_EVENTS),
            ports: Vec::with_capacity(MAX_EVENTS),
            device_sysex: false,
        }
    }

    /// Returns a block's MIDI and each packet's port, with the keyboard's
    /// waiting notes first, at frame 0, and reports the notes in `midi`,
    /// which the devices played.
    ///
    /// A note waits while a device's SysEx on the first group is under way,
    /// which it would cut, and while the block has no room for it.
    ///
    /// Thread: audio. Allocates nothing.
    pub(crate) fn join<'a>(
        &'a mut self,
        midi: &'a [Event],
        ports: &'a [Port],
    ) -> (&'a [Event], &'a [Port]) {
        for event in midi {
            if Note::read(event.words).is_some() {
                // A full ring loses the note's light, not the note.
                let _fit = self.link.heard.push(entry(event.words));
            }
        }
        let cut = self.device_sysex;
        self.device_sysex = first_group_sysex(cut, midi);
        let room = MAX_EVENTS.saturating_sub(midi.len());
        if cut || room == 0 || self.link.played.waiting() == 0 {
            return (midi, ports);
        }
        self.midi.clear();
        while self.midi.len() < room
            && let Some(entry) = self.link.played.pop()
        {
            self.midi.push(Event::new(0, entry.words));
        }
        // A port matters only to MIDI-CI's replies, and a note gets none.
        self.ports.clear();
        self.ports
            .extend(std::iter::repeat_n(Port::default(), self.midi.len()));
        let ports_room = self.ports.capacity().saturating_sub(self.ports.len());
        self.ports.extend(ports.iter().copied().take(ports_room));
        self.midi.extend_from_slice(midi);
        (&self.midi, &self.ports)
    }
}

/// Which keys the keyboard's page lights: the ones that it holds down
/// itself, and the ones that a device holds.
#[derive(Debug, Default)]
pub(crate) struct Lights {
    own: KeySet,
    devices: KeySet,
    /// What the page shows, or `None` when it must be told.
    shown: Option<KeySet>,
}

impl Lights {
    /// Takes a key of the keyboard's own, and returns whether it changed
    /// what the keyboard holds. A key that is down already, as the system
    /// repeats a held key of the computer's, doesn't.
    pub(crate) fn play(&mut self, note: Note) -> bool {
        match note {
            Note::On(key) => self.own.insert(key),
            Note::Off(key) => self.own.remove(key),
        }
    }

    /// Takes a note that a device played.
    pub(crate) fn hear(&mut self, note: Note) {
        match note {
            Note::On(key) => self.devices.insert(key),
            Note::Off(key) => self.devices.remove(key),
        };
    }

    /// Lets go of every key that the keyboard itself holds, and returns
    /// them, for their note-offs.
    pub(crate) fn release(&mut self) -> KeySet {
        std::mem::take(&mut self.own)
    }

    /// Forgets what the page shows, so [`changed`](Self::changed) gives the
    /// keys to a page that has just loaded.
    pub(crate) fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Returns the keys to light, if they differ from what the page shows.
    pub(crate) fn changed(&mut self) -> Option<KeySet> {
        let lit: KeySet = self.own.iter().chain(self.devices.iter()).collect();
        (self.shown != Some(lit)).then(|| {
            self.shown = Some(lit);
            lit
        })
    }
}
