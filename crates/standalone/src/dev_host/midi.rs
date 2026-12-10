//! The dev host's MIDI: the computer's devices, which it plays into the
//! plugin and the plugin's MIDI out to as the app does, the author's choice
//! of each device, the C interface's switch from MIDI 1.0 to MIDI 2.0, and a
//! log of each message for the Activity tab.
//!
//! The plugin's own filters (`Standalone::with_midi_inputs` and
//! `with_midi_outputs`) choose each device until the author switches it on
//! the MIDI tab. A switch names a device by its direction and name, so two
//! devices of one name share it, and the session keeps it for the next run.
//!
//! The audio thread hands each message in and out to the main thread through
//! a channel that holds [`LOG_ROOM`] of them, without allocating. Past that
//! room it counts them, and the log says how many it missed.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Result;
use hapto_host::Event;
use hapto_host::standalone::StandaloneBlock;
use hapto_midi_devices::{Device, Direction, MidiApi};
use hapto_ump::{
    ChannelMessage, ChannelVoice, MessageType, Midi1Message, Midi1Voice, SysEx7, SysExForm,
};

use crate::block::{Player, Render};
use crate::midi::{Listed, Midi};
use crate::routing::{Filter, Filters};

/// How many messages the log holds between two of the main thread's looks.
/// Past it, they are counted, not logged.
const LOG_ROOM: usize = 4096;

/// A MIDI message that went into the plugin or came out of it, as the
/// Activity log shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// Whether it went into the plugin, else the plugin sent it.
    pub(crate) incoming: bool,
    /// When it played, which is its block's start and its frame's time
    /// after that.
    pub(crate) at: Instant,
    /// Its frame in its block.
    pub(crate) frame: u32,
    /// Its packet.
    pub(crate) words: [u32; 4],
}

/// What each stream's audio side shares with the main thread.
#[derive(Clone, Debug)]
pub(crate) struct MidiPlay {
    /// Whether the dev host upgrades MIDI 1.0 to MIDI 2.0 before the C
    /// interface gets it.
    upgrade: Arc<AtomicBool>,
    /// How many packets had no form in the format, or no room in a block.
    unpassed: Arc<AtomicU64>,
    seen: SyncSender<Seen>,
    /// How many messages the log had no room for.
    unseen: Arc<AtomicU64>,
}

impl MidiPlay {
    /// Returns whether the C interface gets MIDI 1.0 upgraded to MIDI 2.0.
    ///
    /// Thread: any.
    pub(crate) fn upgrades(&self) -> bool {
        self.upgrade.load(Ordering::Relaxed)
    }

    /// Counts `count` packets that had no form in the format, or no room.
    ///
    /// Thread: any. Allocates nothing.
    pub(crate) fn unpassed(&self, count: u64) {
        if count > 0 {
            self.unpassed.fetch_add(count, Ordering::Relaxed);
        }
    }

    /// Logs `event`, which went in or came out of a block that began at
    /// `start`, at `rate` frames a second, or counts it when the log is full.
    ///
    /// Thread: audio. Allocates nothing.
    fn see(&self, incoming: bool, start: Instant, rate: f64, event: &Event) {
        let after = Duration::from_secs_f64(f64::from(event.offset) / rate.max(1.0));
        let seen = Seen {
            incoming,
            at: start + after,
            frame: event.offset,
            words: event.words,
        };
        if self.seen.try_send(seen).is_err() {
            self.unseen.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// A format's render, with each MIDI message in and out logged.
pub(crate) struct Logged {
    inner: Box<dyn Render>,
    play: MidiPlay,
    rate: f64,
}

impl Render for Logged {
    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let start = Instant::now();
        let (play, rate) = (&self.play, self.rate);
        for event in block.midi {
            play.see(true, start, rate, event);
        }
        self.inner.render(block, &mut |events| {
            for event in events {
                play.see(false, start, rate, event);
            }
            sent(events);
        });
    }
}

/// The author's choice of each device, over the plugin's filters, by its
/// direction and name.
#[derive(Clone, Debug, Default)]
struct Picks(Arc<Mutex<BTreeMap<(Direction, String), bool>>>);

impl Picks {
    /// Returns the author's choice of the device of `direction` named
    /// `name`, if the author made one.
    fn get(&self, direction: Direction, name: &str) -> Option<bool> {
        let picks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        picks.get(&(direction, name.to_owned())).copied()
    }

    /// Keeps the author's choice of a device.
    fn set(&self, direction: Direction, name: &str, on: bool) {
        let mut picks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        picks.insert((direction, name.to_owned()), on);
    }

    /// Returns every choice the author made.
    fn all(&self) -> BTreeMap<(Direction, String), bool> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Returns `filters` with the author's choices over them.
    fn over(&self, filters: &Filters) -> Filters {
        let wrap = |direction: Direction, plugin: &Filter| -> Filter {
            let (picks, plugin) = (self.clone(), Arc::clone(plugin));
            Arc::new(move |device: &Device| {
                picks
                    .get(direction, device.name())
                    .unwrap_or_else(|| plugin(device))
            })
        };
        Filters {
            inputs: wrap(Direction::Input, &filters.inputs),
            outputs: wrap(Direction::Output, &filters.outputs),
        }
    }
}

/// The MIDI settings that a session keeps, which are each device that the
/// author switched and the switch from MIDI 1.0 to MIDI 2.0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MidiSettings {
    /// Each device that the author switched, by its direction and name.
    pub(crate) picks: BTreeMap<(Direction, String), bool>,
    /// Whether the C interface gets MIDI 1.0 upgraded to MIDI 2.0.
    pub(crate) upgrade: bool,
}

impl MidiSettings {
    /// Reads the settings that [`write`](Self::write) wrote. A line that it
    /// can't read is passed over, so a file from another version keeps the
    /// rest.
    pub(crate) fn read(text: &str) -> MidiSettings {
        let mut settings = MidiSettings::default();
        for line in text.lines() {
            let mut words = line.splitn(3, ' ');
            let (Some(kind), Some(state)) = (words.next(), words.next()) else {
                continue;
            };
            let on = match state {
                "on" => true,
                "off" => false,
                _ => continue,
            };
            let direction = match kind {
                "upgrade" => {
                    settings.upgrade = on;
                    continue;
                }
                "input" => Direction::Input,
                "output" => Direction::Output,
                _ => continue,
            };
            if let Some(name) = words.next().filter(|name| !name.is_empty()) {
                settings.picks.insert((direction, name.to_owned()), on);
            }
        }
        settings
    }

    /// Returns the settings as the session keeps them, with a line for the
    /// switch and then a line for each device.
    pub(crate) fn write(&self) -> String {
        let state = |on: bool| if on { "on" } else { "off" };
        let mut text = format!("upgrade {}\n", state(self.upgrade));
        for ((direction, name), on) in &self.picks {
            let kind = match direction {
                Direction::Input => "input",
                Direction::Output => "output",
            };
            text.push_str(&format!("{kind} {} {name}\n", state(*on)));
        }
        text
    }
}

/// A device as the MIDI tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeviceShown {
    /// Whether the plugin reads MIDI from it, else sends MIDI to it.
    pub(crate) input: bool,
    /// Its name, as the system shows it.
    pub(crate) name: String,
    /// Whether it is switched on.
    pub(crate) on: bool,
    /// Whether it is open now.
    pub(crate) open: bool,
    /// Why it did not open, for one that is switched on.
    pub(crate) why: Option<String>,
    /// Whether the author's switch differs from the plugin's filter.
    pub(crate) picked: bool,
}

/// The dev host's MIDI, on the main thread.
#[derive(Debug)]
pub(crate) struct DevMidi {
    /// The computer's devices, for a plugin that takes or sends MIDI.
    devices: Option<Midi>,
    /// The plugin's own filters, under the author's choices.
    filters: Filters,
    picks: Picks,
    play: MidiPlay,
    seen: Receiver<Seen>,
    /// The counts that the log last said, of the messages that it missed
    /// and of the packets that had no form.
    said: (u64, u64),
}

impl DevMidi {
    /// Reads the system's list for a plugin named `name` that `takes` MIDI
    /// or `sends` it, through `api` where it names one, with the devices
    /// that `filters` pass under the author's choices in `kept`, the
    /// settings that a session kept. Opens nothing yet.
    ///
    /// # Errors
    ///
    /// Returns why the computer can't reach devices through `api`.
    pub(crate) fn new(
        name: &'static str,
        takes: bool,
        sends: bool,
        filters: &Filters,
        api: Option<MidiApi>,
        kept: &MidiSettings,
    ) -> Result<DevMidi> {
        let mut midi = DevMidi::none(filters.clone());
        for ((direction, device), on) in &kept.picks {
            midi.picks.set(*direction, device, *on);
        }
        midi.play.upgrade.store(kept.upgrade, Ordering::Relaxed);
        let picked = midi.picks.over(filters);
        midi.devices = (takes || sends)
            .then(|| Midi::new(name, takes, sends, picked, api))
            .transpose()?;
        Ok(midi)
    }

    /// The MIDI of a plugin that opens no device, with `filters`.
    pub(crate) fn none(filters: Filters) -> DevMidi {
        let (seen, log) = sync_channel(LOG_ROOM);
        DevMidi {
            devices: None,
            filters,
            picks: Picks::default(),
            play: MidiPlay {
                upgrade: Arc::default(),
                unpassed: Arc::default(),
                seen,
                unseen: Arc::default(),
            },
            seen: log,
            said: (0, 0),
        }
    }

    /// Returns what a stream's audio side shares with the main thread.
    pub(crate) fn play(&self) -> &MidiPlay {
        &self.play
    }

    /// Returns `render`, at `rate` frames a second, with each message in and
    /// out logged.
    pub(crate) fn logged(&self, render: Box<dyn Render>, rate: f64) -> Box<dyn Render> {
        Box::new(Logged {
            inner: render,
            play: self.play.clone(),
            rate,
        })
    }

    /// Returns `player` playing the devices that the filters pass, which
    /// open again for it, as the app's do for each stream.
    pub(crate) fn wire(&mut self, player: Player<Box<dyn Render>>) -> Player<Box<dyn Render>> {
        let Some(devices) = self.devices.as_mut() else {
            return player;
        };
        let (reader, writer) = devices.streams();
        let player = player.with_midi(reader).with_midi_out(writer);
        devices.watch(player.dropped());
        player
    }

    /// Closes every device, as the stream that played them stops.
    pub(crate) fn stop(&mut self) {
        if let Some(devices) = self.devices.as_mut() {
            devices.stop();
        }
    }

    /// Follows the system's list and the filters, as the app does once a
    /// tick.
    pub(crate) fn tick(&mut self, now: Instant) {
        if let Some(devices) = self.devices.as_mut() {
            devices.tick(now);
        }
    }

    /// Returns the messages logged since the last call, at most `most`, and
    /// a line for each count of missed or unpassed messages that moved.
    pub(crate) fn take(&mut self, most: usize) -> (Vec<Seen>, Vec<String>) {
        let seen: Vec<Seen> = self.seen.try_iter().take(most).collect();
        let mut lines = Vec::new();
        let unseen = self.play.unseen.load(Ordering::Relaxed);
        if unseen > self.said.0 {
            lines.push(format!(
                "{unseen} MIDI messages so far came faster than the log takes them, and are not shown"
            ));
            self.said.0 = unseen;
        }
        let unpassed = self.play.unpassed.load(Ordering::Relaxed);
        if unpassed > self.said.1 {
            lines.push(format!(
                "{unpassed} MIDI messages so far had no form in this format, or no room in their block"
            ));
            self.said.1 = unpassed;
        }
        (seen, lines)
    }

    /// Returns each device that the plugin uses, as the MIDI tab shows it.
    pub(crate) fn shown(&self) -> Vec<DeviceShown> {
        let Some(devices) = self.devices.as_ref() else {
            return Vec::new();
        };
        devices
            .listed()
            .into_iter()
            .map(
                |Listed {
                     device,
                     wanted,
                     open,
                     why,
                 }| {
                    let filter = match device.direction() {
                        Direction::Input => &self.filters.inputs,
                        Direction::Output => &self.filters.outputs,
                    };
                    DeviceShown {
                        input: device.direction() == Direction::Input,
                        name: device.name().to_owned(),
                        on: wanted,
                        open,
                        why,
                        picked: wanted != filter(&device),
                    }
                },
            )
            .collect()
    }

    /// Switches the device of `direction` named `name` on or off, which
    /// opens or closes it at the next tick.
    pub(crate) fn pick(&mut self, direction: Direction, name: &str, on: bool) {
        self.picks.set(direction, name, on);
        if let Some(devices) = self.devices.as_mut() {
            devices.look_again();
        }
    }

    /// Sets whether the C interface gets MIDI 1.0 upgraded to MIDI 2.0, from
    /// the next block.
    pub(crate) fn set_upgrade(&mut self, on: bool) {
        self.play.upgrade.store(on, Ordering::Relaxed);
    }

    /// Reads the system's list at the next tick, as the tab's Rescan asks.
    pub(crate) fn rescan(&mut self) {
        if let Some(devices) = self.devices.as_mut() {
            devices.rescan();
        }
    }

    /// Returns the settings for the session to keep.
    pub(crate) fn settings(&self) -> MidiSettings {
        MidiSettings {
            picks: self.picks.all(),
            upgrade: self.play.upgrades(),
        }
    }
}

/// A MIDI message as the Activity log shows it, in the columns of Windows
/// MIDI Services' monitor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Described {
    /// The packet's words in hex, as many as its type has.
    pub(crate) data: String,
    /// Its group, 1 to 16, and its channel, 1 to 16, where it has them.
    pub(crate) group: Option<u8>,
    pub(crate) channel: Option<u8>,
    /// What kind of message it is.
    pub(crate) kind: String,
    /// What it holds, each a label and a value.
    pub(crate) fields: Vec<(String, String)>,
}

/// Returns how the Activity log shows the packet `words`.
pub(crate) fn describe(words: [u32; 4]) -> Described {
    let kind = MessageType::of(words[0]);
    let data = words
        .iter()
        .take(kind.words().max(1))
        .map(|word| format!("{word:08X}"))
        .collect::<Vec<_>>()
        .join(" ");
    let group = kind
        .has_group()
        .then(|| u8::try_from((words[0] >> 24) & 0xF).unwrap_or(0) + 1);
    let field = |label: &str, value: String| (label.to_owned(), value);
    let (channel, kind, fields) = if let Some(voice) = Midi1Voice::decode(words) {
        let (name, fields) = match voice.message {
            Midi1Message::NoteOn { note, velocity } => (
                "Note On",
                vec![
                    field("Note", note_name(note)),
                    field("Velocity", velocity.to_string()),
                ],
            ),
            Midi1Message::NoteOff { note, velocity } => (
                "Note Off",
                vec![
                    field("Note", note_name(note)),
                    field("Velocity", velocity.to_string()),
                ],
            ),
            Midi1Message::PolyPressure { note, value } => (
                "Poly Pressure",
                vec![
                    field("Note", note_name(note)),
                    field("Pressure", value.to_string()),
                ],
            ),
            Midi1Message::ControlChange { controller, value } => (
                "Control Change",
                vec![
                    field("Controller", controller.to_string()),
                    field("Value", value.to_string()),
                ],
            ),
            Midi1Message::ProgramChange { program } => (
                "Program Change",
                vec![field("Program", program.to_string())],
            ),
            Midi1Message::ChannelPressure { value } => (
                "Channel Pressure",
                vec![field("Pressure", value.to_string())],
            ),
            Midi1Message::PitchBend { value } => {
                ("Pitch Bend", vec![field("Bend", value.to_string())])
            }
            _ => ("Channel Voice", Vec::new()),
        };
        (Some(voice.channel + 1), format!("MIDI 1.0 {name}"), fields)
    } else if let Some(voice) = ChannelVoice::decode(words) {
        let (name, fields) = midi2_fields(voice.message);
        (Some(voice.channel + 1), format!("MIDI 2.0 {name}"), fields)
    } else if let Some(packet) = SysEx7::decode(words) {
        let form = match packet.form {
            SysExForm::Complete => "Complete",
            SysExForm::Start => "Start",
            SysExForm::Continue => "Continue",
            SysExForm::End => "End",
        };
        let bytes = packet
            .data()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        (None, format!("SysEx7 {form}"), vec![field("Bytes", bytes)])
    } else if kind == MessageType::SYSTEM {
        let status = (words[0] >> 16) & 0xFF;
        (
            None,
            "System".to_owned(),
            vec![field("Status", format!("{status:02X}"))],
        )
    } else if kind == MessageType::UTILITY {
        (None, "Utility".to_owned(), Vec::new())
    } else {
        (None, format!("Message Type {:X}", kind.get()), Vec::new())
    };
    Described {
        data,
        group,
        channel,
        kind,
        fields,
    }
}

/// Returns the name and the fields of a MIDI 2.0 channel voice message.
fn midi2_fields(message: ChannelMessage) -> (&'static str, Vec<(String, String)>) {
    let field = |label: &str, value: String| (label.to_owned(), value);
    match message {
        ChannelMessage::NoteOn { note, velocity, .. } => (
            "Note On",
            vec![
                field("Note", note_name(note)),
                field("Velocity", velocity.to_string()),
            ],
        ),
        ChannelMessage::NoteOff { note, velocity, .. } => (
            "Note Off",
            vec![
                field("Note", note_name(note)),
                field("Velocity", velocity.to_string()),
            ],
        ),
        ChannelMessage::PolyPressure { note, value } => (
            "Poly Pressure",
            vec![
                field("Note", note_name(note)),
                field("Pressure", value.to_string()),
            ],
        ),
        ChannelMessage::ControlChange { controller, value } => (
            "Control Change",
            vec![
                field("Controller", controller.to_string()),
                field("Value", value.to_string()),
            ],
        ),
        ChannelMessage::ProgramChange { program, .. } => (
            "Program Change",
            vec![field("Program", program.to_string())],
        ),
        ChannelMessage::ChannelPressure { value } => (
            "Channel Pressure",
            vec![field("Pressure", value.to_string())],
        ),
        ChannelMessage::PitchBend { value } => {
            ("Pitch Bend", vec![field("Bend", value.to_string())])
        }
        ChannelMessage::RegisteredController { bank, index, value } => (
            "Registered Controller",
            vec![
                field("Bank", bank.to_string()),
                field("Index", index.to_string()),
                field("Value", value.to_string()),
            ],
        ),
        ChannelMessage::AssignableController { bank, index, value } => (
            "Assignable Controller",
            vec![
                field("Bank", bank.to_string()),
                field("Index", index.to_string()),
                field("Value", value.to_string()),
            ],
        ),
        ChannelMessage::PerNotePitchBend { note, value } => (
            "Per-Note Pitch Bend",
            vec![
                field("Note", note_name(note)),
                field("Bend", value.to_string()),
            ],
        ),
        _ => ("Channel Voice", Vec::new()),
    }
}

/// Returns `note`'s number with its name, middle C as C4: `60 (C4)`.
fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let octave = i32::from(note / 12) - 1;
    let name = NAMES
        .get(usize::from(note % 12))
        .copied()
        .unwrap_or_default();
    format!("{note} ({name}{octave})")
}
