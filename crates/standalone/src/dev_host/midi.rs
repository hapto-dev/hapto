//! The dev host's MIDI. It opens the computer's devices as the app does,
//! plays their MIDI into the plugin, and sends the plugin's MIDI out to
//! them. It also keeps the author's choice of each device, and logs each
//! message for the Activity tab.
//!
//! The plugin's own filters (`App::with_midi_inputs` and
//! `App::with_midi_outputs`) choose each device until the author switches it
//! on the MIDI tab. A switch names a device by its direction and name, so two
//! devices with the same name share one switch, and the session keeps it for
//! the next run. A switch that agrees with the plugin's filter is not kept,
//! so a change to the filter in code takes effect again.
//!
//! The audio thread hands each message in and out to the main thread through
//! a wait-free ring that holds [`LOG_ROOM`] of them. When the ring is full,
//! the audio thread counts the messages that it can't log, and the log says
//! how many it missed.
//!
//! The MIDI-CI tab's SysEx goes the other way, through an [`Injection`] that
//! a block reads first, at frame 0, ahead of the devices' MIDI. The plugin's
//! SysEx out on its first group comes back to the tab through a ring of its
//! own, and for a plugin that replies to MIDI-CI in-band, the devices get
//! none of its MIDI-CI. A device then gets no reply until the dev host sends
//! each reply to the output paired with its input, as the app does, so no
//! reply goes to a port that didn't ask.

mod ring;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Result;
use hapto_host::layout::Width;
use hapto_host::standalone::StandaloneBlock;
use hapto_host::{Event, MAX_EVENTS};
use hapto_midi_devices::{Device, Direction, Instant, MidiApi};

use super::hosted::Hosted;
use crate::block::{Player, Render};
use crate::midi::{Listed, Midi};
use crate::routing::{Filter, Filters};
use ring::{Entry, Ring};

/// The packets of MIDI-CI's replies that a block of the C interface writes
/// beside the plugin's own.
const MIDI_CI_EVENTS: usize = hapto_host::cabi::MIDI_CI_EVENTS as usize;

/// How many messages the ring holds between two of the main thread's reads.
/// The rest are counted, not logged.
const LOG_ROOM: usize = 4096;

/// The packets of the MIDI-CI tab's SysEx that can wait for a block. A
/// packet carries 6 bytes, so this holds a message of 4,096 bytes.
pub(crate) const INJECT_ROOM: usize = 1024;

/// The packets of the plugin's SysEx out on its first group that wait for
/// the tab, several blocks' worth of MIDI-CI's replies.
const REPLY_ROOM: usize = 4096;

/// The SysEx that the MIDI-CI tab sends into the plugin's next block, the
/// plugin's SysEx out on its first group, which the tab reads, and a count
/// of the blocks played, from which the tab finds when a block took its
/// message and when the blocks after the plugin's tick have played.
///
/// The dev host keeps one for its run, so the stream that a reactivation
/// starts reads what the last one left.
#[derive(Clone, Debug)]
pub(crate) struct Injection {
    ring: Arc<Ring>,
    replies: Arc<Ring>,
    /// How many of the plugin's packets the replies' ring had no room for.
    missed: Arc<AtomicU64>,
    blocks: Arc<AtomicU64>,
}

impl Injection {
    /// Makes an empty one. Allocates.
    fn new() -> Injection {
        Injection {
            ring: Arc::new(Ring::with_room(INJECT_ROOM)),
            replies: Arc::new(Ring::with_room(REPLY_ROOM)),
            missed: Arc::default(),
            blocks: Arc::default(),
        }
    }

    /// Takes each packet of SysEx that the plugin sent on its first group
    /// since the last call, in order, and returns how many the ring had no
    /// room for in all.
    ///
    /// Thread: main.
    pub(crate) fn read(&self, mut each: impl FnMut([u32; 4])) -> u64 {
        while let Some(entry) = self.replies.pop() {
            each(entry.words);
        }
        self.missed.load(Ordering::Relaxed)
    }

    /// Takes the tab's packets as a block does, without counting a block.
    #[cfg(test)]
    pub(crate) fn take(&self) -> usize {
        std::iter::from_fn(|| self.ring.pop()).count()
    }

    /// Counts a block, as a block does once it ends.
    #[cfg(test)]
    pub(crate) fn count_block(&self) {
        self.blocks.fetch_add(1, Ordering::Release);
    }

    /// Queues `packets` at frame 0 of the plugin's next block, and returns
    /// whether they fit. All of them go into one block, or none does.
    ///
    /// Thread: main.
    pub(crate) fn send(&self, packets: &[[u32; 4]]) -> bool {
        let entries: Vec<Entry> = packets
            .iter()
            .map(|&words| Entry {
                at: 0,
                frame: 0,
                incoming: true,
                words,
            })
            .collect();
        self.ring.push_whole(&entries)
    }

    /// Returns whether packets wait for a block.
    ///
    /// Thread: main.
    pub(crate) fn waiting(&self) -> bool {
        self.ring.waiting() > 0
    }

    /// Returns how many blocks have played. A block counts once it has
    /// logged what it sent.
    ///
    /// Thread: any.
    pub(crate) fn blocks(&self) -> u64 {
        self.blocks.load(Ordering::Acquire)
    }
}

/// A MIDI message that went into the plugin or came out of it, as the
/// Activity log shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    /// [`Direction::Input`] if it went into the plugin from an input, and
    /// [`Direction::Output`] if the plugin sent it to the outputs.
    pub(crate) direction: Direction,
    /// When it played: its block's start, and its frame's time after that.
    pub(crate) at: std::time::Instant,
    /// Its frame in its block.
    pub(crate) frame: u32,
    /// Its packet.
    pub(crate) words: [u32; 4],
}

/// What each stream's audio side shares with the main thread: the log of
/// each message, and the counts of what the log missed and of what the
/// format dropped.
///
/// The main thread keeps a clone, so a stream's clone is never the last.
#[derive(Clone, Debug)]
pub(crate) struct MidiLog {
    ring: Arc<Ring>,
    /// How many messages the ring had no room for.
    missed: Arc<AtomicU64>,
    /// How many packets reached the plugin in no form, because the format
    /// has none for them or their block was full.
    dropped: Arc<AtomicU64>,
}

impl MidiLog {
    /// Makes an empty log. Allocates.
    pub(crate) fn new() -> MidiLog {
        MidiLog {
            ring: Arc::new(Ring::with_room(LOG_ROOM)),
            missed: Arc::default(),
            dropped: Arc::default(),
        }
    }

    /// Counts `count` packets that reached the plugin in no form.
    ///
    /// Thread: any. Allocates nothing.
    pub(crate) fn count_dropped(&self, count: u64) {
        if count > 0 {
            self.dropped.fetch_add(count, Ordering::Relaxed);
        }
    }

    /// Logs `event`, which went in or came out of a block that began at
    /// `start`, at `rate` frames a second, or counts it as missed when the
    /// ring is full.
    ///
    /// Thread: audio. Allocates nothing.
    fn see(&self, direction: Direction, start: Instant, rate: f64, event: &Event) {
        let after = f64::from(event.offset) * 1e9 / rate.max(1.0);
        let entry = Entry {
            at: start.nanos().saturating_add(after as u64),
            frame: event.offset,
            incoming: direction == Direction::Input,
            words: event.words,
        };
        if !self.ring.push(entry) {
            self.missed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// A format's render, with the MIDI-CI tab's SysEx put in first and each
/// MIDI message in and out logged.
struct Logged {
    inner: Box<dyn Render>,
    log: MidiLog,
    injection: Injection,
    /// The tab's packets followed by the block's own, with capacity for both
    /// from the start, so a block allocates nothing.
    merged: Vec<Event>,
    /// Whether the plugin replies to MIDI-CI in-band, so its MIDI-CI goes to
    /// the tab and not to the devices.
    in_band: bool,
    /// What the plugin sent, without its MIDI-CI, for the devices, with
    /// capacity for a block's packets out from the start.
    outgoing: Vec<Event>,
    /// Whether a device's SysEx on the first group is under way at the end
    /// of the last block, so the tab's packets wait.
    device_sysex: bool,
    /// Whether the plugin's MIDI-CI on the first group is under way, so its
    /// packets stay off the devices.
    plugin_ci: bool,
    rate: f64,
    /// When the next block starts.
    start: Instant,
}

/// Returns whether a SysEx on the first group is under way after `events`,
/// starting from `open`. Any other message on the group but a real-time one
/// ends one, as UMP's rules for SysEx say.
fn first_group_sysex(open: bool, events: &[Event]) -> bool {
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

impl Render for Logged {
    fn starts_at(&mut self, start: Instant) {
        self.start = start;
    }

    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let Logged {
            inner,
            log,
            injection,
            merged,
            in_band,
            outgoing,
            device_sysex,
            plugin_ci,
            rate,
            start,
        } = self;
        let (rate, start) = (*rate, *start);
        // The tab's packets wait while a device's SysEx on the first group is
        // under way, which they would cut, and while the block has no room
        // for them beside the devices' MIDI.
        let waiting = injection.ring.waiting();
        let room = MAX_EVENTS.saturating_sub(block.midi.len());
        let own = block.midi;
        let block = if waiting > 0 && !*device_sysex && waiting <= room {
            merged.clear();
            while let Some(entry) = injection.ring.pop() {
                merged.push(Event::new(0, entry.words));
            }
            merged.extend(own.iter().copied());
            let frames = block.frames;
            block.with_midi(frames, merged)
        } else {
            block
        };
        *device_sysex = first_group_sysex(*device_sysex, own);
        let incoming = block.midi;
        let mut next = 0;
        let mut see_incoming_up_to = |frame: u32| {
            while let Some(event) = incoming.get(next).filter(|event| event.offset <= frame) {
                log.see(Direction::Input, start, rate, event);
                next += 1;
            }
        };
        inner.render(block, &mut |events| {
            outgoing.clear();
            for event in events {
                // What went in at or before this message's frame goes first,
                // so the log keeps the block's order.
                see_incoming_up_to(event.offset);
                log.see(Direction::Output, start, rate, event);
                if !*in_band {
                    continue;
                }
                let Some(packet) = event.sysex7().filter(|_| event.group() == 0) else {
                    let cuts = event.group() == 0
                        && event.message_type().has_group()
                        && !event.is_real_time();
                    *plugin_ci &= !cuts;
                    outgoing.push(*event);
                    continue;
                };
                if !injection.replies.push(Entry {
                    at: 0,
                    frame: event.offset,
                    incoming: false,
                    words: event.words,
                }) {
                    injection.missed.fetch_add(1, Ordering::Relaxed);
                }
                if packet.form.begins() {
                    *plugin_ci = matches!(packet.data(), [0x7E, _, 0x0D, ..]);
                }
                if !*plugin_ci {
                    outgoing.push(*event);
                }
                if packet.form.ends() {
                    *plugin_ci = false;
                }
            }
            sent(if *in_band { outgoing } else { events });
        });
        see_incoming_up_to(u32::MAX);
        // After the log, so a block that counts has logged what it sent.
        injection.blocks.fetch_add(1, Ordering::Release);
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

    /// Keeps the author's choice of a device, or forgets it for `None`.
    fn set(&self, direction: Direction, name: &str, on: Option<bool>) {
        let mut picks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (direction, name.to_owned());
        match on {
            Some(on) => picks.insert(key, on),
            None => picks.remove(&key),
        };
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

/// The MIDI settings that a session keeps: each device that the author
/// switched, by its direction and name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MidiSettings {
    pub(crate) picks: BTreeMap<(Direction, String), bool>,
}

impl MidiSettings {
    /// Reads the settings that [`write`](Self::write) wrote. It skips a line
    /// that it can't read, so a file from another version keeps its other
    /// settings.
    pub(crate) fn read(text: &str) -> MidiSettings {
        let mut settings = MidiSettings::default();
        for line in text.lines() {
            let mut words = line.splitn(3, ' ');
            let (Some(kind), Some(state), Some(name)) = (words.next(), words.next(), words.next())
            else {
                continue;
            };
            let direction = match kind {
                "input" => Direction::Input,
                "output" => Direction::Output,
                _ => continue,
            };
            let on = match state {
                "on" => true,
                "off" => false,
                _ => continue,
            };
            if !name.is_empty() {
                settings.picks.insert((direction, name.to_owned()), on);
            }
        }
        settings
    }

    /// Returns the settings as the session keeps them, a line for each
    /// device.
    pub(crate) fn write(&self) -> String {
        let mut text = String::new();
        for ((direction, name), on) in &self.picks {
            let kind = match direction {
                Direction::Input => "input",
                Direction::Output => "output",
            };
            let state = if *on { "on" } else { "off" };
            text.push_str(&format!("{kind} {state} {name}\n"));
        }
        text
    }
}

/// A device as the MIDI tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeviceShown {
    /// The device, whether it is switched on, whether it is open, and why it
    /// did not open.
    pub(crate) listed: Listed,
    /// Whether the plugin's own filter passes it, so a switch that differs
    /// is the author's choice.
    pub(crate) by_filter: bool,
}

impl DeviceShown {
    /// Returns whether the author's switch differs from the plugin's filter.
    pub(crate) fn picked(&self) -> bool {
        self.listed.wanted != self.by_filter
    }
}

/// The counts that the log last said.
#[derive(Clone, Copy, Debug, Default)]
struct Said {
    missed: u64,
    dropped: u64,
}

/// The dev host's MIDI, on the main thread.
#[derive(Debug)]
pub(crate) struct DevMidi {
    /// The computer's devices, for a plugin that takes or sends MIDI.
    devices: Option<Midi>,
    /// The plugin's own filters, without the author's choices, to tell which
    /// switches differ from them.
    filters: Filters,
    picks: Picks,
    log: MidiLog,
    injection: Injection,
    /// A moment on the MIDI devices' clock and the same moment on the
    /// system's, to turn the log's times into the system's.
    clocks: (Instant, std::time::Instant),
    said: Said,
    /// The devices as the MIDI tab shows them, read again when they may have
    /// changed, so the plugin's filters run only then.
    shown: Vec<DeviceShown>,
    /// Whether `shown` must be read again at the next tick.
    stale: bool,
}

impl DevMidi {
    /// Reads the system's list of MIDI devices for a plugin named `name`
    /// that `takes` or `sends` MIDI, through `api` if it names one. The
    /// devices that `filters` pass are chosen, unless a switch in `kept`, the
    /// settings that the session kept, overrides the filter. It opens
    /// nothing yet.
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
        let mut midi = DevMidi::none();
        midi.filters = filters.clone();
        for ((direction, device), on) in &kept.picks {
            midi.picks.set(*direction, device, Some(*on));
        }
        let picked = midi.picks.over(filters);
        midi.devices = (takes || sends)
            .then(|| Midi::new(name, takes, sends, picked, api))
            .transpose()?;
        Ok(midi)
    }

    /// The MIDI of a plugin that opens no device.
    pub(crate) fn none() -> DevMidi {
        DevMidi {
            devices: None,
            filters: Filters::default(),
            picks: Picks::default(),
            log: MidiLog::new(),
            injection: Injection::new(),
            clocks: (Instant::now(), std::time::Instant::now()),
            said: Said::default(),
            shown: Vec::new(),
            stale: true,
        }
    }

    /// Activates `hosted` for `rate`, blocks of up to `max` frames and
    /// `layout`, and returns its audio side with each message in and out
    /// logged.
    ///
    /// # Errors
    ///
    /// Returns which call the plugin refused.
    pub(crate) fn render(
        &self,
        hosted: &dyn Hosted,
        rate: f64,
        max: usize,
        layout: Width,
    ) -> Result<Box<dyn Render>> {
        let inner = hosted.start(rate, max, layout, &self.log)?;
        Ok(Box::new(Logged {
            inner,
            log: self.log.clone(),
            injection: self.injection.clone(),
            merged: Vec::with_capacity(INJECT_ROOM + MAX_EVENTS),
            in_band: hosted.replies_in_band(),
            outgoing: Vec::with_capacity(MAX_EVENTS + MIDI_CI_EVENTS),
            device_sysex: false,
            plugin_ci: false,
            rate,
            start: Instant::now(),
        }))
    }

    /// Returns where the MIDI-CI tab's SysEx waits for the plugin's next
    /// block.
    pub(crate) fn injection(&self) -> &Injection {
        &self.injection
    }

    /// Returns `player` with the devices that the filters pass. They open
    /// again for each new stream, as the app's do.
    pub(crate) fn wire(&mut self, player: Player<Box<dyn Render>>) -> Player<Box<dyn Render>> {
        let Some(devices) = self.devices.as_mut() else {
            return player;
        };
        let (reader, writer) = devices.streams();
        let player = player.with_midi(reader).with_midi_out(writer);
        devices.watch(player.dropped());
        self.stale = true;
        player
    }

    /// Closes every device, as the stream that played them stops.
    pub(crate) fn stop(&mut self) {
        if let Some(devices) = self.devices.as_mut() {
            devices.stop();
        }
        self.stale = true;
    }

    /// Follows the system's list and the filters, as the app does once a
    /// tick, and returns up to `most` messages logged since the last call,
    /// and a line for each device that opened, closed or failed to open, and
    /// for each count of missed or dropped messages that rose.
    pub(crate) fn tick(
        &mut self,
        now: std::time::Instant,
        most: usize,
    ) -> (Vec<Seen>, Vec<String>) {
        let mut lines = Vec::new();
        if let Some(devices) = self.devices.as_mut() {
            self.stale |= devices.tick(now);
            lines = devices.take_lines();
        }
        if self.stale {
            self.shown = self.read_shown();
            self.stale = false;
        }
        let seen = std::iter::from_fn(|| self.log.ring.pop())
            .take(most)
            .map(|entry| self.seen(entry))
            .collect();
        let missed = self.log.missed.load(Ordering::Relaxed);
        if missed > self.said.missed {
            let noun = if missed == 1 { "message" } else { "messages" };
            lines.push(format!(
                "The log skipped {missed} MIDI {noun} so far, because MIDI came faster than the \
                 log is updated"
            ));
            self.said.missed = missed;
        }
        let dropped = self.log.dropped.load(Ordering::Relaxed);
        if dropped > self.said.dropped {
            let (noun, pronoun) = if dropped == 1 {
                ("message was", "it")
            } else {
                ("messages were", "them")
            };
            lines.push(format!(
                "{dropped} MIDI {noun} dropped so far, because the format has no event for \
                 {pronoun} or the block was full"
            ));
            self.said.dropped = dropped;
        }
        (seen, lines)
    }

    /// Returns each device that the plugin uses, as the MIDI tab shows it.
    pub(crate) fn shown(&self) -> &[DeviceShown] {
        &self.shown
    }

    /// Switches the devices of `direction` named `name` on or off, which
    /// opens or closes them at the next tick. A switch that agrees with the
    /// plugin's filter for each such device is not kept as the author's
    /// choice.
    pub(crate) fn pick(&mut self, direction: Direction, name: &str, on: bool) {
        let mut same = self
            .shown
            .iter()
            .filter(|shown| shown.listed.device.direction() == direction)
            .filter(|shown| shown.listed.device.name() == name)
            .peekable();
        let agrees = same.peek().is_some() && same.all(|shown| shown.by_filter == on);
        self.picks.set(direction, name, (!agrees).then_some(on));
        if let Some(devices) = self.devices.as_mut() {
            devices.refilter();
        }
        self.stale = true;
    }

    /// Reads the system's list at the next tick, for the tab's Rescan
    /// button.
    pub(crate) fn rescan(&mut self) {
        if let Some(devices) = self.devices.as_mut() {
            devices.rescan();
        }
    }

    /// Returns the settings for the session to keep.
    pub(crate) fn settings(&self) -> MidiSettings {
        MidiSettings {
            picks: self.picks.all(),
        }
    }

    /// Reads each device that the plugin uses, with what the plugin's own
    /// filter says of it.
    fn read_shown(&self) -> Vec<DeviceShown> {
        let Some(devices) = self.devices.as_ref() else {
            return Vec::new();
        };
        devices
            .listed()
            .into_iter()
            .map(|listed| {
                let filter = match listed.device.direction() {
                    Direction::Input => &self.filters.inputs,
                    Direction::Output => &self.filters.outputs,
                };
                let by_filter = filter(&listed.device);
                DeviceShown { listed, by_filter }
            })
            .collect()
    }

    /// Returns a logged entry with its time on the system's clock.
    fn seen(&self, entry: Entry) -> Seen {
        let (device, system) = self.clocks;
        let since = Duration::from_nanos(entry.at.saturating_sub(device.nanos()));
        Seen {
            direction: if entry.incoming {
                Direction::Input
            } else {
                Direction::Output
            },
            at: system + since,
            frame: entry.frame,
            words: entry.words,
        }
    }
}
