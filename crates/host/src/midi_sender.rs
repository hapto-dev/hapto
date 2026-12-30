//! [`MidiSender`], through which a plugin sends MIDI to its own processor, and
//! the [`MidiInbox`] where that MIDI waits for the next block.

// The audio thread empties the inbox, and a panic there ends a host, so
// indexing, unwrap, expect, panic and unchecked arithmetic are refused, and a
// site that is provably safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use hapto_midi::{Message, packets_of};
use hapto_params::audio_thread;
use hapto_ump::{ChannelMessage, Origin};

use crate::boundary::queue::{Queue, Timed};
use crate::engine::{ENDING_SHARE, ends_a_sound};
use crate::{Event, MAX_EVENTS};

/// How many packets wait at most, which is as many as a block takes. A loom
/// model fills the queue, so it has room for two, and Miri takes a minute to
/// fill the whole room.
pub(crate) const ROOM: usize = if cfg!(loom) {
    2
} else if cfg!(miri) {
    64
} else {
    MAX_EVENTS
};

/// How many ticks may pass since a block last took all that waited before the
/// next one drops the note-ons that wait, which is half a second.
const LATE_TICKS: u32 = 30;

/// Sends MIDI to the plugin's own processor, as a keyboard on the plugin's
/// page does when it plays a key.
///
/// For MIDI to the host, use [`Block::midi_out`].
///
/// A plugin gets one from [`Parts::midi_sender`](crate::Parts::midi_sender),
/// and its clones send to the same processor. The engine plays what is sent at
/// frame 0 of the next block, ahead of the host's own MIDI. So the processor
/// reads it in [`Block::midi`](crate::Block::midi) in every format, and needs
/// no code for it.
///
/// - **Learn.** MIDI learn doesn't read it. A key clicked on the page while
///   learn is armed isn't learned, and a controller sent from the page moves
///   no parameter that learned it.
/// - **Recording.** The host doesn't record it, because it doesn't come from
///   the host's track.
/// - **Origin.** Each of its packets in the block has the origin
///   [`Origin::Plugin`], so a plugin that maps the host's controllers to its
///   own can leave its page's alone.
/// - **Activation.** An activation drops what was sent before it ends, from
///   [`Plugin::new`](crate::Plugin::new) and
///   [`Plugin::activate`](crate::Plugin::activate) too. So a plugin gives its
///   new processor its program directly, and doesn't send it.
/// - **Late notes.** A note-on is dropped once no block has taken all that
///   waited for half a second, as when the host runs none, so the keys clicked
///   meanwhile don't all sound when its blocks return. Any other message waits.
/// - **Short notes.** A key pressed and let go between two blocks starts and
///   ends at frame 0, so an instrument with a short release may not sound it.
/// - **Room.** [`MAX_EVENTS`] packets wait at most, and the last eighth of that
///   room is for what ends a sound: a note-off, a pedal's release or a channel
///   mode message. A message that finds no room is dropped, and
///   [`Midi::dropped`](crate::Midi::dropped) counts it.
/// - **A full block.** One block takes [`MAX_EVENTS`] packets of the sent and
///   the host's MIDI together, and what is sent past that waits for the next
///   block. So a block that the host's MIDI has nearly filled may take only
///   part of a SysEx, and the host's MIDI on its group then cuts it short.
/// - **Groups.** A message on a group past the plugin's
///   [`midi_groups`](crate::PluginInfo::midi_groups) is dropped and counted
///   too, as a host's is. Sending one is a mistake, so a debug build panics.
/// - **Notes' ids.** The processor gets a sent note under an id of the
///   engine's, as it gets a MIDI 1.0 host's, so the sent message's id isn't
///   used.
///
/// Open: a sent note and a host's note on the same key, channel and group
/// aren't kept apart, because one decoder reads both. A note-off sent for the
/// key ends both notes. So does the host's, but a host that names its notes,
/// as VST3 does, ends only its own. A plugin that needs them apart sends its
/// notes on a channel that the host doesn't play, where they miss the host's
/// pedals and bends.
///
/// [`Block::midi_out`]: crate::Block::midi_out
///
/// # Examples
///
/// An instrument whose page has a keyboard, which calls `press` and `release`,
/// and a test that presses a key:
///
/// ```
#[doc = include_str!("../doc/synth.rs")]
/// use hapto_host::midi::{Key, packets_of};
/// use hapto_host::{Commands, Driver, MidiSender};
/// use serde_json::json;
///
/// struct Keys {
///     midi: MidiSender,
/// }
///
/// #[hapto_host::commands]
/// impl Keys {
///     /// Plays a key, from 0 to 127, at a velocity from 0 to 1.
///     fn press(&mut self, key: u8, velocity: f32) {
///         self.midi.send(NoteOn::new(Key::from_wire(key), velocity));
///     }
///
///     /// Lets go of a key.
///     fn release(&mut self, key: u8) {
///         self.midi.send(NoteOff::new(Key::from_wire(key), 0.5));
///     }
/// }
///
/// impl Plugin for Keys {
///     const COMMANDS: Commands<Self> = Commands::methods();
///
///     fn new(_: (), parts: Parts) -> Self {
///         Keys { midi: parts.midi_sender() }
///     }
///     // ...
/// #   const INFO: PluginInfo = Synth::INFO;
/// #   type Params = ();
/// #   type Processor = Voices;
/// #
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Voices {
/// #       Synth.activate(setup)
/// #   }
/// }
///
/// let (params, parts) = Parts::for_plugin::<Keys>()?;
/// let driver = Driver::of(&parts);
/// let mut keys = Keys::new(params, parts);
/// driver.call(&mut keys, "press", json!({ "key": 69, "velocity": 1.0 }))?;
/// // The packet that the engine would play in the next block.
/// let pressed = packets_of([(0, NoteOn::new(Key::A4, 1.0).into())]);
/// assert_eq!(driver.sent_midi()[0].words, pressed[0].words);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct MidiSender {
    inbox: Arc<MidiInbox>,
    /// How many groups of MIDI the plugin takes.
    groups: u8,
}

impl MidiSender {
    /// Returns a sender into `inbox`, for a plugin that takes `groups` groups
    /// of MIDI.
    pub(crate) fn new(inbox: &Arc<MidiInbox>, groups: u8) -> MidiSender {
        MidiSender {
            inbox: Arc::clone(inbox),
            groups,
        }
    }

    /// Sends `message` to the processor, which gets it at frame 0 of the next
    /// block.
    ///
    /// Messages sent from one thread arrive in the order that they were sent.
    /// A block may start between two sends, so a chord's notes can start in
    /// different blocks.
    ///
    /// Thread: any but audio.
    ///
    /// # Panics
    ///
    /// In a debug build, on the audio thread, because a send allocates, and for
    /// a message on a group past the plugin's
    /// [`midi_groups`](crate::PluginInfo::midi_groups).
    pub fn send<'m>(&self, message: impl Into<Message<'m>>) {
        audio_thread::assert_not_here("MidiSender::send");
        let message = message.into();
        let on_a_group = message.group().index() < usize::from(self.groups);
        debug_assert!(
            on_a_group,
            "the plugin sent itself MIDI on a group past the `midi_groups` in its PluginInfo"
        );
        if !on_a_group || !self.inbox.push(message) {
            self.inbox.lose(message);
        }
    }
}

/// The MIDI that a plugin's [`MidiSender`]s sent, which waits for the next
/// block. An instance's parts, its senders and its engine share it.
#[derive(Default)]
pub(crate) struct MidiInbox {
    /// What waits. The first message makes it, so a plugin that sends none
    /// takes no memory for it.
    queue: OnceLock<Queue<ROOM>>,
    /// How many times the engine has ticked since a block last took all that
    /// waited, which time the block, because the audio thread must not read a
    /// clock.
    ticks: AtomicU32,
    /// The messages that were lost, until a block counts them.
    lost: AtomicU32,
    /// The SysEx that were lost, until a block counts them.
    lost_sysex: AtomicU32,
    /// Whether an engine takes what waits.
    engine: AtomicBool,
}

/// How many messages were lost on the way into a [`MidiInbox`] since the last
/// block.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Lost {
    pub(crate) messages: u32,
    pub(crate) sysex: u32,
}

impl MidiInbox {
    /// Hands the inbox to an engine, which takes what waits from then on.
    pub(crate) fn hand_to_engine(&self) {
        self.engine.store(true, Ordering::Relaxed);
    }

    /// Returns whether an engine takes what waits, so nothing else may.
    pub(crate) fn has_engine(&self) -> bool {
        self.engine.load(Ordering::Relaxed)
    }

    /// Counts a tick of the engine's.
    pub(crate) fn tick(&self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }

    /// Counts from 0 again, for a play, whose ticks come faster than a host's
    /// and so don't time how long it has run no block.
    #[cfg(feature = "test-host")]
    pub(crate) fn forget_ticks(&self) {
        self.ticks.store(0, Ordering::Relaxed);
    }

    /// Adds `message`, or returns `false` if there is no room for it. As in a
    /// block, the last part of the room is kept for what ends a sound.
    fn push(&self, message: Message<'_>) -> bool {
        let events = packets_of([(0, message)]);
        let kept = if events.iter().any(ends_a_sound) {
            0
        } else {
            ROOM / ENDING_SHARE
        };
        let packets: Vec<Timed> = events
            .into_iter()
            .map(|Event { offset, words, .. }| Timed { offset, words })
            .collect();
        let queue = self.queue.get_or_init(Queue::new);
        queue.push_whole_leaving(&packets, kept)
    }

    /// Counts `message` as lost, for the next block to report.
    fn lose(&self, message: Message<'_>) {
        let lost = match message {
            Message::SysEx { .. } => &self.lost_sysex,
            _ => &self.lost,
        };
        lost.fetch_add(1, Ordering::Relaxed);
    }

    /// Drops what waits, for an activation, whose processor plays only what is
    /// sent after it. The caller holds the processor, as for
    /// [`take`](Self::take).
    pub(crate) fn clear(&self) {
        self.ticks.store(0, Ordering::Relaxed);
        if let Some(queue) = self.queue.get() {
            queue.clear();
        }
        self.take_lost();
    }

    /// Takes what waits for a block, in the order it was sent, up to the
    /// block's `room` for packets, and returns how much was lost. `each` gets
    /// each packet, at frame 0, and the rest waits for the next block.
    ///
    /// A note-on is dropped if no block has taken all that waited for half a
    /// second.
    ///
    /// Thread: audio. The caller holds the processor, so that one thread at a
    /// time empties the inbox. A test with no host calls it on its own thread.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn take(&self, room: usize, mut each: impl FnMut(Event)) -> Lost {
        let late = self.ticks.load(Ordering::Relaxed) > LATE_TICKS;
        // `None` once a packet has found no room.
        let mut left = Some(room);
        if let Some(queue) = self.queue.get() {
            queue.drain_while(
                |_| {
                    left = left.and_then(|left| left.checked_sub(1));
                    left.is_some()
                },
                |Timed { offset, words }| {
                    let event = Event {
                        origin: Origin::Plugin,
                        ..Event::new(offset, words)
                    };
                    if !late || !is_note_on(&event) {
                        each(event);
                    }
                },
            );
        }
        // What found no room is as late for the next block. A block that finds
        // nothing to take starts the time again too.
        if left.is_some() {
            self.ticks.store(0, Ordering::Relaxed);
        }
        self.take_lost()
    }

    /// Takes the counts of what was lost.
    fn take_lost(&self) -> Lost {
        Lost {
            messages: self.lost.swap(0, Ordering::Relaxed),
            sysex: self.lost_sysex.swap(0, Ordering::Relaxed),
        }
    }
}

/// Returns whether `event` starts a note.
fn is_note_on(event: &Event) -> bool {
    let message = event.channel_voice().map(|voice| voice.message);
    matches!(message, Some(ChannelMessage::NoteOn { .. }))
}

impl fmt::Debug for MidiInbox {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MidiInbox")
            .field("ticks", &self.ticks)
            .finish_non_exhaustive()
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use hapto_midi::controller::VOLUME;
    use hapto_midi::{Channel, Decoder, Group, Key, NoteOff, NoteOn};
    use hapto_testkit::contract::expect_contract_panic;

    use super::*;

    /// How many packets that end no sound wait at most.
    const OPEN: usize = ROOM - ROOM / ENDING_SHARE;

    /// A SysEx of 20 bytes, which takes four packets.
    const SYSEX: Message<'static> = Message::SysEx {
        group: Group::FIRST,
        data: &[0x11; 20],
    };

    /// Returns an inbox and a sender into it.
    fn inbox() -> (Arc<MidiInbox>, MidiSender) {
        let inbox = Arc::default();
        let sender = MidiSender::new(&inbox, 1);
        (inbox, sender)
    }

    /// Takes what waits in `inbox`, and the counts of what was lost.
    fn taken(inbox: &MidiInbox) -> (Vec<Event>, Lost) {
        let mut events = Vec::new();
        let lost = inbox.take(usize::MAX, |event| events.push(event));
        (events, lost)
    }

    #[test]
    fn a_message_that_finds_no_room_is_lost_whole_and_counted_once() {
        let (inbox, sender) = inbox();
        for _ in 0..OPEN - 3 {
            sender.send(NoteOn::new(Key::C4, 1.0));
        }
        sender.send(SYSEX);
        for _ in 0..5 {
            sender.send(NoteOn::new(Key::A4, 1.0));
        }
        let (events, lost) = taken(&inbox);
        let notes = events
            .iter()
            .filter(|event| event.channel_voice().is_some());
        assert_eq!((events.len(), notes.count()), (OPEN, OPEN));
        let expected = Lost {
            messages: 2,
            sysex: 1,
        };
        assert_eq!(lost, expected);
        assert_eq!(taken(&inbox), (Vec::new(), Lost::default()), "taken once");
    }

    #[test]
    fn the_last_part_of_the_room_takes_only_what_ends_a_sound() {
        let (inbox, sender) = inbox();
        for _ in 0..=OPEN {
            sender.send(NoteOn::new(Key::C4, 1.0));
        }
        for _ in OPEN..=ROOM {
            sender.send(NoteOff::new(Key::C4, 0.5));
        }
        let (events, lost) = taken(&inbox);
        let ends = events.iter().filter(|event| ends_a_sound(event)).count();
        assert_eq!((events.len(), ends), (ROOM, ROOM - OPEN));
        assert_eq!(lost.messages, 2, "a note-on, and a note-off past it all");
    }

    #[test]
    fn what_a_block_has_no_room_for_waits_in_order_for_the_next() {
        let (inbox, sender) = inbox();
        let play = |keys: std::ops::Range<u8>, room| {
            for key in keys {
                sender.send(NoteOn::new(Key::from_wire(key), 1.0));
            }
            let mut keys = Vec::new();
            let lost = inbox.take(room, |event| keys.push((event.words[0] >> 8) as u8));
            assert_eq!(lost, Lost::default());
            keys
        };
        let blocks = [play(60..64, 2), play(64..65, 0), play(65..66, 9)];
        assert_eq!(blocks, [vec![60, 61], vec![], vec![62, 63, 64, 65]]);
    }

    #[test]
    fn a_note_on_turns_late_behind_full_blocks_and_stays_so_until_all_is_taken() {
        let (inbox, sender) = inbox();
        sender.send(VOLUME.message(Group::FIRST, Channel::FIRST, 0.5));
        sender.send(NoteOn::new(Key::C4, 1.0));
        sender.send(NoteOff::new(Key::C4, 0.5));
        for _ in 0..=LATE_TICKS {
            inbox.take(0, |event| panic!("a full block took {event:?}"));
            inbox.tick();
        }
        let mut first = 0;
        inbox.take(1, |_| first += 1);
        assert_eq!(first, 1, "the volume");
        let heads = |(events, _): (Vec<Event>, Lost)| -> Vec<u32> {
            events.iter().map(|event| event.words[0]).collect()
        };
        assert_eq!(heads(taken(&inbox)), [0x4080_3C00], "the note-off alone");
        sender.send(NoteOn::new(Key::C4, 1.0));
        assert_eq!(heads(taken(&inbox)), [0x4090_3C00], "in time again");
    }

    #[test]
    fn what_found_no_room_before_an_activation_is_not_counted_after_it() {
        let (inbox, sender) = inbox();
        for _ in 0..=ROOM {
            sender.send(NoteOn::new(Key::C4, 1.0));
        }
        inbox.clear();
        assert_eq!(taken(&inbox), (Vec::new(), Lost::default()));
    }

    #[test]
    fn a_sysex_is_whole_in_one_block_and_over_two() {
        for room in [ROOM, 2] {
            let (inbox, sender) = inbox();
            sender.send(SYSEX);
            let mut events = Vec::new();
            inbox.take(room, |event| events.push(event));
            assert_eq!(events.len(), room.min(4));
            events.extend(taken(&inbox).0);
            let mut decoder = Decoder::new();
            let mut read = 0;
            for event in &events {
                for message in decoder.decode(event) {
                    assert_eq!(message, SYSEX);
                    read += 1;
                }
            }
            assert_eq!(read, 1, "room for {room}");
        }
    }

    #[test]
    fn a_clone_on_another_thread_sends_to_the_same_processor() {
        let (inbox, sender) = inbox();
        let clone = sender.clone();
        std::thread::scope(|scope| {
            scope.spawn(move || clone.send(NoteOn::new(Key::A4, 1.0)));
        });
        sender.send(NoteOn::new(Key::C4, 1.0));
        let heads = taken(&inbox).0.into_iter().map(|event| event.words[0]);
        assert_eq!(heads.collect::<Vec<u32>>(), [0x4090_4500, 0x4090_3C00]);
    }

    #[test]
    fn a_message_on_a_group_past_the_plugin_s_is_dropped_and_a_debug_build_says_so() {
        let (inbox, sender) = inbox();
        let group = Group::number(2);
        let send = || {
            let mut note = NoteOn::new(Key::C4, 1.0);
            note.group = group;
            sender.send(note);
            sender.send(Message::SysEx { group, data: &[1] });
        };
        let expected = if cfg!(debug_assertions) {
            expect_contract_panic("`midi_groups`", send);
            Lost::default()
        } else {
            send();
            Lost {
                messages: 1,
                sysex: 1,
            }
        };
        assert_eq!(taken(&inbox), (Vec::new(), expected));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_send_on_the_audio_thread_panics() {
        let (_inbox, sender) = inbox();
        expect_contract_panic("MidiSender::send must not run on the audio thread", || {
            let _audio = audio_thread::enter();
            sender.send(NoteOn::new(Key::C4, 1.0));
        });
    }
}
