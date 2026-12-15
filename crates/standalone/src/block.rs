//! The audio device's interleaved buffer, played through a plugin in planar
//! blocks cut as a block plan says.
//!
//! The plugin's blocks are cut apart from the device's buffers: each block
//! is rendered ahead into a queue, and the device takes its frames from the
//! queue. The sound is the same whatever the cut, played at most a block
//! late.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use hapto_host::layout::Width;
use hapto_host::standalone::{
    MAX_CHANNELS, Port, Sent, Standalone, StandaloneAudio, StandaloneBlock,
};
use hapto_host::{Event, EventList, MAX_EVENTS, Plugin};
use hapto_midi_devices::{InputsReader, Instant, OutputsWriter};

#[cfg(hapto_keyboard)]
use crate::keyboard::{KeysIn, Link};
use crate::routes::{self, Routes};
use crate::settings::Blocks;
use crate::signal::{Generator, Signal};

/// The fewest frames of a device's buffer a part takes: a longer buffer is
/// filled in parts, each as long as this or the most frames a block holds,
/// whichever is more, so a block cut as the device asks reaches the most.
const PART: usize = 1024;

/// How many of the latest blocks' lengths a [`Plan`] keeps.
pub(crate) const RECENT: usize = 40;

/// What the app plays its blocks through: a plugin's audio side, in any
/// format.
pub(crate) trait Render: Send + 'static {
    /// Plays `block`, whose MIDI is the app's MIDI inputs at its frames, then
    /// passes what the plugin sent, at its frames, to `sent`.
    ///
    /// A plugin can have no channels, and a block no frames.
    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event]));

    /// Plays `block` as [`render`](Self::render) does, and passes `sent` what
    /// the plugin sent with MIDI-CI's replies apart, each with where it goes.
    ///
    /// The default passes everything that the plugin sent as its own MIDI,
    /// with no replies apart. The dev host's formats use it.
    fn render_routed(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(Sent<'_>)) {
        self.render(block, &mut |events| sent(Sent::from(events)));
    }

    /// Takes `start`, when the next block's first frame plays on the MIDI
    /// devices' clock, before [`render`](Self::render) plays it. The dev
    /// host's log stamps each message with it. The default ignores it.
    fn starts_at(&mut self, start: Instant) {
        let _ = start;
    }
}

impl Render for Box<dyn Render> {
    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        (**self).render(block, sent);
    }

    fn render_routed(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(Sent<'_>)) {
        (**self).render_routed(block, sent);
    }

    fn starts_at(&mut self, start: Instant) {
        (**self).starts_at(start);
    }
}

impl<P: hapto_host::Plugin> Render for StandaloneAudio<P> {
    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        self.process(block, sent);
    }

    fn render_routed(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(Sent<'_>)) {
        self.process_routed(block, sent);
    }
}

/// The app's MIDI inputs on the audio thread, with the reader, the block's
/// list that it reads into, and the port of each packet in the list.
#[derive(Debug)]
struct MidiIn {
    reader: InputsReader,
    block: EventList,
    /// The port of each packet of `block`, its input's, with room for as
    /// many as `block` holds.
    ports: Vec<Port>,
}

/// How many MIDI messages the app dropped since its stream started, of
/// each kind, which the player counts on the audio thread and the main
/// thread says.
#[derive(Debug, Default)]
pub(crate) struct Dropped {
    /// Packets that found no room in an input's ring.
    pub(crate) inputs: AtomicU64,
    /// Messages past a block's room.
    pub(crate) block: AtomicU64,
    /// Events that found no room in an output's queue, and messages that a
    /// device refused or a SysEx it couldn't take whole.
    pub(crate) outputs: AtomicU64,
    /// Messages that MIDI 1.0 has no message for.
    pub(crate) untranslated: AtomicU64,
}

impl Dropped {
    /// Returns the four counts, in the order of the fields.
    pub(crate) fn counts(&self) -> [u64; 4] {
        [&self.inputs, &self.block, &self.outputs, &self.untranslated]
            .map(|count| count.load(Ordering::Relaxed))
    }
}

/// What the main thread may change while blocks play, the cut and the test
/// signal, and the blocks played, which it reads.
#[derive(Debug)]
pub(crate) struct Plan {
    blocks: AtomicU8,
    signal: AtomicU8,
    played: AtomicU64,
    /// The latest blocks' lengths, the block numbered `n` at `n % RECENT`.
    recent: [AtomicU32; RECENT],
}

impl Plan {
    /// A plan that cuts blocks as `blocks` says, with `signal` on the inputs.
    pub(crate) fn new(blocks: Blocks, signal: Signal) -> Arc<Plan> {
        Arc::new(Plan {
            blocks: AtomicU8::new(blocks.index()),
            signal: AtomicU8::new(signal.index()),
            played: AtomicU64::new(0),
            recent: std::array::from_fn(|_| AtomicU32::new(0)),
        })
    }

    /// Cuts the next blocks as `blocks` says. Any thread.
    #[cfg(any(hapto_dev_host, test))]
    pub(crate) fn set(&self, blocks: Blocks) {
        self.blocks.store(blocks.index(), Ordering::Relaxed);
    }

    /// Returns how blocks are cut now.
    pub(crate) fn blocks(&self) -> Blocks {
        Blocks::from_index(self.blocks.load(Ordering::Relaxed))
    }

    /// Plays `signal` into the next blocks. Any thread.
    #[cfg(any(hapto_dev_host, test))]
    pub(crate) fn set_signal(&self, signal: Signal) {
        self.signal.store(signal.index(), Ordering::Relaxed);
    }

    /// Returns the signal the next blocks play.
    pub(crate) fn signal(&self) -> Signal {
        Signal::from_index(self.signal.load(Ordering::Relaxed))
    }

    /// Returns how many blocks were played.
    #[cfg(any(hapto_dev_host, test))]
    pub(crate) fn played(&self) -> u64 {
        // Pairs with the store in `count`, so each length counted is there.
        self.played.load(Ordering::Acquire)
    }

    /// Returns the latest blocks' lengths, up to [`RECENT`], the last one
    /// last. Read while blocks play, the oldest may be a newer block's.
    #[cfg(any(hapto_dev_host, test))]
    pub(crate) fn recent(&self) -> Vec<u32> {
        let played = self.played();
        let kept = played.min(RECENT as u64);
        (played - kept..played)
            .map(|n| self.recent[(n % RECENT as u64) as usize].load(Ordering::Relaxed))
            .collect()
    }

    fn count(&self, length: usize) {
        let length = u32::try_from(length).unwrap_or(u32::MAX);
        let n = self.played.load(Ordering::Relaxed);
        self.recent[(n % RECENT as u64) as usize].store(length, Ordering::Relaxed);
        self.played.store(n + 1, Ordering::Release);
    }
}

/// Where a plan is in cutting blocks: the awkward cycle's place and the
/// random plan's state.
#[derive(Debug)]
struct Cut {
    /// Where the awkward plan is in its cycle.
    cycle: usize,
    /// The random plan's state: a 32-bit xorshift, never 0.
    random: u32,
}

impl Cut {
    fn new() -> Cut {
        Cut {
            cycle: 0,
            random: 0x2545_f491,
        }
    }

    /// Returns the next block's length as `blocks` cuts it, of at most
    /// `max` frames, at least 1, or one past it for the awkward plan;
    /// `needed` is the frames the device still waits for. Every plan gives
    /// a block of frames within a few blocks.
    fn next(&mut self, blocks: Blocks, max: usize, needed: usize) -> usize {
        match blocks {
            Blocks::Device => needed.min(max),
            Blocks::Fixed => max,
            Blocks::Random => {
                let mut x = self.random;
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                self.random = x;
                1 + x as usize % max
            }
            Blocks::Awkward => {
                // Each one past the maximum at most, which the buffers hold.
                let cycle = [
                    1,
                    0,
                    max,
                    3.min(max),
                    max + 1,
                    max - 1,
                    17.min(max),
                    0,
                    max / 2 + 1,
                ];
                let length = cycle[self.cycle % cycle.len()];
                self.cycle = self.cycle.wrapping_add(1);
                length
            }
        }
    }
}

/// The first `count` lengths `blocks` cuts, of at most `max` frames, from a
/// device that asks for `buffer` frames at a time, as a player cuts them:
/// what the settings window draws for each plan.
#[cfg(any(hapto_dev_host, test))]
pub(crate) fn preview(blocks: Blocks, max: usize, buffer: usize, count: usize) -> Vec<usize> {
    let max = max.max(1);
    let mut cut = Cut::new();
    let mut needed = 0;
    (0..count)
        .map(|_| {
            if needed == 0 {
                needed = buffer;
            }
            let length = cut.next(blocks, max, needed);
            needed -= length.min(needed);
            length
        })
        .collect()
}

impl<P: Plugin> Player<StandaloneAudio<P>> {
    /// The shipped app's player: an audio side of `plugin`, laid out as
    /// `layout`, to a device of `device_channels` at `sample_rate`, in blocks
    /// of up to `max` frames cut as `plan` says. The app and its allocation
    /// gate both make it here, so the gate runs what the app plays.
    pub(crate) fn of_app(
        plugin: &Standalone<P>,
        layout: Width,
        device_channels: usize,
        sample_rate: f64,
        max: usize,
        plan: Arc<Plan>,
    ) -> Self {
        Player::new(
            plugin.audio(),
            layout,
            device_channels,
            sample_rate,
            max,
            plan,
        )
    }
}

/// Plays a device's buffers through a [`Render`], with the test signal on
/// every input, in blocks of up to `max` frames cut as its [`Plan`] says.
///
/// Device channel `c` takes the plugin's output `c`. A plugin with one output
/// plays it on every channel, and a channel the plugin has no output for is
/// silent. It allocates nothing once made.
#[derive(Debug)]
pub(crate) struct Player<R> {
    render: R,
    signal: Generator,
    device_channels: usize,
    max: usize,
    /// The most frames of a device's buffer taken at once.
    part: usize,
    plan: Arc<Plan>,
    cut: Cut,
    /// One block's channels, room for one past the maximum.
    inputs: Vec<Vec<f32>>,
    outputs: Vec<Vec<f32>>,
    /// The frames rendered and not yet played, per output.
    queue: Vec<Vec<f32>>,
    queued: usize,
    /// The app's MIDI inputs, read into each block, if any.
    midi: Option<MidiIn>,
    /// The keyboard's notes, put ahead of each block's MIDI, if it is shown.
    #[cfg(hapto_keyboard)]
    keys: Option<KeysIn>,
    /// The app's MIDI outputs, which each block's MIDI goes to, if any.
    midi_out: Option<OutputsWriter>,
    /// Which outputs the plugin's MIDI and MIDI-CI's replies go to, or every
    /// output for all of it, without routes.
    routes: Option<Arc<Routes>>,
    /// What the app's MIDI dropped, which the main thread reads.
    dropped: Arc<Dropped>,
    /// The device's rate, which places a block's MIDI in time.
    sample_rate: f64,
    /// When the device requested the buffer that it's filling now.
    asked: Instant,
    /// How many frames of that buffer the parts before this one fill.
    ahead: usize,
    /// How many frames that buffer holds.
    buffer: usize,
}

impl<R: Render> Player<R> {
    /// Plays through `render`, laid out as `layout`, to a device of
    /// `device_channels` channels at `sample_rate`, in blocks of up to `max`
    /// frames. A layout wider than [`MAX_CHANNELS`] plays its first ones.
    pub(crate) fn new(
        render: R,
        layout: Width,
        device_channels: usize,
        sample_rate: f64,
        max: usize,
        plan: Arc<Plan>,
    ) -> Self {
        let max = max.max(1);
        let channels =
            |count: usize, frames: usize| vec![vec![0.0; frames]; count.min(MAX_CHANNELS)];
        // The clock starts at its first read, which waits for any other
        // thread's first read to finish, so it is read here, on the main
        // thread, and never first on the audio thread.
        let _ = Instant::now();
        Player {
            render,
            signal: Generator::new(plan.signal(), sample_rate),
            device_channels: device_channels.max(1),
            max,
            part: PART.max(max),
            plan,
            cut: Cut::new(),
            inputs: channels(layout.inputs, max + 1),
            outputs: channels(layout.outputs, max + 1),
            // A block is cut only while the queue is short of a part, and
            // holds up to one past the maximum.
            queue: channels(layout.outputs, PART.max(max) + max + 1),
            queued: 0,
            midi: None,
            #[cfg(hapto_keyboard)]
            keys: None,
            midi_out: None,
            routes: None,
            dropped: Arc::default(),
            sample_rate,
            asked: Instant::from_nanos(0),
            ahead: 0,
            buffer: 0,
        }
    }

    /// Returns what the app's MIDI drops, counted as the player plays, for
    /// the main thread to read.
    pub(crate) fn dropped(&self) -> Arc<Dropped> {
        Arc::clone(&self.dropped)
    }

    /// Sends the plugin's MIDI to the app's outputs through `writer`, each
    /// block's MIDI due where its frames fall in the device's stream.
    ///
    /// Without a writer, the MIDI goes nowhere.
    pub(crate) fn with_midi_out(mut self, writer: Option<OutputsWriter>) -> Self {
        self.midi_out = writer;
        self
    }

    /// Plays the MIDI that `reader` reads from the app's inputs into each
    /// block.
    ///
    /// Without a reader, each block's MIDI in is empty.
    pub(crate) fn with_midi(mut self, reader: Option<InputsReader>) -> Self {
        self.midi = reader.map(|reader| MidiIn {
            reader,
            block: EventList::with_capacity(MAX_EVENTS),
            ports: Vec::with_capacity(MAX_EVENTS),
        });
        self
    }

    /// Plays the notes of the keyboard that `link` is the app's side of
    /// into each block, ahead of the inputs' MIDI.
    ///
    /// Without a link, no keyboard plays.
    #[cfg(hapto_keyboard)]
    pub(crate) fn with_keys(mut self, link: Option<&Arc<Link>>) -> Self {
        self.keys = link.map(KeysIn::new);
        self
    }

    /// Sends the plugin's MIDI and MIDI-CI's replies to the outputs that
    /// `routes` names, and marks each block for MIDI-CI if they say that the
    /// plugin replies to it.
    ///
    /// Without routes, every output gets all that the plugin sends.
    pub(crate) fn with_routes(mut self, routes: Option<Arc<Routes>>) -> Self {
        self.routes = routes;
        self
    }

    /// Fills `data`, the device's interleaved buffer, with the plugin's
    /// output for the next frames.
    pub(crate) fn play(&mut self, data: &mut [f32]) {
        self.play_at(data, Instant::now());
    }

    /// Does what [`play`](Self::play) does, for a buffer that the device
    /// requested at `asked`.
    pub(crate) fn play_at(&mut self, data: &mut [f32], asked: Instant) {
        let width = self.device_channels;
        self.asked = asked;
        self.ahead = 0;
        self.buffer = data.len() / width;
        for part in data.chunks_mut(self.part * width) {
            let frames = part.len() / width;
            while self.queued < frames {
                let length = self
                    .cut
                    .next(self.plan.blocks(), self.max, frames - self.queued);
                self.play_block(length);
            }
            self.interleave(part, frames);
            self.dequeue(frames);
            self.ahead += frames;
        }
    }

    /// Returns when a block rendered now begins, as many frames after the
    /// device's request as the buffer's earlier parts and the queue hold.
    fn block_start(&self) -> Instant {
        let frames = (self.ahead + self.queued) as f64;
        let after = frames * 1e9 / self.sample_rate.max(1.0);
        self.asked.after(Duration::from_nanos(after as u64))
    }

    /// Returns the time up to which a block of `length` frames rendered now
    /// reads the app's MIDI in.
    ///
    /// It's where the block's frames end on the stream's timeline, one device
    /// buffer back, and never past the device's request. So each block in a
    /// buffer reads its own share of the time since the previous buffer, as
    /// long as the block is.
    fn input_until(&self, length: usize) -> Instant {
        let end = (self.ahead + self.queued + length) as f64 - self.buffer as f64;
        let after = end * 1e9 / self.sample_rate.max(1.0);
        let until = (self.asked.nanos() as f64 + after).max(0.0);
        Instant::from_nanos(until as u64).min(self.asked)
    }

    /// Renders a block of `length` frames onto the queue.
    fn play_block(&mut self, length: usize) {
        let start = self.block_start();
        let until = self.input_until(length);
        self.signal.set(self.plan.signal());
        if let Some((first, rest)) = self.inputs.split_first_mut() {
            let first = &mut first[..length];
            self.signal.fill(first);
            for channel in rest {
                channel[..length].copy_from_slice(first);
            }
        }
        let (ins, outs) = (self.inputs.len(), self.outputs.len());
        let mut inputs: [&[f32]; MAX_CHANNELS] = [&[]; MAX_CHANNELS];
        for (slot, channel) in inputs.iter_mut().zip(&self.inputs) {
            *slot = &channel[..length];
        }
        let mut outputs: [&mut [f32]; MAX_CHANNELS] = std::array::from_fn(|_| &mut [][..]);
        for (slot, channel) in outputs.iter_mut().zip(&mut self.outputs) {
            *slot = &mut channel[..length];
        }
        let dropped = &*self.dropped;
        let (midi, ports) = match &mut self.midi {
            Some(MidiIn {
                reader,
                block,
                ports,
            }) => {
                block.clear();
                ports.clear();
                reader.read_with_slots(until, length, block, |slot, count| {
                    let room = ports.capacity() - ports.len();
                    ports.extend(std::iter::repeat_n(routes::port(slot), count.min(room)));
                });
                dropped.inputs.store(reader.dropped(), Ordering::Relaxed);
                let past_room = u64::from(block.dropped());
                if past_room > 0 {
                    dropped.block.fetch_add(past_room, Ordering::Relaxed);
                }
                (block.as_slice(), ports.as_slice())
            }
            None => (&[][..], &[][..]),
        };
        #[cfg(hapto_keyboard)]
        let (midi, ports) = match &mut self.keys {
            Some(keys) => keys.join(midi, ports),
            None => (midi, ports),
        };
        let rate = self.sample_rate;
        let (midi_out, routes) = (&mut self.midi_out, self.routes.as_deref());
        let mut sent = |sent: Sent<'_>| match (midi_out.as_mut(), routes) {
            (Some(writer), Some(routes)) => routes.send(writer, start, rate, sent),
            (Some(writer), None) => writer.write(start, rate, sent.all()),
            (None, _) => {}
        };
        let block =
            StandaloneBlock::new(&inputs[..ins], &mut outputs[..outs]).with_midi(length, midi);
        let block = if routes.is_some_and(Routes::replies) {
            block.with_midi_ci(ports)
        } else {
            block
        };
        self.render.starts_at(start);
        self.render.render_routed(block, &mut sent);
        if let Some(writer) = &self.midi_out {
            dropped.outputs.store(writer.dropped(), Ordering::Relaxed);
            dropped
                .untranslated
                .store(writer.untranslated(), Ordering::Relaxed);
        }
        let at = self.queued;
        for (queue, output) in self.queue.iter_mut().zip(&self.outputs) {
            queue[at..at + length].copy_from_slice(&output[..length]);
        }
        self.queued += length;
        self.plan.count(length);
    }

    fn interleave(&self, part: &mut [f32], frames: usize) {
        let mono = self.queue.len() == 1;
        for (frame, samples) in part
            .chunks_mut(self.device_channels)
            .take(frames)
            .enumerate()
        {
            for (channel, sample) in samples.iter_mut().enumerate() {
                let source = if mono { 0 } else { channel };
                *sample = self
                    .queue
                    .get(source)
                    .and_then(|queue| queue.get(frame))
                    .copied()
                    .unwrap_or(0.0);
            }
        }
    }

    /// Drops the first `frames` of the queue, which the device has played.
    fn dequeue(&mut self, frames: usize) {
        for queue in &mut self.queue {
            queue.copy_within(frames..self.queued, 0);
        }
        self.queued -= frames;
    }
}
