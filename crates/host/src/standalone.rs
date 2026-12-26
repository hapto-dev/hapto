//! The standalone exporter: a plugin as an app of its own, with no host.
//!
//! An app makes a [`Standalone`] on its main thread, which becomes the
//! plugin's, activates it for its audio device, hands the [`StandaloneAudio`]
//! side to the device's callback, ticks it about 60 times a second, and opens
//! the plugin's editor ([`StandaloneEditor`]) in a window of its own. It is
//! the same engine every exporter drives, so activation, the block, the tick,
//! the saved block and teardown keep the rules they keep in a host.
//!
//! The app is the host. An edit the plugin or its page makes lands in the
//! parameter store, and there is no one else to tell; the saved block is the
//! app's to keep between runs. No automation reaches the plugin. Its MIDI
//! comes in each [`StandaloneBlock`], and what it sends goes to the app
//! through [`StandaloneAudio::process`]'s `sent`.
//!
//! For a plugin that names a MIDI-CI identity and takes MIDI, an app that
//! sends each of MIDI-CI's replies to the port that its inquiry came on says
//! so with [`StandaloneBlock::with_midi_ci`], and the engine then replies
//! for the plugin. [`StandaloneAudio::process_routed`] hands the app each
//! reply with where it goes ([`Sent`]).
//!
//! `hapto-standalone` is such an app, for any plugin.

#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::Arc;

use hapto_params::{HostEvent, ParamSet};

use crate::engine::{TAIL_INFINITE, TAIL_NONE};
use raw_window_handle::{HandleError, HasWindowHandle};

use crate::boundary::{ParentWindow, guard};
use crate::engine::{
    EditorSlot, Engine, HostBlock, HostLink, MidiIn, Opened, Outcome, Release, Restart, Setup, To,
};
use crate::layout::Width;
use crate::{Event, LoadError, Plugin, Size, Status, Tail, Transport, widths};

/// The most channels a block of the audio side carries each way: its lists
/// of them live on the audio thread's stack, so a block allocates nothing.
pub const MAX_CHANNELS: usize = 32;

/// The standalone app's link: it is the host, so nothing is told.
#[derive(Debug, Clone, Copy)]
struct Link;

impl HostLink for Link {
    const ACTIVATION_TELLS_LATENCY: bool = true;
    const QUEUES: bool = false;
    const READS_ARTICULATIONS: bool = false;
    const READS_PROFILES: bool = false;
    /// The engine replies in a block whose app says, with
    /// [`StandaloneBlock::midi_ci`], that it sends each reply to the port
    /// that its inquiry came on.
    const ANSWERS_MIDI_CI: bool = true;

    fn tell(&self, _set: &ParamSet, _event: HostEvent) {}

    fn restart(&self, _restart: Restart) {}

    fn state_changed(&self) {}
}

/// One instance of a plugin, as a standalone app drives it.
///
/// Thread: main. It is made on the app's main thread, which becomes the
/// plugin's, and is not `Send`. Only its [`audio`](Self::audio) side goes to
/// the audio thread.
///
/// The app drops the audio side, by stopping its device, before this. One
/// still alive then could reach the instance, so the instance leaks, as an
/// exporter's does when its host might still call it, and the leak is a
/// fault. An editor may outlive it: the last editor to drop then frees the
/// plugin, on this thread.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/gain.rs")]
/// use hapto_host::standalone::{Standalone, StandaloneBlock};
///
/// let app = Standalone::<Gain>::new();
/// app.activate(48_000.0, 4, Width::STEREO)?;
///
/// // The device's callback owns the audio side.
/// let mut audio = app.audio();
/// let input = [1.0_f32; 4];
/// let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
/// let inputs = [&input[..], &input[..]];
/// // Four frames, as long as the channels, with no MIDI in, and nothing kept
/// // of what the plugin sends.
/// let outputs = &mut [&mut left[..], &mut right[..]];
/// audio.process(StandaloneBlock::new(&inputs, outputs), |_| {});
/// assert_eq!(left, [1.0; 4], "0 dB");
///
/// // The app's tick, about 60 times a second; its saved block, between runs.
/// app.tick();
/// let saved = app.save();
/// app.load(&saved)?;
/// drop(audio);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Standalone<P: Plugin> {
    /// Dropped by hand, inside a guard: a plugin whose drop panics must not
    /// unwind into the app.
    engine: ManuallyDrop<Arc<Engine<P, Link>>>,
    /// Cloned into each editor it hands out, so its count is the editors
    /// alive and one. An `Rc`, it also keeps the instance on the thread that
    /// made it.
    editors: Rc<()>,
}

impl<P: Plugin> fmt::Debug for Standalone<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Standalone")
            .field("plugin", &P::INFO.name)
            .finish_non_exhaustive()
    }
}

impl<P: Plugin> Default for Standalone<P> {
    fn default() -> Self {
        Self::new()
    }
}

/// Why an activation was refused.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/gain.rs")]
/// use hapto_host::standalone::{Refused, Standalone};
///
/// let app = Standalone::<Gain>::new();
/// // The gain declares stereo only.
/// let refused = app.activate(48_000.0, 512, Width::MONO);
/// assert_eq!(refused, Err(Refused::Layout(Width::MONO)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Refused {
    /// The plugin does not declare this layout.
    Layout(Width),
    /// A sample rate that is not a positive finite number.
    SampleRate(f64),
    /// The plugin is inside a call of its own, the app having called in from
    /// inside it; counted as a fault.
    Busy,
    /// The plugin panicked as it activated; counted as a fault. A panic after
    /// the new processor was in place, as the plugin took back the one before
    /// or was asked its latency, answers this too, though blocks then play
    /// through the new processor.
    Panicked,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Layout(layout) => write!(
                f,
                "the plugin declares no layout of {} in and {} out",
                layout.inputs, layout.outputs
            ),
            Refused::SampleRate(rate) => write!(f, "{rate} is no sample rate"),
            Refused::Busy => f.write_str("the plugin is busy in a call of its own"),
            Refused::Panicked => f.write_str("the plugin panicked as it activated"),
        }
    }
}

impl Error for Refused {}

/// Why a saved block was not loaded.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/gain.rs")]
/// use hapto_host::LoadError;
/// use hapto_host::standalone::{LoadRefused, Standalone};
///
/// let app = Standalone::<Gain>::new();
/// let refused = app.load(b"not a block");
/// assert!(matches!(refused, Err(LoadRefused::Block(LoadError::NotJson))));
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum LoadRefused {
    /// The block was refused for the reason it holds. It reads as that
    /// reason, and its source is the reason's.
    Block(LoadError),
    /// The plugin panicked inside the load, in its migration say; counted as
    /// a fault.
    Panicked,
}

impl fmt::Display for LoadRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadRefused::Block(error) => fmt::Display::fmt(error, f),
            LoadRefused::Panicked => {
                f.write_str("the plugin panicked as it loaded the saved block")
            }
        }
    }
}

impl Error for LoadRefused {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            LoadRefused::Block(error) => error.source(),
            LoadRefused::Panicked => None,
        }
    }
}

impl<P: Plugin> Standalone<P> {
    /// Creates the plugin on the calling thread, which becomes its main
    /// thread.
    ///
    /// # Panics
    ///
    /// When the plugin's declarations are refused, once a line with the
    /// reason is written, and when the plugin's own `new` panics: the app has
    /// no instance to run.
    ///
    /// It fails to compile for a plugin whose
    /// [`midi_groups`](crate::PluginInfo::midi_groups),
    /// [`note_controllers`](crate::PluginInfo::note_controllers) or
    /// [`registered_controllers`](crate::PluginInfo::registered_controllers)
    /// break the rules that their fields give for the build.
    pub fn new() -> Self {
        // The other exporters' macros check the info while compiling, and an
        // app's crate may use none of them.
        const { crate::check_info::<P>() };
        Standalone {
            engine: ManuallyDrop::new(Arc::from(Engine::new(Some(Link)))),
            editors: Rc::new(()),
        }
    }

    /// Activates the plugin for `sample_rate`, blocks of up to `max_frames`
    /// and `layout`, building a fresh processor, as a host's activation does.
    /// A longer block plays in pieces of `max_frames`.
    ///
    /// # Errors
    ///
    /// [`Refused`] says why it did not activate.
    pub fn activate(
        &self,
        sample_rate: f64,
        max_frames: usize,
        layout: Width,
    ) -> Result<(), Refused> {
        if !widths::<P>().contains(&layout) {
            return Err(Refused::Layout(layout));
        }
        let setup = Setup::new(sample_rate, max_frames).ok_or(Refused::SampleRate(sample_rate))?;
        let main = self.engine.main().ok_or(Refused::Busy)?;
        let activated = self
            .engine
            .guard(None, || Some(self.engine.activate(&main, setup, layout)));
        match activated {
            Some(true) => Ok(()),
            Some(false) => Err(Refused::Busy),
            None => Err(Refused::Panicked),
        }
    }

    /// Takes the processor back from the audio thread, once a running block
    /// finishes, and hands it to the plugin. Blocks are silent until the
    /// next activation.
    pub fn deactivate(&self) {
        if let Some(main) = self.engine.main() {
            self.engine.guard(false, || self.engine.deactivate(&main));
        }
    }

    /// Returns a side for the audio thread, which owns it.
    pub fn audio(&self) -> StandaloneAudio<P> {
        StandaloneAudio {
            engine: Arc::clone(&self.engine),
        }
    }

    /// Ticks the plugin: its parts, its idle, and its open editor, as an
    /// exporter's timer does. A panic inside is caught and counted.
    pub fn tick(&self) {
        self.engine.idle();
    }

    /// Asks the plugin for its editor, to open in a window of the app's.
    /// `None` when the plugin has none, or when it is busy in a call of its
    /// own, which counts as a fault.
    pub fn editor(&self) -> Option<StandaloneEditor<P>> {
        let main = self.engine.main()?;
        let slot = self.engine.guard(None, || self.engine.editor(&main))?;
        Some(StandaloneEditor {
            slot: ManuallyDrop::new(slot),
            engine: ManuallyDrop::new(Arc::clone(&self.engine)),
            _counted: Rc::clone(&self.editors),
        })
    }

    /// Writes the saved block, as a host saves it with a project.
    pub fn save(&self) -> Vec<u8> {
        self.engine.save()
    }

    /// Loads a saved block. A panic inside, in the plugin's migration say,
    /// is caught and counted as a fault, and refuses the block, as a host's
    /// load is refused.
    ///
    /// # Errors
    ///
    /// [`LoadRefused`] says why the block did not take. The first block
    /// refused also writes a line with the reason.
    pub fn load(&self, bytes: &[u8]) -> Result<(), LoadRefused> {
        self.engine.guard(Err(LoadRefused::Panicked), || {
            self.engine.load_saved(bytes).map_err(LoadRefused::Block)
        })
    }

    /// Returns the plugin's latency in frames, as the main thread last read
    /// it.
    pub fn latency(&self) -> u32 {
        self.engine.latency()
    }

    /// Returns the plugin's tail, as the main thread last read it.
    pub fn tail(&self) -> Tail {
        match self.engine.tail() {
            TAIL_NONE => Tail::None,
            TAIL_INFINITE => Tail::Infinite,
            frames => Tail::Frames(frames),
        }
    }

    /// Asks the next block to reset the processor first, as a host's stop
    /// does: for an app that starts its audio again after a pause.
    pub fn reset(&self) {
        self.engine.request_reset();
    }

    /// Returns the plugin's parameter set, which an app reads to show the
    /// parameters, and a surface of its own writes through.
    pub fn params(&self) -> &Arc<ParamSet> {
        self.engine.set()
    }

    /// Returns how many faults the instance has had, on every thread: a
    /// panic caught, a call refused, an editor that did not open. The first
    /// of each kind is also written as a line of text.
    pub fn faults(&self) -> u64 {
        self.engine.faults()
    }

    /// Runs `f` with the plugin, for [`Play`](crate::play::Play). `None`,
    /// counted as a fault, when the plugin is busy in a call of its own.
    #[cfg(feature = "test-host")]
    pub(crate) fn with_plugin<R>(&self, f: impl FnOnce(&mut P) -> R) -> Option<R> {
        self.engine.with_plugin(f)
    }
}

impl<P: Plugin> Drop for Standalone<P> {
    fn drop(&mut self) {
        // An editor still alive holds the engine too, on this thread, so the
        // last to drop frees the plugin here. Any other holder is an audio
        // side, which may run a block yet, and whose drop must not free the
        // plugin on the audio thread: the instance leaks instead.
        let editors = Rc::strong_count(&self.editors).saturating_sub(1);
        let audio_left = Arc::strong_count(&self.engine) > editors.saturating_add(1);
        if audio_left {
            // Before the release, which reports it.
            self.engine.audio_outlived();
        }
        let free = self.engine.release() == Release::Free;
        // SAFETY: taken once, here, as the instance drops, and never read
        // again.
        let engine = unsafe { ManuallyDrop::take(&mut self.engine) };
        if !free || audio_left {
            let _leaked = Arc::into_raw(engine);
        } else {
            // The plugin drops here when no editor holds it any more, inside
            // a guard of the process's own, since the instance's own goes
            // with it.
            guard((), || drop(engine));
        }
    }
}

/// The audio thread's side of a [`Standalone`]: it plays the app's blocks.
///
/// Thread: audio. It is `Send`, so a device's callback can own it, and it
/// allocates nothing.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/gain.rs")]
/// use hapto_host::standalone::{Standalone, StandaloneBlock};
///
/// let app = Standalone::<Gain>::new();
/// let mut audio = app.audio();
/// let mut out = [[0.5_f32; 8]; 2];
/// let [left, right] = &mut out;
/// // Before an activation a block is silence.
/// let outputs = &mut [&mut left[..], &mut right[..]];
/// let played = audio.process(StandaloneBlock::new(&[], outputs), |_sent| {});
/// assert_eq!(played, None);
/// assert_eq!(out, [[0.0; 8]; 2]);
/// ```
pub struct StandaloneAudio<P: Plugin> {
    engine: Arc<Engine<P, Link>>,
}

impl<P: Plugin> fmt::Debug for StandaloneAudio<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StandaloneAudio")
            .field("plugin", &P::INFO.name)
            .finish_non_exhaustive()
    }
}

impl<P: Plugin> StandaloneAudio<P> {
    /// Plays `block`, and returns the processor's status, or `None` for a
    /// block that did not play, whose outputs are silence.
    ///
    /// After a block plays, `sent` gets what the plugin sent, for the app to
    /// send to its devices. That is MIDI 2.0, each packet at a frame of the
    /// block, in the order sent. In a block with
    /// [`midi_ci`](StandaloneBlock::midi_ci) set, MIDI-CI's replies come
    /// first, and [`process_routed`](Self::process_routed) says where each
    /// goes.
    ///
    /// The processor sees the activation's layout, so a missing input reads
    /// silence. Two inputs may be one buffer, but inputs that share part of
    /// one are rejected, and the block is silence.
    pub fn process(
        &mut self,
        block: StandaloneBlock<'_, '_>,
        sent: impl FnOnce(&[Event]),
    ) -> Option<Status> {
        self.play(block, |events, _| sent(events))
    }

    /// Plays `block` as [`process`](Self::process) does, and passes `sent`
    /// what the plugin sent with MIDI-CI's replies apart, each with where it
    /// goes.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::Event;
    /// use hapto_host::standalone::{Port, ReplyTo, StandaloneBlock};
    /// use hapto_host::standalone::Standalone;
    ///
    /// let app = Standalone::<Gain>::new();
    /// app.activate(48_000.0, 4, Width::STEREO)?;
    /// let mut audio = app.audio();
    /// let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    /// let outputs = &mut [&mut left[..], &mut right[..]];
    /// // A note from the app's first port and a clock from its second.
    /// let midi = [
    ///     Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0]),
    ///     Event::new(2, [0x10F8_0000, 0, 0, 0]),
    /// ];
    /// let ports = [Port(0), Port(1)];
    /// let block = StandaloneBlock::new(&[], outputs)
    ///     .with_midi(4, &midi)
    ///     .with_midi_ci(&ports);
    /// audio.process_routed(block, |sent| {
    ///     for (to, packets) in sent.replies() {
    ///         match to {
    ///             // To the output that pairs with the input on `port`.
    ///             ReplyTo::Port(port) => println!("{} to port {}", packets.len(), port.0),
    ///             ReplyTo::Every => println!("{} to every port", packets.len()),
    ///             _ => {}
    ///         }
    ///     }
    ///     // The gain sends no MIDI of its own, and names no MIDI-CI identity.
    ///     assert!(sent.all().is_empty());
    /// });
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn process_routed(
        &mut self,
        block: StandaloneBlock<'_, '_>,
        sent: impl FnOnce(Sent<'_>),
    ) -> Option<Status> {
        self.play(block, |events, to| sent(Sent::new(events, to)))
    }

    /// Plays `block`, and passes `sent` what the plugin sent and the
    /// destination of each reply at its front.
    fn play(
        &mut self,
        block: StandaloneBlock<'_, '_>,
        sent: impl FnOnce(&[Event], &[To]),
    ) -> Option<Status> {
        let StandaloneBlock {
            inputs,
            outputs,
            frames,
            midi,
            ports,
            midi_ci,
            transport,
        } = block;
        let ins = &inputs[..inputs.len().min(MAX_CHANNELS)];
        let outs_len = outputs.len().min(MAX_CHANNELS);
        let frames = ins
            .iter()
            .map(|c| c.len())
            .chain(outputs[..outs_len].iter().map(|c| c.len()))
            .fold(frames, usize::min);
        if partly_overlapping(ins, frames) {
            for channel in outputs[..outs_len].iter_mut() {
                channel.fill(0.0);
            }
            return None;
        }
        let mut in_ptrs = [std::ptr::null_mut::<f32>(); MAX_CHANNELS];
        for (ptr, channel) in in_ptrs.iter_mut().zip(ins) {
            *ptr = channel.as_ptr().cast_mut();
        }
        let mut out_ptrs = [std::ptr::null_mut::<f32>(); MAX_CHANNELS];
        for (ptr, channel) in out_ptrs.iter_mut().zip(outputs.iter_mut()) {
            *ptr = channel.as_mut_ptr();
        }
        self.engine.set_midi_ci(midi_ci);
        let midi_in = |into: &mut MidiIn<'_>| {
            for (index, &event) in midi.iter().enumerate() {
                let port = ports.get(index).map_or(0, |port| port.0);
                into.push_from(event, port);
            }
        };
        let block = HostBlock {
            frames,
            inputs: &in_ptrs[..ins.len()],
            outputs: &out_ptrs[..outs_len],
            transport,
        };
        // SAFETY: each pointer is a channel borrowed for this call and at
        // least `frames` long, so valid for it. The outputs are exclusive
        // borrows, so none is read or written elsewhere meanwhile, and none
        // shares a float with another output or with any input. Two inputs
        // are one buffer or share no float in their first `frames`, as the
        // check above refused any other. The engine writes no input.
        let outcome = unsafe { self.engine.process_routed(block, |_| {}, midi_in, sent) };
        match outcome {
            Outcome::Played(status) => Some(status),
            // A block of no frames plays nothing, and is silence as a block
            // that did not play is.
            Outcome::Empty | Outcome::Silent => {
                for channel in outputs[..outs_len].iter_mut() {
                    channel.fill(0.0);
                }
                None
            }
        }
    }
}

/// One of the app's MIDI ports, which a packet of a [`StandaloneBlock`]
/// came in on, and which MIDI-CI's reply to it goes back to.
///
/// The app numbers its ports, such as its MIDI inputs, from 0.
///
/// # Examples
///
/// ```
/// use hapto_host::standalone::{Port, ReplyTo};
///
/// // A reply to a message that came in on the app's third input.
/// let to = ReplyTo::Port(Port(2));
/// assert_eq!(to, ReplyTo::Port(Port(2)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Port(pub u8);

/// Where one of MIDI-CI's replies goes. [`Sent::replies`] gives one with
/// each run of replies.
///
/// # Examples
///
/// ```
/// use hapto_host::standalone::{Port, ReplyTo};
///
/// // The ports that a reply goes to, in an app with three ports.
/// let ports = |to: ReplyTo| -> Vec<u8> {
///     match to {
///         ReplyTo::Port(port) => vec![port.0],
///         ReplyTo::Every => (0..3).collect(),
///         _ => Vec::new(),
///     }
/// };
/// assert_eq!(ports(ReplyTo::Every), [0, 1, 2]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReplyTo {
    /// The port that the last message from the reply's destination came in
    /// on, which for a reply is the message that it replies to.
    Port(Port),
    /// Every port, for a message to MIDI-CI's broadcast MUID, which is meant
    /// for every device, such as a report that a profile turned on, and for
    /// one to a device that the plugin hasn't heard from.
    Every,
}

impl From<To> for ReplyTo {
    fn from(to: To) -> ReplyTo {
        match to {
            To::Port(port) => ReplyTo::Port(Port(port)),
            To::Every => ReplyTo::Every,
        }
    }
}

/// What a block sent, for the app to pass to its devices: MIDI-CI's replies,
/// each with where it goes, then the plugin's own MIDI.
///
/// [`StandaloneAudio::process_routed`] hands one to the app after each block
/// that plays.
///
/// # Examples
///
/// ```
/// use hapto_host::Event;
/// use hapto_host::standalone::Sent;
///
/// // What a block with no replies sent is the plugin's own MIDI.
/// let notes = [Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
/// let sent = Sent::from(&notes[..]);
/// assert_eq!(sent.own(), &notes[..]);
/// assert_eq!(sent.replies().count(), 0);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Sent<'a> {
    events: &'a [Event],
    /// The destination of each reply at the front of `events`.
    to: &'a [To],
}

impl<'a> Sent<'a> {
    /// Returns what a block sent, `events`, whose first packets are replies
    /// that `to` gives a destination each.
    fn new(events: &'a [Event], to: &'a [To]) -> Sent<'a> {
        let to = to.get(..to.len().min(events.len())).unwrap_or_default();
        Sent { events, to }
    }

    /// Returns every packet that the block sent, MIDI-CI's replies first,
    /// each at a frame of the block.
    #[must_use]
    pub fn all(&self) -> &'a [Event] {
        self.events
    }

    /// Returns the plugin's own MIDI, after MIDI-CI's replies.
    #[must_use]
    pub fn own(&self) -> &'a [Event] {
        self.events.get(self.to.len()..).unwrap_or_default()
    }

    /// Returns MIDI-CI's replies, at frame 0, as runs of whole messages that
    /// go to one place each, in the order sent.
    pub fn replies(&self) -> impl Iterator<Item = (ReplyTo, &'a [Event])> + 'a {
        let (mut events, mut to) = (self.events, self.to);
        std::iter::from_fn(move || {
            let &first = to.first()?;
            let run = to.iter().take_while(|&&next| next == first).count();
            let (packets, rest) = events.split_at_checked(run)?;
            events = rest;
            to = to.get(run..).unwrap_or_default();
            Some((ReplyTo::from(first), packets))
        })
    }
}

impl<'a> From<&'a [Event]> for Sent<'a> {
    /// Returns what a block sent with no reply, all of it the plugin's own.
    fn from(events: &'a [Event]) -> Sent<'a> {
        Sent { events, to: &[] }
    }
}

/// One block for [`StandaloneAudio::process`] to play, with its channels, its
/// length in frames and the app's MIDI in for it.
///
/// [`new`](Self::new) makes a block of audio only, as long as its shortest
/// channel. [`with_midi`](Self::with_midi) adds MIDI and sets the length, so
/// a plugin with no channels plays its MIDI too,
/// [`with_midi_ci`](Self::with_midi_ci) the port of each packet, for
/// MIDI-CI's replies, and [`with_transport`](Self::with_transport) the app's
/// song. An app can change any of the public fields afterwards.
///
/// `'a` borrows the lists and the MIDI, and `'c` the channels, so an app can
/// lend its list of outputs again for its next block.
///
/// # Examples
///
/// ```
/// use hapto_host::Event;
/// use hapto_host::standalone::StandaloneBlock;
///
/// let input = [0.5_f32; 8];
/// let (mut left, mut right) = ([0.0_f32; 8], [0.0_f32; 4]);
/// let inputs = [&input[..]];
/// let outputs = &mut [&mut left[..], &mut right[..]];
/// // Audio only, as long as its shortest channel.
/// let block = StandaloneBlock::new(&inputs, outputs);
/// assert_eq!(block.frames, 4);
///
/// // MIDI for a plugin with no channels, for as many frames as the app says.
/// let notes = [Event::new(2, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
/// let block = StandaloneBlock::new(&[], &mut []).with_midi(8, &notes);
/// assert_eq!((block.frames, block.midi.len()), (8, 1));
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub struct StandaloneBlock<'a, 'c> {
    /// The input channels. Past [`MAX_CHANNELS`], an input is not read.
    pub inputs: &'a [&'c [f32]],
    /// The output channels. Past [`MAX_CHANNELS`], an output is left as it
    /// was.
    pub outputs: &'a mut [&'c mut [f32]],
    /// How many frames the block plays. A channel shorter than that
    /// shortens it to the channel's length.
    pub frames: usize,
    /// The app's packets for the block, in MIDI 1.0 or MIDI 2.0, each at a
    /// frame of the block.
    ///
    /// The engine upgrades MIDI 1.0 as it does an exporter's MIDI.
    ///
    /// - The packets may come in any order, but those at one frame are read
    ///   in the order given.
    /// - A packet at or past the block's end plays at the last frame.
    /// - A packet past the room that
    ///   [`ProcessSetup::max_events`](crate::ProcessSetup::max_events) gives
    ///   is dropped and counted.
    pub midi: &'a [Event],
    /// The port that each packet of `midi` came in on, at the same index. A
    /// packet past it is on port 0, as every packet is when it's empty.
    pub ports: &'a [Port],
    /// Whether the engine replies to MIDI-CI for the plugin in this block.
    /// An app sets it when it sends each reply to the port that
    /// [`process_routed`](StandaloneAudio::process_routed) names for it.
    ///
    /// For a plugin that names a MIDI-CI identity and takes MIDI, the engine
    /// then takes each MIDI-CI SysEx on the plugin's first group out of the
    /// block, so the processor never reads one. It sends the replies at
    /// frame 0 of a later block, ahead of the plugin's own MIDI. When the
    /// field is false, as it is unless the app sets it, the engine replies
    /// to nothing, and the processor receives MIDI-CI as any other SysEx.
    pub midi_ci: bool,
    /// The app's song at the block's first frame, for an app that has one.
    /// Unless the app sets it, the plugin reads that the app says nothing of
    /// a song.
    pub transport: Transport,
}

impl<'a, 'c> StandaloneBlock<'a, 'c> {
    /// Creates a block with no MIDI from `inputs` into `outputs`, as long as
    /// the shortest channel that it reads.
    ///
    /// With no channels, it has no frames.
    pub fn new(inputs: &'a [&'c [f32]], outputs: &'a mut [&'c mut [f32]]) -> Self {
        let ins = inputs
            .iter()
            .take(MAX_CHANNELS)
            .map(|channel| channel.len());
        let outs = outputs
            .iter()
            .take(MAX_CHANNELS)
            .map(|channel| channel.len());
        StandaloneBlock {
            frames: ins.chain(outs).min().unwrap_or(0),
            inputs,
            outputs,
            midi: &[],
            ports: &[],
            midi_ci: false,
            transport: Transport::default(),
        }
    }

    /// Returns the block `frames` long, with `midi` as its MIDI in.
    #[must_use]
    pub fn with_midi(self, frames: usize, midi: &'a [Event]) -> Self {
        StandaloneBlock {
            frames,
            midi,
            ..self
        }
    }

    /// Returns the block with [`midi_ci`](Self::midi_ci) set, and `ports`
    /// as the port of each packet of its MIDI, so the plugin replies to
    /// MIDI-CI and each reply goes to the port that its inquiry came on.
    #[must_use]
    pub fn with_midi_ci(self, ports: &'a [Port]) -> Self {
        StandaloneBlock {
            ports,
            midi_ci: true,
            ..self
        }
    }

    /// Returns the block with `transport` as the app's song.
    #[must_use]
    pub fn with_transport(self, transport: Transport) -> Self {
        StandaloneBlock { transport, ..self }
    }
}

/// Whether two of `inputs` share part of their first `frames` floats
/// without starting at the same one: the engine takes channels that are one
/// buffer or share nothing.
pub(crate) fn partly_overlapping(inputs: &[&[f32]], frames: usize) -> bool {
    let span = |channel: &&[f32]| {
        let start = channel.as_ptr() as usize;
        (start, start + frames * std::mem::size_of::<f32>())
    };
    inputs.iter().enumerate().any(|(index, a)| {
        let (a_start, a_end) = span(a);
        inputs[..index].iter().any(|b| {
            let (b_start, b_end) = span(b);
            a_start != b_start && a_start < b_end && b_start < a_end
        })
    })
}

/// The plugin's editor, opened in a window the app makes for it.
///
/// It keeps the editor's life as an exporter's view does: the size and scale
/// the app gives it, a close that waits for a call the editor is still in,
/// and a panic caught and counted. Its tick is the instance's: each
/// [`Standalone::tick`] ticks it while open. It closes as it drops.
///
/// Thread: main.
///
/// # Examples
///
/// ```
#[doc = include_str!("../doc/gain.rs")]
/// use hapto_host::standalone::Standalone;
///
/// let app = Standalone::<Gain>::new();
/// // The gain hands out no editor: the app shows a window of its own.
/// assert!(app.editor().is_none());
/// ```
pub struct StandaloneEditor<P: Plugin> {
    /// Each dropped by hand, inside a guard: an editor or a plugin whose
    /// drop panics must not unwind into the app.
    slot: ManuallyDrop<Rc<EditorSlot>>,
    engine: ManuallyDrop<Arc<Engine<P, Link>>>,
    /// Counts it among the instance's editors alive.
    _counted: Rc<()>,
}

impl<P: Plugin> fmt::Debug for StandaloneEditor<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StandaloneEditor")
            .field("plugin", &P::INFO.name)
            .field("slot", &self.slot)
            .finish_non_exhaustive()
    }
}

/// Why an editor did not open.
///
/// # Examples
///
/// ```
/// use hapto_host::standalone::OpenError;
///
/// let error = OpenError::Busy;
/// assert!(error.to_string().contains("in a call"));
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum OpenError {
    /// The window gave no handle.
    Window(HandleError),
    /// It was open already.
    Open,
    /// It was still in a call when the app opened it again. A fault of the
    /// instance, written in its report.
    Busy,
    /// The editor refused, with its reason. A fault of the instance, written
    /// in its report.
    Failed(Box<dyn Error>),
    /// The editor panicked inside its open. A fault of the instance.
    Panicked,
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Window(error) => write!(f, "the window gave no handle: {error}"),
            OpenError::Open => f.write_str("the editor is open already"),
            OpenError::Busy => f.write_str("the editor was still in a call"),
            OpenError::Failed(error) => write!(f, "the editor did not open: {error}"),
            OpenError::Panicked => f.write_str("the editor panicked as it opened"),
        }
    }
}

impl Error for OpenError {}

impl<P: Plugin> StandaloneEditor<P> {
    /// Returns the size the app gave last, or the one it opens at.
    pub fn size(&self) -> Size {
        self.slot.size()
    }

    /// Returns the scale the app gave last, 1 until it gives one.
    pub fn scale(&self) -> f64 {
        self.slot.scale()
    }

    /// Opens the editor inside `window`, which the app keeps until it
    /// [closes](Self::close) the editor or drops it.
    ///
    /// # Errors
    ///
    /// [`OpenError`] says why it did not open; the window then shows nothing
    /// of the editor's.
    pub fn open(&self, window: &impl HasWindowHandle) -> Result<(), OpenError> {
        let raw = window.window_handle().map_err(OpenError::Window)?.as_raw();
        // The slot catches a panic in the editor's own open; this catches
        // one after it, as the editor is told what arrived meanwhile.
        self.engine.guard(Err(OpenError::Panicked), || {
            let busy = "the app opened the editor again while it was still in a call, so it \
                        stays closed until the next open";
            match self
                .engine
                .open_editor(&self.slot, &ParentWindow::new(raw), busy)
            {
                Opened::Yes => Ok(()),
                Opened::Already => Err(OpenError::Open),
                Opened::Busy => Err(OpenError::Busy),
                Opened::Failed(error) => Err(OpenError::Failed(error)),
                Opened::Panicked => Err(OpenError::Panicked),
            }
        })
    }

    /// Closes the editor, now or once the call it is in returns.
    pub fn close(&self) {
        self.engine.guard((), || self.slot.close());
    }

    /// Gives the editor the size of its window, in logical pixels.
    pub fn set_size(&self, size: Size) {
        self.engine.guard((), || self.slot.set_size(size));
    }

    /// Gives the editor its window's scale: 1 at the system's base density.
    /// A scale that is not a positive finite number is passed over, as a
    /// VST3 view refuses one.
    pub fn set_scale(&self, scale: f64) {
        self.engine.guard((), || {
            self.slot.set_scale(scale);
        });
    }

    /// Whether it is open, or opening.
    pub fn is_open(&self) -> bool {
        self.slot.is_open()
    }
}

impl<P: Plugin> Drop for StandaloneEditor<P> {
    fn drop(&mut self) {
        self.close();
        // SAFETY: each taken once, here, as the editor drops, and never read
        // again.
        let (slot, engine) = unsafe {
            (
                ManuallyDrop::take(&mut self.slot),
                ManuallyDrop::take(&mut self.engine),
            )
        };
        // The editor drops with its slot, a fault of the instance's if it
        // panics. The plugin drops with the engine when this editor is the
        // last to hold it, the app having dropped its instance: inside a
        // guard of the process's own, since the instance's goes with it.
        engine.guard((), || drop(slot));
        guard((), || drop(engine));
    }
}
