//! The app's MIDI in, with devices opened on the main thread and read into
//! each block on the audio thread.
//!
//! Every MIDI 1.0 device is merged on one group, as a host hands a plugin its
//! MIDI.

// The reader runs on the audio thread, where a panic ends the app's audio,
// so indexing, unwrap, expect, panic and unchecked arithmetic are denied. A
// provably safe site gives its reason in an `#[expect]`.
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

use hapto_ump::{Event, EventList, SysEx7, SysExForm, Upgrade};

use crate::Instant;
use crate::backend;
use crate::error::OpenError;
use crate::held::Held;
use crate::id::{Device, DeviceId, Direction};
use crate::ports::{InputSlot, OpenDevices, Port, Ports};
use crate::ring::{Consumer, Producer, ring};

/// How many inputs may be open at once.
pub const MAX_INPUTS: usize = 16;

/// Makes the app's MIDI in, with room in each input for `room` packets
/// between two blocks, and splits it into [`Inputs`] for the main thread and
/// [`InputsReader`] for the audio thread.
///
/// Every input's room and translation state is allocated here, so opening a
/// device later allocates only the system's own buffers and at most as much
/// room again for its SysEx, on the main thread.
///
/// A SysEx waits until its end comes, or until the larger of half the room
/// and all but 172 packets of it is taken. Those 172 are for the next buffer
/// that a device hands over. A packet carries six bytes of a SysEx, so
/// `inputs(1024)` holds one of about 5 KB whole. The groups of a MIDI 2.0
/// device share its input's room, so two long ones at once may be too much
/// for it. [`InputsReader`] says what becomes of one that finds no room.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, EventList, Instant, inputs};
///
/// let (mut inputs, mut reader) = inputs(1024);
/// // On the main thread, every keyboard that the computer has.
/// for device in Devices::new().inputs() {
///     if let Err(why) = inputs.open(device) {
///         eprintln!("{}: {why}", device.name());
///     }
/// }
///
/// let mut midi = EventList::with_capacity(2048);
/// // On the audio thread, once per block of 256 frames.
/// midi.clear();
/// reader.read(Instant::now(), 256, &mut midi);
/// ```
#[must_use]
pub fn inputs(room: usize) -> (Inputs, InputsReader) {
    let (producers, consumers): (Vec<_>, Vec<_>) = (0..MAX_INPUTS).map(|_| ring(room)).unzip();
    let inputs = Inputs {
        ports: Ports::new(producers),
        _shared: crate::OneThreadAtATime::default(),
    };
    (inputs, InputsReader::new(consumers))
}

/// The main thread's side of the app's MIDI in, with the open devices.
///
/// Every MIDI 1.0 device's messages arrive merged on group 1, as a host
/// hands a plugin its MIDI, so a plugin gets the same MIDI in the app as in
/// a host, and a mapping learned in one works in the other. On Linux, on
/// macOS and through Windows MIDI Services, a MIDI 2.0 device's messages
/// arrive on the groups the device sends them on, and a SysEx on one group
/// that fits in the input's room doesn't hold up or cut what comes on
/// another. A device that leaves while
/// open is closed at the next [`tick`](Self::tick), and every input closes
/// when this drops. Whether a device leaves or is closed, the reader ends the
/// notes and pedals it holds down, as [`InputsReader`] says.
///
/// Each open device holds one of the [`MAX_INPUTS`] slots until it closes.
/// [`InputsReader::read_with_slots`] names the slot of each packet that it
/// reads, and [`device`](Self::device) names the device in a slot.
///
/// A device that the system won't close leaves its buffers to the driver for
/// good, 16 KB on WinMM, which was seen to refuse the close of a USB keyboard
/// unplugged while open. Its notes still end, and its input takes the next
/// device.
///
/// Open: learn reads the packets alone, so a mapping can't name the device
/// that its controller came from, although the reader can name each
/// packet's slot.
///
/// Thread: main.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, inputs};
///
/// let mut devices = Devices::new();
/// let (mut inputs, _reader) = inputs(1024);
/// for device in devices.inputs() {
///     let _ = inputs.open(device);
/// }
///
/// // At each tick, follow the devices that come and go.
/// let changes = devices.tick();
/// for device in &changes.removed {
///     inputs.close(device.id());
/// }
/// for device in inputs.tick() {
///     println!("{} left", device.name());
/// }
/// for device in inputs.devices() {
///     println!("{} is open", device.name());
/// }
/// ```
pub struct Inputs {
    ports: Ports<backend::Input>,
    _shared: crate::OneThreadAtATime,
}

impl Port for backend::Input {
    type Room = Producer;

    fn has_left(&self) -> bool {
        backend::Input::has_left(self)
    }

    fn close(self) -> Option<Producer> {
        let mut producer = backend::Input::close(self)?;
        // After every packet that the device pushed, so the reader ends what
        // the device held down at the moment it closed.
        producer.close(Instant::now());
        Some(producer)
    }
}

impl fmt::Debug for Inputs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.devices()).finish()
    }
}

impl Inputs {
    /// Opens `device`, unless it is already open.
    ///
    /// # Errors
    ///
    /// Returns an [`OpenError`] if the device did not open.
    pub fn open(&mut self, device: &Device) -> Result<(), OpenError> {
        if device.direction() != Direction::Input {
            return Err(OpenError::NotAnInput);
        }
        self.ports.open(device, |_, mut producer| {
            producer.renew();
            backend::Input::open(device, producer)
        })
    }

    /// Closes the device that `id` names, if it is open, and returns whether
    /// it was.
    pub fn close(&mut self, id: &DeviceId) -> bool {
        self.ports.close(id)
    }

    /// Returns whether the device that `id` names is open.
    pub fn is_open(&self, id: &DeviceId) -> bool {
        self.ports.is_open(id)
    }

    /// Returns the open devices.
    pub fn devices(&self) -> impl Iterator<Item = &Device> {
        self.ports.devices()
    }

    /// Returns the slot of the device that `id` names, or `None` if it isn't
    /// open.
    pub fn slot(&self, id: &DeviceId) -> Option<InputSlot> {
        self.ports.index_of(id).and_then(InputSlot::new)
    }

    /// Returns the device open in `slot`, if any.
    pub fn device(&self, slot: InputSlot) -> Option<&Device> {
        self.ports.device_at(slot.index())
    }

    /// Pushes a packet into input `input`'s ring as a device would, if no
    /// device is open there, and returns whether it did.
    ///
    /// A hook for tests, which have no device to read.
    #[doc(hidden)]
    pub fn push(&mut self, input: usize, at: Instant, words: [u32; 4]) -> bool {
        let Some(producer) = self.ports.free_mut(input) else {
            return false;
        };
        producer.push(at, words);
        true
    }

    /// Closes and returns the devices that left while open.
    ///
    /// Call it once per tick.
    pub fn tick(&mut self) -> Vec<Device> {
        self.ports.tick()
    }
}

impl OpenDevices for Inputs {
    fn devices(&self) -> impl Iterator<Item = &Device> {
        Inputs::devices(self)
    }

    fn open(&mut self, device: &Device) -> Result<(), OpenError> {
        Inputs::open(self, device)
    }

    fn close(&mut self, id: &DeviceId) -> bool {
        Inputs::close(self, id)
    }

    fn tick(&mut self) -> Vec<Device> {
        Inputs::tick(self)
    }
}

/// The audio thread's side of the app's MIDI in, which reads every input
/// into each block, merged in the order that the messages came.
///
/// Each message lands at its time's frame, as the time since the last block
/// maps onto this one, so input plays a block late but keeps its timing
/// within the block. A message that came before the last block lands at the
/// first frame.
///
/// Each input is upgraded to MIDI 2.0 by its own translation, as an
/// exporter's MIDI is, so two devices' parameter numbers never mix. A new
/// device on an input starts its translation over at its first packet.
///
/// A device that closes, or a ring that drops packets, which may have been
/// note-offs, leaves no note on. A packet that the block has no room for is
/// lost in the same way. The reader ends every note and pedal that the
/// input's device holds down, with a note-off for each note and the
/// sostenuto and the damper lifted. They land at the close's frame, at the
/// frame of the first packet after the loss, or at the block's last frame
/// when nothing came after the loss. Those that the block has no room for
/// land at the next block's first frame, before any other message of that
/// input.
///
/// A SysEx from a device that sends no faster than the reader reads reaches
/// the block whole once all of it has come, at the frame its end came, and
/// other devices' messages go on meanwhile without cutting into it. One
/// that its input's room can't hold whole, as [`inputs`] says, goes out as it
/// comes, and so does one that begins right after a loss, after the loss's
/// note-offs. The packets of two groups' SysEx may then mix, so a plugin joins
/// each group's by itself. A loss, in the ring or past a block's room, breaks
/// a SysEx, and the reader drops the rest of it, as it drops the rest of one
/// whose start never came, so a SysEx never reaches a block whole with a hole
/// in it.
///
/// Open: a SysEx that goes out as it comes is cut by a message from another
/// input, because every input shares group 1.
///
/// Open: while a MIDI 1.0 device's SysEx waits for its end, the real-time
/// messages that the device sends meanwhile wait with it. So a plugin that
/// follows the device's MIDI clock gets no tick until the SysEx ends, is cut
/// short or goes out as it comes, and then gets every tick that waited at
/// once. A patch dump of 4 KB down a MIDI cable holds the clock for over a
/// second. A MIDI 2.0 device's go on meanwhile, while its SysEx fit in the
/// input's room.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{EventList, Instant, inputs};
///
/// let (_inputs, mut reader) = inputs(1024);
/// let mut midi = EventList::with_capacity(2048);
/// // Each block, on the audio thread, before the plugin plays it.
/// midi.clear();
/// reader.read(Instant::now(), 512, &mut midi);
/// assert_eq!(reader.dropped(), 0);
/// ```
pub struct InputsReader {
    lanes: Box<[Lane]>,
    /// When the last block was read.
    last: Option<Instant>,
}

/// One input, as the reader reads it.
///
/// The reader takes an input's messages in the order they came, each at its
/// stamp's frame, so they reach the plugin in that order only while the
/// driver's stamps never go back. Nothing here guards a stamp that does.
struct Lane {
    ring: Consumer,
    /// The input's translation to MIDI 2.0.
    upgrade: Upgrade,
    /// The notes and pedals that the input's device holds down, which its
    /// close, a loss or the next device on the input ends.
    held: Held,
    /// The time and entry count of the ring's next message in this block,
    /// found again only after that message is read, so a SysEx held for its
    /// end isn't scanned for every message from another input.
    head: Option<(Instant, usize)>,
    /// The groups, a bit each, where the plugin has the start of a SysEx that
    /// hasn't ended, with nothing lost since. A packet that goes on with a
    /// SysEx on any other group is dropped, so the plugin never joins the two
    /// sides of a hole.
    in_sysex: u16,
    /// Whether the table holds what a release had no room to end in its
    /// block, which the next block ends at its first frame.
    owed: bool,
}

impl Lane {
    /// Takes the ring's next `count` entries into `out` at `frame`.
    fn take(&mut self, count: usize, frame: u32, out: &mut EventList) {
        for _ in 0..count {
            let before = self.ring.last();
            let Some(entry) = self.ring.pop() else {
                return;
            };
            if entry.mark.renewed_since(before) {
                // The device before this one never closed in the ring.
                self.release(frame, out);
                self.start_over();
            } else if entry.mark.lost_since(before) {
                self.lose(frame, out);
            }
            if entry.mark.is_close() {
                self.release(frame, out);
                self.start_over();
            } else {
                self.read(entry.words, frame, out);
            }
        }
    }

    /// Reads one packet into `out` at `frame`, unless it goes on with a SysEx
    /// that a loss broke or whose start never came.
    ///
    /// A packet that `out` has no room for is lost, as one that the ring
    /// dropped is, and the table never reads it, so a note-off that the
    /// plugin never got leaves its note held there for a release to end.
    fn read(&mut self, words: [u32; 4], frame: u32, out: &mut EventList) {
        let event = Event::new(frame, words);
        let group = 1_u16
            .checked_shl(u32::from(event.group()))
            .unwrap_or_default();
        match sysex_form(words) {
            Some(form) if !form.begins() && self.in_sysex & group == 0 => return,
            Some(form) if form.ends() => self.in_sysex &= !group,
            Some(_) => self.in_sysex |= group,
            None if inside_sysex(words) => {}
            // Any other message ends a SysEx on its group.
            None => self.in_sysex &= !group,
        }
        let dropped = out.dropped();
        self.upgrade.event(&event, out);
        if out.dropped() == dropped {
            self.held.read(words);
        } else {
            self.lose(frame, out);
        }
    }

    /// Sends into `out`, at `frame`, the messages that end every note and
    /// pedal that the input's device holds, as many as `out` has room for.
    ///
    /// The rest stay held and owed, for the next block's first frame. Each
    /// of these messages is one event after the upgrade, so the room counts
    /// them exactly.
    fn release(&mut self, frame: u32, out: &mut EventList) {
        let room = out.capacity().saturating_sub(out.as_slice().len());
        let Lane { held, upgrade, .. } = self;
        held.release(room, |ending| {
            upgrade.event(&Event::new(frame, ending.midi1()), out);
        });
        self.owed = !self.held.is_empty();
    }

    /// Ends what the device holds after the ring lost packets, which may have
    /// been the device's note-offs, and has the rest of each SysEx that the
    /// loss broke dropped.
    fn lose(&mut self, frame: u32, out: &mut EventList) {
        self.release(frame, out);
        self.in_sysex = 0;
    }

    /// Starts the input's translation over, for the next device.
    fn start_over(&mut self) {
        self.upgrade.reset();
        self.in_sysex = 0;
    }
}

impl fmt::Debug for InputsReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputsReader")
            .field("last", &self.last)
            .field("dropped", &self.dropped())
            .finish_non_exhaustive()
    }
}

impl InputsReader {
    /// Returns a reader over `consumers`, one per input.
    pub(crate) fn new(consumers: Vec<Consumer>) -> InputsReader {
        let lanes = consumers
            .into_iter()
            .map(|ring| Lane {
                upgrade: Upgrade::new(),
                held: Held::new(),
                head: None,
                in_sysex: 0,
                owed: false,
                ring,
            })
            .collect();
        InputsReader { lanes, last: None }
    }

    /// Appends every message that came before `now` to `out`, at frames of a
    /// block of `frames` frames.
    ///
    /// It doesn't clear `out`, so a caller clears it at the start of each
    /// block.
    ///
    /// - Messages are in the order they came across every input, with ties
    ///   in input order.
    /// - A block of no frames reads nothing, so its messages wait for the
    ///   next.
    /// - A message past `out`'s room is dropped and counted in `out`, and
    ///   is a loss on its input, as [`InputsReader`] says.
    ///
    /// Thread: audio. Allocates nothing.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn read(&mut self, now: Instant, frames: usize, out: &mut EventList) {
        self.read_with_slots(now, frames, out, |_, _| {});
    }

    /// Does what [`read`](Self::read) does, and passes `from` each run of
    /// packets that one input appended to `out`, as the input's slot and the
    /// run's length, in the order of `out`.
    ///
    /// The runs cover every packet appended, so a caller can keep the slot of
    /// each packet beside `out`, and [`Inputs::device`] names the device in
    /// the slot. The note-offs that end what a device held belong to its
    /// slot too. Packets that a closed device left carry its slot, so once
    /// another device opens in that slot, [`Inputs::device`] names the new
    /// device for them.
    ///
    /// Thread: audio. Allocates nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi_devices::{EventList, InputSlot, Instant, inputs};
    ///
    /// let (_inputs, mut reader) = inputs(1024);
    /// let mut midi = EventList::with_capacity(2048);
    /// // The slot of each packet, with room for as many as `midi` holds.
    /// let mut slots: Vec<InputSlot> = Vec::with_capacity(2048);
    /// midi.clear();
    /// slots.clear();
    /// reader.read_with_slots(Instant::now(), 512, &mut midi, |slot, count| {
    ///     slots.extend(std::iter::repeat_n(slot, count));
    /// });
    /// assert_eq!(slots.len(), midi.as_slice().len());
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn read_with_slots(
        &mut self,
        now: Instant,
        frames: usize,
        out: &mut EventList,
        mut from: impl FnMut(InputSlot, usize),
    ) {
        if frames == 0 {
            return;
        }
        let last = self.last.replace(now).unwrap_or(now).min(now);
        for (index, lane) in self.lanes.iter_mut().enumerate() {
            // What the last block had no room to end goes first, before any
            // other message of its input.
            if lane.owed {
                let before = out.as_slice().len();
                lane.release(0, out);
                ran(index, before, out, &mut from);
            }
            lane.head = ready(&lane.ring, now);
        }
        // The earliest message across the inputs, or on a tie, the first
        // input's.
        while let Some((at, count, index, lane)) = self
            .lanes
            .iter_mut()
            .enumerate()
            .filter_map(|(index, lane)| lane.head.map(|(at, count)| (at, count, index, lane)))
            .min_by_key(|(at, ..)| *at)
        {
            let before = out.as_slice().len();
            lane.take(count, frame(at, last, now, frames), out);
            ran(index, before, out, &mut from);
            lane.head = ready(&lane.ring, now);
        }
        // A loss that no packet came after ends what its input held, as the
        // block's last message.
        let end = Event::last_offset(frames);
        for (index, lane) in self.lanes.iter_mut().enumerate() {
            if lane.ring.take_loss_at_end() {
                let before = out.as_slice().len();
                lane.lose(end, out);
                ran(index, before, out, &mut from);
            }
        }
    }

    /// Returns how many messages have been dropped because their input's ring
    /// was full.
    ///
    /// A drop means that the audio thread read too seldom for how fast the
    /// messages came.
    pub fn dropped(&self) -> u64 {
        self.lanes.iter().map(|lane| lane.ring.dropped()).sum()
    }
}

/// Passes `from` the run of packets that the input at `index` appended to
/// `out` since it held `before`, if it appended any.
fn ran(index: usize, before: usize, out: &EventList, from: &mut impl FnMut(InputSlot, usize)) {
    let count = out.as_slice().len().saturating_sub(before);
    if count > 0
        && let Some(slot) = InputSlot::new(index)
    {
        from(slot, count);
    }
}

/// The packets of a ring that a waiting SysEx leaves free for the next buffer
/// that a device hands over: one of 1024 bytes of SysEx at six bytes a packet,
/// plus one packet for what the stream held.
pub(crate) const BURST: usize = 172;

/// Returns a SysEx7 packet's form, or `None` for any other packet.
fn sysex_form(words: [u32; 4]) -> Option<SysExForm> {
    SysEx7::decode(words).map(|packet| packet.form)
}

/// Returns how many packets of a SysEx wait for its end in a ring with room
/// for `capacity` before it goes out as it comes: the larger of half the
/// room and the room less [`BURST`].
pub(crate) fn sysex_room(capacity: usize) -> usize {
    capacity.saturating_sub(BURST).max(capacity.div_euclid(2))
}

/// Returns whether the packet `words` may come inside a SysEx on its group
/// without ending it: a real-time message, or a utility or stream message,
/// which has no group.
pub(crate) fn inside_sysex(words: [u32; 4]) -> bool {
    let event = Event::new(0, words);
    event.is_real_time() || !event.message_type().has_group()
}

/// Returns the time and entry count of the next message that `ring` has
/// ready for a block that starts at `now`.
///
/// - A SysEx is ready once its end has come, as every packet to its end, at
///   its end's time. That includes the real-time, utility and stream
///   messages among them, which the UMP specification lets come inside a
///   SysEx.
/// - A loss, a new device or a close before its end breaks it there, and
///   what came is ready as it is.
/// - Until then it waits, unless the ring has less room left than [`BURST`]
///   and is at least half full, even while the rest of it is newer than the
///   block. It then goes out a packet at a time as it came, so the device's
///   next buffer of it still fits.
/// - It also stops waiting when the producer dropped packets after the
///   ring's newest entry and every entry is older than the block, because
///   that loss breaks it. What came is ready as it is, at its last packet's
///   time, and the loss is told at the block's end. If its end came just
///   before the drop, while this looked, it goes out in two parts.
/// - A start that is the first entry after a loss is ready alone, as any
///   other message is, so the loss is told at its frame. That SysEx then
///   goes out a packet at a time as it came.
/// - A message on another group cuts it too, and what came is ready as it
///   is. A MIDI 2.0 device's groups mix here only while its SysEx are too
///   long for the room together, because otherwise each comes into the ring
///   in one run.
fn ready(ring: &Consumer, now: Instant) -> Option<(Instant, usize)> {
    let first = ring.peek()?;
    if first.at >= now {
        return None;
    }
    // A close holds no packet, so it is no start either.
    let start = SysEx7::decode(first.words).filter(|packet| packet.form == SysExForm::Start);
    let Some(start) = start else {
        return Some((first.at, 1));
    };
    if first.mark.lost_since(ring.last()) {
        return Some((first.at, 1));
    }
    let count = ring.len();
    let mut latest = first.at;
    let mut scanned_all = true;
    for index in 1..count {
        let entry = ring.peek_at(index)?;
        // The rest comes in a later block.
        if entry.at >= now {
            scanned_all = false;
            break;
        }
        // A loss, a new device or a close breaks the SysEx there, so what
        // came goes out as it is.
        if entry.mark != first.mark {
            return Some((latest, index));
        }
        let part = SysEx7::decode(entry.words)
            .filter(|packet| packet.group == start.group && !packet.form.begins());
        match part.map(|packet| packet.form) {
            Some(SysExForm::End) => return Some((entry.at, index.saturating_add(1))),
            Some(_) => latest = entry.at,
            None if inside_sysex(entry.words) => {}
            // Another message cut the SysEx short, so what came goes out as
            // it is.
            None => return Some((latest, index)),
        }
    }
    if ring.len() >= sysex_room(ring.capacity()) {
        return Some((first.at, 1));
    }
    (scanned_all && ring.has_loss_at_end()).then_some((latest, count))
}

/// Returns the frame of `at` when the time from `last` to `now` maps onto a
/// block of `frames` frames, at least one.
fn frame(at: Instant, last: Instant, now: Instant, frames: usize) -> u32 {
    let span = u128::from(now.nanos().saturating_sub(last.nanos()));
    let into = u128::from(at.nanos().saturating_sub(last.nanos()));
    // An empty span puts everything at the first frame.
    let frame = into
        .saturating_mul(frames as u128)
        .checked_div(span)
        .unwrap_or(0);
    u32::try_from(frame)
        .unwrap_or(u32::MAX)
        .min(Event::last_offset(frames))
}

#[cfg(test)]
mod tests;
