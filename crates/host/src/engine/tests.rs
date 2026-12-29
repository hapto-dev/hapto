//! The engine's rules, each tested through every shell with one body.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use hapto_learn::{Config, LearnAudio, SESSION_KEY, Takes};
#[cfg(hapto_native_format)]
use hapto_params::host_id;
use hapto_params::{Declarer, Float, FloatDecl, Params, Value, audio_thread};
use hapto_session::{ApplyError, Participant, Registration, Section};
use hapto_ump::EventList;
use hapto_undo::{Bound, History};
use serde_json::{Map, Value as Json};

use super::process::tests::upgraded_cc;
#[cfg(any(feature = "vst3", hapto_au))]
use super::{EditorSlot, Engine, HostLink, Opened};
use crate::faults::written;
use crate::layout::Stereo;
#[cfg(feature = "cabi")]
use crate::layout::Width;
use crate::{
    AuCodes, Block, Category, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    Tail, boundary_faults,
};
#[cfg(any(feature = "vst3", hapto_au))]
use crate::{Editor, EditorParts, ParentWindow, Size};
#[cfg(any(feature = "vst3", hapto_au))]
use raw_window_handle::{RawWindowHandle, WebWindowHandle};

/// The parameters every plugin here declares: one gain, which hosts list
/// first.
#[derive(Clone)]
struct Gain {
    gain: Float,
}

impl Params for Gain {
    fn declare(p: &mut Declarer) -> Self {
        Gain {
            gain: p.add(FloatDecl::new("gain", "Gain", 0.0..=10.0, 0.0)),
        }
    }
}

/// What the probe saw, shared by the plugin and its processor, which the
/// tests run on the test's own thread.
#[derive(Default)]
struct Seen {
    activations: u32,
    deactivations: u32,
    /// Whether a processor was out as the plugin last built one.
    built_with_one_out: bool,
    resets: u32,
    panic_in_process: bool,
    panic_in_deactivate: bool,
    /// Whether every block ran with the audio-thread mark.
    marked_blocks: Option<bool>,
    /// Processors dropped, and how many of them on the audio thread.
    drops: u32,
    drops_marked: u32,
    tail: Option<Tail>,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
}

fn seen<R>(f: impl FnOnce(&mut Seen) -> R) -> R {
    SEEN.with(|seen| f(&mut seen.borrow_mut()))
}

/// A plugin whose processor adds its gain parameter to every sample. It
/// keeps the parameters it is handed and drops its parts.
struct Probe(Gain);

/// Reads the gain through the typed parameter `new` was handed.
struct Adder(Gain);

impl Processor for Adder {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        let marked = audio_thread::is_here();
        seen(|seen| seen.marked_blocks = Some(seen.marked_blocks.unwrap_or(true) && marked));
        assert!(!seen(|seen| seen.panic_in_process), "a processor's bug");
        let add = self.0.gain.get();
        for channel in block.audio.channels_mut() {
            for sample in channel {
                *sample += add;
            }
        }
        Status::Continue
    }

    fn reset(&mut self) {
        seen(|seen| seen.resets += 1);
    }
}

impl Drop for Adder {
    fn drop(&mut self) {
        let marked = audio_thread::is_here();
        seen(|seen| {
            seen.drops += 1;
            seen.drops_marked += u32::from(marked);
        });
    }
}

impl Plugin for Probe {
    const INFO: PluginInfo = PluginInfo {
        name: "Engine probe",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "1.0.0",
        id: "dev.hapto.engine-probe",
        vst3_class_id: [7; 16],
        au_codes: AuCodes {
            subtype: *b"engp",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, _: Parts) -> Self {
        seen(|seen| *seen = Seen::default());
        Probe(params)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        seen(|seen| {
            seen.built_with_one_out = seen.activations > seen.deactivations;
            seen.activations += 1;
        });
        Adder(self.0.clone())
    }

    fn deactivate(&mut self, processor: Adder) {
        seen(|seen| seen.deactivations += 1);
        // Before the processor drops, so the unwind drops it.
        assert!(
            !seen(|seen| seen.panic_in_deactivate),
            "a deactivation's bug"
        );
        drop(processor);
    }

    fn tail(&self) -> Tail {
        seen(|seen| seen.tail).unwrap_or(Tail::None)
    }
}

/// What a shell's host heard from the plugin since it was last asked.
#[derive(Debug, Default, PartialEq, Eq)]
struct Heard {
    /// How many times it was told that state it does not list changed.
    state: usize,
    /// Every other call: an edit's begin, value or end, a value to show at
    /// the tick, and a restart.
    other: usize,
}

/// What a shell's host heard of the gain: a gesture's begin, a value as the
/// host's 0 to 1, or an end, a value to show and not to record, or a request
/// to re-read every value. An Audio Units host hears no value with the event,
/// so its value is `None`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Edit {
    Begin,
    Value(Option<f64>),
    End,
    Shown(Option<f64>),
    Reread,
}

/// The sample rate, in hertz, that every shell activates at.
const SAMPLE_RATE: f64 = 48_000.0;

/// A shell's test host, as the shared bodies drive it.
trait Shell {
    /// What the shell's host was answered when the plugin refused a call.
    type Refused: std::fmt::Debug + PartialEq;
    fn create() -> Self;
    /// Activates in stereo at [`SAMPLE_RATE`] for blocks of up to 64 frames.
    fn activate(&mut self) -> Result<(), Self::Refused>;
    fn deactivate(&mut self);
    /// Deactivates, and returns what the host was answered. The C interface's
    /// deactivation answers nothing, so it returns `Ok` there.
    fn try_deactivate(&mut self) -> Result<(), Self::Refused>;
    /// What the host is answered for a deactivation in which the plugin's
    /// `deactivate` panicked.
    const PANICKED_DEACTIVATION: Result<(), Self::Refused>;
    /// Whatever the shell's host says as it starts processing and its song.
    fn start(&mut self);
    /// Whatever the shell's host does to ask for a reset.
    fn ask_reset(&mut self);
    /// Whether the shell's blocks tell of the host's song, which holds
    /// controller writes off while it plays.
    const HOLDS_WRITES_WHILE_THE_SONG_PLAYS: bool;
    /// Whether the shell's host routes MIDI controllers to the plugin one
    /// by one, so it reads them again when learn's mappings of them move.
    const ROUTES_CONTROLLERS: bool;
    /// A block of 8 frames of `input` in place; the left channel after it.
    fn play(&mut self, input: f32) -> [f32; 8];
    /// A silent block of 8 frames, with the host's note-on of C4 at the first.
    fn play_c4(&mut self);
    /// A write of the gain through the host's controller.
    fn write(&mut self, normalized: f64);
    fn gain(&self) -> f64;
    /// One main-thread tick.
    fn tick(&mut self);
    /// What the plugin told the host since the last call.
    fn heard(&self) -> Heard;
    /// The edits of the gain that the plugin told the host since the last
    /// call, and its requests to re-read every value, which
    /// [`heard`](Self::heard) counts too. The values of the gain that the
    /// host was to show come with them, which for VST3 are the last block's.
    /// It drops the rest.
    fn edits(&self) -> Vec<Edit>;
    /// The tail the host reads.
    fn tail(&self) -> u32;
    /// The saved block, through the host's save.
    fn save(&self) -> Vec<u8>;
    /// The host's load of a block, and what it was answered.
    fn load(&mut self, block: &[u8]) -> Result<(), Self::Refused>;
    fn expect_faults(&self, count: u64);
    /// Whether the running processor came with learn's audio side; `None`
    /// with no processor.
    fn holds_learn_audio(&self) -> Option<bool>;
    /// The host's text of the gain at `normalized`; `None` when the plugin
    /// refused the call.
    fn text(&self, normalized: f64) -> Option<String>;
    /// The gain's 0..1 that the host reads `text` as; `None` when the plugin
    /// refused the call.
    fn parse(&self, text: &str) -> Option<f64>;
}

/// A shell's test host that can create an instance its plugin runs on
/// another thread.
#[cfg(any(feature = "vst3", feature = "cabi"))]
trait Elsewhere: Shell {
    /// Creates the instance on another thread; this one calls it first.
    fn create_elsewhere() -> Self;
    /// The same block on a thread of its own, as a host's audio thread,
    /// with its processor told to panic or not; the left channel after it,
    /// and what was written on that thread.
    fn play_elsewhere(&mut self, input: f32, panic: bool) -> ([f32; 8], Vec<String>);
}

#[cfg(feature = "vst3")]
impl<P: Plugin> Elsewhere for crate::vst3::TestHost<P> {
    fn create_elsewhere() -> Self {
        Self::created_elsewhere()
    }

    fn play_elsewhere(&mut self, input: f32, panic: bool) -> ([f32; 8], Vec<String>) {
        let mut side = self.audio_side();
        on_another_thread(
            move || {
                let (mut left, mut right) = ([input; 8], [input; 8]);
                let block = &mut [&mut left[..], &mut right[..]];
                assert_eq!(side.process_in_place(block, 8, &[]), Ok(()));
                left
            },
            panic,
        )
    }
}

#[cfg(feature = "vst3")]
impl<P: Plugin> Shell for crate::vst3::TestHost<P> {
    type Refused = crate::vst3::Refused;
    const HOLDS_WRITES_WHILE_THE_SONG_PLAYS: bool = true;
    const ROUTES_CONTROLLERS: bool = true;

    fn create() -> Self {
        Self::new()
    }

    fn activate(&mut self) -> Result<(), Self::Refused> {
        self.setup(SAMPLE_RATE, 64)?;
        crate::vst3::TestHost::activate(self)
    }

    fn deactivate(&mut self) {
        assert_eq!(crate::vst3::TestHost::deactivate(self), Ok(()));
    }

    fn try_deactivate(&mut self) -> Result<(), Self::Refused> {
        crate::vst3::TestHost::deactivate(self)
    }

    // The component's guard answers a panic in `setActive` as an error.
    const PANICKED_DEACTIVATION: Result<(), Self::Refused> =
        Err(crate::vst3::Refused(::vst3::Steinberg::kInternalError));

    fn start(&mut self) {
        assert_eq!(crate::vst3::TestHost::start(self), Ok(()));
        self.play_song(true);
    }

    fn ask_reset(&mut self) {
        assert_eq!(self.stop(), Ok(()));
        assert_eq!(crate::vst3::TestHost::start(self), Ok(()));
    }

    fn play(&mut self, input: f32) -> [f32; 8] {
        let (mut left, mut right) = ([input; 8], [input; 8]);
        let block = &mut [&mut left[..], &mut right[..]];
        assert_eq!(self.process_in_place(block, 8, &[]), Ok(()));
        left
    }

    fn play_c4(&mut self) {
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        let block = &mut [&mut left[..], &mut right[..]];
        let c4 = crate::vst3::BusEvent::NoteOn {
            offset: 0,
            channel: 0,
            pitch: 60,
            velocity: 1.0,
            tuning: 0.0,
            id: 1,
        };
        assert_eq!(self.process_events(block, 8, &[c4], &[]), Ok(()));
    }

    fn write(&mut self, normalized: f64) {
        assert_eq!(self.set_normalized(host_id("gain"), normalized), Ok(()));
    }

    fn gain(&self) -> f64 {
        self.normalized(host_id("gain"))
    }

    fn tick(&mut self) {
        crate::vst3::TestHost::tick(self);
    }

    fn heard(&self) -> Heard {
        let calls = self.calls();
        let state = calls
            .iter()
            .filter(|call| **call == crate::vst3::HostCall::Dirty(true))
            .count();
        Heard {
            state,
            other: calls.len() - state,
        }
    }

    fn edits(&self) -> Vec<Edit> {
        use crate::vst3::HostCall;
        let gain = host_id("gain");
        let edit = |call| match call {
            HostCall::Begin(id) if id == gain => Some(Edit::Begin),
            HostCall::Perform(id, value) if id == gain => Some(Edit::Value(Some(value))),
            HostCall::End(id) if id == gain => Some(Edit::End),
            HostCall::Restart(flags) if flags & crate::vst3::RESTART_VALUES != 0 => {
                Some(Edit::Reread)
            }
            _ => None,
        };
        let shown = self.output_changes().into_iter();
        shown
            .filter(|&(id, _)| id == gain)
            .map(|(_, value)| Edit::Shown(Some(value)))
            .chain(self.calls().into_iter().filter_map(edit))
            .collect()
    }

    fn tail(&self) -> u32 {
        crate::vst3::TestHost::tail(self)
    }

    fn save(&self) -> Vec<u8> {
        crate::vst3::TestHost::save(self).expect("saved")
    }

    fn load(&mut self, block: &[u8]) -> Result<(), Self::Refused> {
        crate::vst3::TestHost::load(self, block)
    }

    fn expect_faults(&self, count: u64) {
        crate::vst3::TestHost::expect_faults(self, count);
    }

    fn holds_learn_audio(&self) -> Option<bool> {
        self.component().holds_learn_audio()
    }

    fn text(&self, normalized: f64) -> Option<String> {
        crate::vst3::TestHost::text(self, host_id("gain"), normalized)
    }

    fn parse(&self, text: &str) -> Option<f64> {
        crate::vst3::TestHost::parse(self, host_id("gain"), text)
    }
}

#[cfg(feature = "cabi")]
impl<P: Plugin + Send> Elsewhere for crate::cabi::TestHost<P> {
    fn create_elsewhere() -> Self {
        Self::created_elsewhere()
    }

    fn play_elsewhere(&mut self, input: f32, panic: bool) -> ([f32; 8], Vec<String>) {
        let side = self.audio_side();
        on_another_thread(
            move || {
                let (mut left, mut right) = ([input; 8], [input; 8]);
                side.process_in_place(&mut [&mut left, &mut right], 8);
                left
            },
            panic,
        )
    }
}

#[cfg(feature = "cabi")]
impl<P: Plugin> Shell for crate::cabi::TestHost<P> {
    type Refused = crate::cabi::Refused;
    const HOLDS_WRITES_WHILE_THE_SONG_PLAYS: bool = false;
    const ROUTES_CONTROLLERS: bool = false;

    fn create() -> Self {
        Self::new()
    }

    fn activate(&mut self) -> Result<(), Self::Refused> {
        crate::cabi::TestHost::activate(self, SAMPLE_RATE, 64, Width::STEREO)
    }

    fn deactivate(&mut self) {
        crate::cabi::TestHost::deactivate(self);
    }

    fn try_deactivate(&mut self) -> Result<(), Self::Refused> {
        crate::cabi::TestHost::deactivate(self);
        Ok(())
    }

    const PANICKED_DEACTIVATION: Result<(), Self::Refused> = Ok(());

    fn start(&mut self) {}

    fn ask_reset(&mut self) {
        self.reset();
    }

    fn play(&mut self, input: f32) -> [f32; 8] {
        let (mut left, mut right) = ([input; 8], [input; 8]);
        self.process_in_place(&mut [&mut left, &mut right], 8);
        left
    }

    fn play_c4(&mut self) {
        let c4 = crate::cabi::HaptoPacket {
            frame: 0,
            words: [0x4090_3C00, 0xFFFF_0000, 0, 0],
        };
        let midi = crate::cabi::MidiBlock {
            midi_in: &[c4],
            midi_out: &mut [],
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        self.process_with_midi(&mut [&mut [0.0; 8], &mut [0.0; 8]], 8, midi);
    }

    fn write(&mut self, normalized: f64) {
        self.set(0, normalized);
    }

    fn gain(&self) -> f64 {
        self.get(0)
    }

    fn tick(&mut self) {
        self.idle();
    }

    fn heard(&self) -> Heard {
        use crate::cabi::{HostCall, RESTART_STATE};
        let mut heard = Heard::default();
        for call in self.calls() {
            match call {
                HostCall::Restart(flags) => {
                    heard.state += usize::from(flags & RESTART_STATE != 0);
                    // A restart that names nothing is still a call.
                    heard.other += usize::from(flags & !RESTART_STATE != 0 || flags == 0);
                }
                _ => heard.other += 1,
            }
        }
        heard
    }

    fn edits(&self) -> Vec<Edit> {
        use crate::cabi::HostCall;
        let edit = |call| match call {
            HostCall::Begin(0) => Some(Edit::Begin),
            HostCall::Perform(0, value) => Some(Edit::Value(Some(value))),
            HostCall::End(0) => Some(Edit::End),
            HostCall::Show(0, value) => Some(Edit::Shown(Some(value))),
            HostCall::Restart(flags) if flags & crate::cabi::RESTART_VALUES != 0 => {
                Some(Edit::Reread)
            }
            _ => None,
        };
        self.calls().into_iter().filter_map(edit).collect()
    }

    fn tail(&self) -> u32 {
        crate::cabi::TestHost::tail(self)
    }

    fn save(&self) -> Vec<u8> {
        crate::cabi::TestHost::save(self).expect("saved")
    }

    fn load(&mut self, block: &[u8]) -> Result<(), Self::Refused> {
        crate::cabi::TestHost::load(self, block)
    }

    fn expect_faults(&self, count: u64) {
        crate::cabi::TestHost::expect_faults(self, count);
    }

    fn holds_learn_audio(&self) -> Option<bool> {
        crate::cabi::TestHost::holds_learn_audio(self)
    }

    /// No text is a refusal, because the interface answers a refused call
    /// with an empty one.
    fn text(&self, normalized: f64) -> Option<String> {
        let (text, whole) = crate::cabi::TestHost::text(self, 0, normalized, 64);
        (whole > 0).then_some(text)
    }

    fn parse(&self, text: &str) -> Option<f64> {
        crate::cabi::TestHost::parse(self, 0, text)
    }
}

#[cfg(hapto_au)]
impl<P: Plugin> Shell for crate::au::TestHost<P> {
    type Refused = crate::au::Refused;
    const HOLDS_WRITES_WHILE_THE_SONG_PLAYS: bool = false;
    const ROUTES_CONTROLLERS: bool = false;

    fn create() -> Self {
        let host = Self::new();
        assert_eq!(host.feed(), Ok(()));
        host
    }

    fn activate(&mut self) -> Result<(), Self::Refused> {
        // An initialized unit takes no new formats, and its `Initialize`
        // changes nothing, so a host that sets it up again uninitializes it
        // first.
        assert_eq!(self.uninitialize(), Ok(()));
        assert_eq!(self.set_buses(2, SAMPLE_RATE), Ok(()));
        assert_eq!(self.set_max_frames(64), Ok(()));
        self.initialize()
    }

    fn deactivate(&mut self) {
        assert_eq!(self.uninitialize(), Ok(()));
    }

    fn try_deactivate(&mut self) -> Result<(), Self::Refused> {
        self.uninitialize()
    }

    // `Uninitialize` answers success when its body panics, and the panic
    // comes after the instance is marked uninitialized.
    const PANICKED_DEACTIVATION: Result<(), Self::Refused> = Ok(());

    fn start(&mut self) {}

    fn ask_reset(&mut self) {
        assert_eq!(self.reset(), Ok(()));
    }

    fn play(&mut self, input: f32) -> [f32; 8] {
        self.set_input(input);
        left_as_played(self.render(8, 2))
    }

    fn play_c4(&mut self) {
        assert_eq!(self.midi([0x90, 60, 127], 0), Ok(()));
        self.play(0.0);
    }

    fn write(&mut self, normalized: f64) {
        assert_eq!(self.set_normalized(host_id("gain"), normalized), Ok(()));
    }

    fn gain(&self) -> f64 {
        self.normalized(host_id("gain"))
    }

    fn tick(&mut self) {
        crate::au::TestHost::tick(self);
    }

    fn heard(&self) -> Heard {
        use objc2_audio_toolbox::{kAudioUnitProperty_ClassInfo, kAudioUnitProperty_PresentPreset};

        use crate::au::Told;
        let told = self.told();
        let count = |id| {
            told.iter()
                .filter(|&&told| told == Told::Property(id))
                .count()
        };
        // A change of state is announced as the class info's and as the
        // present preset's, which Logic listens to instead.
        let state = count(kAudioUnitProperty_ClassInfo);
        assert_eq!(count(kAudioUnitProperty_PresentPreset), state, "{told:?}");
        Heard {
            state,
            other: told.len() - 2 * state,
        }
    }

    fn edits(&self) -> Vec<Edit> {
        use crate::au::Told;
        let gain = host_id("gain");
        thread_local! {
            /// Whether a gesture on the gain is open, from one call to the
            /// next, because a burst's values come at later ticks than its
            /// begin. Each test runs its host on a thread of its own.
            static OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        // A request to re-read every value reaches a listener as a value
        // change of each parameter, with no gesture open, because the event
        // system turns a change of any parameter into one for each. So a
        // change of the gain with none of another parameter is a value to
        // show, in a plugin with more than one parameter.
        let told = self.told();
        let every = told
            .iter()
            .any(|told| matches!(told, Told::Value(id) if *id != gain));
        let mut open = OPEN.get();
        let mut edits = Vec::new();
        for told in told {
            let edit = match told {
                Told::Begin(id) if id == gain => {
                    open = true;
                    Edit::Begin
                }
                Told::End(id) if id == gain => {
                    open = false;
                    Edit::End
                }
                Told::Value(id) if id == gain && open => Edit::Value(None),
                Told::Value(id) if id == gain && !every => Edit::Shown(None),
                Told::Value(id)
                    if id == gain
                        || id == objc2_audio_toolbox::kAUParameterListener_AnyParameter =>
                {
                    Edit::Reread
                }
                _ => continue,
            };
            if !(edit == Edit::Reread && edits.last() == Some(&Edit::Reread)) {
                edits.push(edit);
            }
        }
        OPEN.set(open);
        edits
    }

    fn tail(&self) -> u32 {
        let seconds = crate::au::TestHost::tail(self).expect("a tail");
        (seconds * SAMPLE_RATE).round() as u32
    }

    fn save(&self) -> Vec<u8> {
        crate::au::TestHost::save(self).expect("saved")
    }

    fn load(&mut self, block: &[u8]) -> Result<(), Self::Refused> {
        crate::au::TestHost::load(self, block)
    }

    fn expect_faults(&self, count: u64) {
        crate::au::TestHost::expect_faults(self, count);
    }

    fn holds_learn_audio(&self) -> Option<bool> {
        crate::au::TestHost::holds_learn_audio(self)
    }

    /// The host speaks in the gain's own units, which this converts from and
    /// to its 0..1.
    fn text(&self, normalized: f64) -> Option<String> {
        let set = self.engine().set();
        let decl = set.decl(set.by_host_id(host_id("gain"))?);
        let value = decl.kind.denormalize(normalized);
        crate::au::TestHost::text(self, host_id("gain"), Some(value)).ok()
    }

    fn parse(&self, text: &str) -> Option<f64> {
        let set = self.engine().set();
        let decl = set.decl(set.by_host_id(host_id("gain"))?);
        let value = crate::au::TestHost::parse(self, host_id("gain"), text).ok()?;
        Some(decl.kind.normalize(value))
    }
}

/// The left channel of an Audio Units render, as a host plays it. A render
/// that the unit refuses because it is uninitialized plays as silence.
#[cfg(hapto_au)]
fn left_as_played(rendered: Result<Vec<Vec<f32>>, crate::au::Refused>) -> [f32; 8] {
    match rendered {
        Ok(channels) => channels[0].as_slice().try_into().expect("8 frames"),
        Err(refused) => {
            assert_eq!(
                refused,
                crate::au::Refused(objc2_audio_toolbox::kAudioUnitErr_Uninitialized),
                "only an uninitialized unit refuses a render here"
            );
            [0.0; 8]
        }
    }
}

/// Runs `block` on a thread of its own with its processor told to panic or
/// not, and answers its result and what was written on that thread.
#[cfg(any(feature = "vst3", feature = "cabi"))]
fn on_another_thread(
    block: impl FnOnce() -> [f32; 8] + Send,
    panic: bool,
) -> ([f32; 8], Vec<String>) {
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                seen(|seen| seen.panic_in_process = panic);
                written();
                let left = block();
                (left, written())
            })
            .join()
            .expect("the audio thread")
    })
}

/// Runs each shared body through every shell built, with `$plugin`.
///
/// Bodies listed after `Elsewhere` create their instance on another thread,
/// so they skip Audio Units, which binds its plugin to the thread that opens
/// it. Bodies listed after `Editing` open the plugin's editor, so they skip
/// the C interface, which has none.
macro_rules! through_every_shell {
    ($plugin:ident: $($body:ident),* $(,)?) => {
        $(through_every_shell!(@body $plugin, $body, [vst3, cabi, au]);)*
    };
    (Elsewhere $plugin:ident: $($body:ident),* $(,)?) => {
        $(through_every_shell!(@body $plugin, $body, [vst3, cabi]);)*
    };
    (Editing $plugin:ident: $($body:ident),* $(,)?) => {
        $(through_every_shell!(@body $plugin, $body, [vst3, au]);)*
    };
    (@body $plugin:ident, $body:ident, [$($shell:ident),*]) => {
        mod $body {
            $(through_every_shell!(@test $plugin, $body, $shell);)*
        }
    };
    (@test $plugin:ident, $body:ident, vst3) => {
        #[cfg(feature = "vst3")]
        #[test]
        fn vst3() {
            super::$body::<crate::vst3::TestHost<super::$plugin>>();
        }
    };
    (@test $plugin:ident, $body:ident, cabi) => {
        #[cfg(feature = "cabi")]
        #[test]
        fn cabi() {
            super::$body::<crate::cabi::TestHost<super::$plugin>>();
        }
    };
    (@test $plugin:ident, $body:ident, au) => {
        #[cfg(hapto_au)]
        #[test]
        fn au() {
            super::$body::<crate::au::TestHost<super::$plugin>>();
        }
    };
}

// After the macro, which its bodies run through.
mod before_activation;
mod handoff;
mod live_values;
mod relay;
#[cfg(feature = "vst3")]
mod requests;
mod sent_midi;
mod shown;
mod text;
mod told;

through_every_shell!(
    Probe:
    the_parameters_new_is_handed_are_the_ones_the_host_writes,
    an_activation_while_active_rebuilds_and_recovers_a_panicked_processor,
    a_block_with_no_processor_is_silent,
    a_reset_runs_before_the_next_block_unless_an_activation_replaced_the_processor,
    a_controller_write_while_the_song_plays_is_held_off_only_where_the_host_sends_it_again,
    a_fault_on_the_audio_path_is_reported_at_the_next_tick_once_per_instance_and_kind,
    the_block_runs_marked_as_the_audio_thread_and_no_processor_drops_there,
    a_panic_in_deactivate_is_a_fault_and_the_processor_drops_once,
    a_finite_tail_never_reads_as_infinite,
    a_block_padded_with_nuls_loads_and_one_followed_by_anything_else_fails,
    a_release_reports_the_faults_no_tick_reported,
);

through_every_shell!(
    Elsewhere Probe:
    a_plugin_created_on_one_thread_runs_on_the_thread_that_calls_it_first,
    created_on_one_thread_driven_from_a_second_and_played_on_a_third,
);

fn the_parameters_new_is_handed_are_the_ones_the_host_writes<S: Shell>() {
    let mut host = S::create();
    host.write(0.5);
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(
        host.play(1.0),
        [6.0; 8],
        "the processor read 5 through the plugin's own parameter"
    );
}

#[cfg(any(feature = "vst3", feature = "cabi"))]
fn a_plugin_created_on_one_thread_runs_on_the_thread_that_calls_it_first<S: Elsewhere>() {
    let mut host = S::create_elsewhere();
    host.write(0.5);
    assert_eq!(host.activate(), Ok(()), "the main thread is this one");
    assert_eq!(
        seen(|seen| seen.activations),
        1,
        "the plugin is called here"
    );
    assert_eq!(host.play(1.0), [6.0; 8]);
    host.deactivate();
    assert_eq!(seen(|seen| seen.deactivations), 1);
}

fn an_activation_while_active_rebuilds_and_recovers_a_panicked_processor<S: Shell>() {
    let mut host = S::create();
    host.write(0.5);
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.play(1.0), [6.0; 8]);
    host.expect_faults(1);
    seen(|seen| seen.panic_in_process = true);
    assert_eq!(host.play(1.0), [0.0; 8], "the panicking block is silent");
    seen(|seen| seen.panic_in_process = false);
    assert_eq!(host.play(1.0), [0.0; 8], "and every block after it");

    assert_eq!(host.activate(), Ok(()), "again, while active");
    assert_eq!(seen(|seen| seen.activations), 2, "a fresh processor");
    assert_eq!(seen(|seen| seen.deactivations), 1, "the old one went back");
    assert!(!seen(|seen| seen.built_with_one_out), "first");
    assert_eq!(host.play(1.0), [6.0; 8], "playing again");
}

fn a_block_with_no_processor_is_silent<S: Shell>() {
    let mut host = S::create();
    host.write(0.5);
    assert_eq!(host.play(1.0), [0.0; 8], "never activated");
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.play(1.0), [6.0; 8]);
    host.deactivate();
    assert_eq!(host.play(1.0), [0.0; 8], "deactivated");
}

fn a_reset_runs_before_the_next_block_unless_an_activation_replaced_the_processor<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    host.play(0.0);
    host.ask_reset();
    assert_eq!(seen(|seen| seen.resets), 0, "not until a block");
    host.play(0.0);
    host.play(0.0);
    assert_eq!(seen(|seen| seen.resets), 1, "once, before the next block");

    host.ask_reset();
    assert_eq!(host.activate(), Ok(()));
    host.play(0.0);
    assert_eq!(
        seen(|seen| seen.resets),
        1,
        "the new processor has nothing to clear"
    );
}

fn a_controller_write_while_the_song_plays_is_held_off_only_where_the_host_sends_it_again<
    S: Shell,
>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    host.play(0.0);
    host.write(0.25);
    let expected = if S::HOLDS_WRITES_WHILE_THE_SONG_PLAYS {
        0.0
    } else {
        0.25
    };
    assert_eq!(host.gain(), expected);
    host.deactivate();
    host.write(0.75);
    assert_eq!(host.gain(), 0.75, "a deactivation ends it");
}

fn a_fault_on_the_audio_path_is_reported_at_the_next_tick_once_per_instance_and_kind<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    written();
    let total = boundary_faults();
    host.expect_faults(2);
    seen(|seen| seen.panic_in_process = true);
    host.play(1.0);
    assert_eq!(
        written(),
        Vec::<String>::new(),
        "nothing written on the audio path"
    );
    host.tick();
    let lines = written();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("hapto: Engine probe (instance ")
            && lines[0].contains("the processor panicked"),
        "{lines:?}"
    );
    assert_eq!(host.activate(), Ok(()), "recovered");
    host.play(1.0);
    host.tick();
    assert_eq!(
        written(),
        Vec::<String>::new(),
        "once per instance and kind"
    );
    seen(|seen| seen.panic_in_process = false);
    assert!(boundary_faults() >= total + 2, "counted for the process");
}

fn the_block_runs_marked_as_the_audio_thread_and_no_processor_drops_there<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.play(1.0);
    assert_eq!(
        seen(|seen| seen.marked_blocks),
        Some(cfg!(debug_assertions)),
        "marked in a debug build, which has the mark"
    );
    assert!(!audio_thread::is_here(), "and only for the block");
    host.expect_faults(1);
    seen(|seen| seen.panic_in_process = true);
    host.play(1.0);
    seen(|seen| seen.panic_in_process = false);
    assert_eq!(host.play(1.0), [0.0; 8], "silent, the processor kept");
    assert_eq!(
        host.activate(),
        Ok(()),
        "replacing the processor that panicked"
    );
    host.play(1.0);
    host.deactivate();
    assert_eq!(seen(|seen| (seen.drops, seen.drops_marked)), (2, 0));
}

fn a_panic_in_deactivate_is_a_fault_and_the_processor_drops_once<S: Shell>() {
    let mut host = S::create();
    host.write(0.5);
    assert_eq!(host.activate(), Ok(()));
    // A deactivation takes the processor out of the audio slot before the
    // plugin's `deactivate` panics, so the instance is inactive, whatever its
    // host was answered.
    host.expect_faults(1);
    seen(|seen| seen.panic_in_deactivate = true);
    let answered = host.try_deactivate();
    seen(|seen| seen.panic_in_deactivate = false);
    assert_eq!(answered, S::PANICKED_DEACTIVATION, "a deactivation");
    assert_eq!(
        seen(|seen| (seen.drops, seen.drops_marked)),
        (1, 0),
        "the processor dropped once, off the audio thread"
    );
    assert_eq!(host.play(1.0), [0.0; 8], "inactive");

    // A reactivation counts the panic and still builds the new processor, so
    // it succeeds and reads the plugin's answers again.
    assert_eq!(host.activate(), Ok(()));
    host.expect_faults(1);
    seen(|seen| {
        seen.panic_in_deactivate = true;
        seen.tail = Some(Tail::Frames(480));
    });
    let answered = host.activate();
    seen(|seen| seen.panic_in_deactivate = false);
    assert_eq!(answered, Ok(()), "a reactivation");
    assert_eq!(seen(|seen| (seen.drops, seen.drops_marked)), (2, 0));
    assert_eq!(host.tail(), 480, "the answers read again");
    assert_eq!(host.play(1.0), [6.0; 8], "the new processor plays");
    host.deactivate();
    assert_eq!(seen(|seen| (seen.activations, seen.deactivations)), (3, 3));
    assert_eq!(seen(|seen| (seen.drops, seen.drops_marked)), (3, 0));
}

/// A block on another thread plays each processor that an activation while
/// active installs, or finds the slot held and is silent, and each processor
/// goes back to the plugin and drops once, on this thread. Under Miri, this
/// checks the processor's box as it moves between the two threads.
#[cfg(feature = "cabi")]
#[test]
fn reactivations_while_another_thread_plays_hand_each_processor_back_once() {
    const BLOCKS: usize = if cfg!(miri) { 40 } else { 2_000 };
    const REACTIVATIONS: u32 = if cfg!(miri) { 12 } else { 200 };
    let mut host = crate::cabi::TestHost::<Probe>::new();
    host.write(0.5);
    assert_eq!(Shell::activate(&mut host), Ok(()));
    let side = host.audio_side();
    let heard = std::thread::scope(|scope| {
        let audio = scope.spawn(move || {
            let side = side;
            let mut heard = Vec::with_capacity(BLOCKS);
            for _ in 0..BLOCKS {
                let input = [1.0_f32; 8];
                let (mut left, mut right) = ([0.0_f32; 8], [0.0_f32; 8]);
                side.process(&[&input, &input], &mut [&mut left, &mut right], 8);
                heard.push(left);
            }
            heard
        });
        for _ in 0..REACTIVATIONS {
            assert_eq!(
                crate::cabi::TestHost::activate(&host, SAMPLE_RATE, 64, Width::STEREO),
                Ok(())
            );
            std::thread::yield_now();
        }
        audio.join().expect("the audio thread")
    });
    Shell::deactivate(&mut host);
    for left in heard {
        assert!(
            left == [6.0; 8] || left == [0.0; 8],
            "played or silent: {left:?}"
        );
    }
    let built = REACTIVATIONS + 1;
    assert_eq!(
        seen(|seen| (seen.activations, seen.deactivations)),
        (built, built)
    );
    assert_eq!(seen(|seen| (seen.drops, seen.drops_marked)), (built, 0));
}

#[cfg(any(feature = "vst3", feature = "cabi"))]
fn created_on_one_thread_driven_from_a_second_and_played_on_a_third<S: Elsewhere>() {
    let mut host = S::create_elsewhere();
    host.write(0.5);
    assert_eq!(host.activate(), Ok(()));
    host.start();
    let (left, lines) = host.play_elsewhere(1.0, false);
    assert_eq!(left, [6.0; 8]);
    assert!(lines.is_empty(), "{lines:?}");
    host.tick();
    assert_eq!(written(), Vec::<String>::new(), "no fault anywhere");

    host.expect_faults(1);
    let (left, lines) = host.play_elsewhere(1.0, true);
    assert_eq!(left, [0.0; 8], "the panicking block is silent");
    assert_eq!(
        lines,
        Vec::<String>::new(),
        "nothing written on the audio thread"
    );
    host.tick();
    let lines = written();
    assert!(
        lines.len() == 1 && lines[0].contains("the processor panicked"),
        "reported from the main thread's tick: {lines:?}"
    );
}

fn a_finite_tail_never_reads_as_infinite<S: Shell>() {
    let mut host = S::create();
    for (tail, answer) in [
        (Tail::Frames(u32::MAX), u32::MAX - 1),
        (Tail::Frames(480), 480),
        (Tail::Infinite, u32::MAX),
        (Tail::None, 0),
    ] {
        seen(|seen| seen.tail = Some(tail));
        assert_eq!(host.activate(), Ok(()));
        assert_eq!(host.tail(), answer, "{tail:?}");
    }
}

fn a_block_padded_with_nuls_loads_and_one_followed_by_anything_else_fails<S: Shell>() {
    let mut host = S::create();
    host.write(0.5);
    let block = host.save();
    host.write(0.25);
    let mut padded = block.clone();
    padded.extend([0; 16]);
    assert_eq!(host.load(&padded), Ok(()), "NUL padding is trimmed");
    assert_eq!(host.gain(), 0.5);

    host.write(0.25);
    let mut followed = block.clone();
    followed.extend(br#"{"next": "chunk"}"#);
    assert!(
        host.load(&followed).is_err(),
        "the host is told the load failed"
    );
    assert!(host.load(b"\0\0").is_err(), "padding alone is no block");
    assert!(host.load(b"not a block").is_err());
    assert_eq!(host.gain(), 0.25, "and nothing changed");
}

fn a_release_reports_the_faults_no_tick_reported<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.expect_faults(1);
    seen(|seen| seen.panic_in_process = true);
    host.play(1.0);
    seen(|seen| seen.panic_in_process = false);
    written();
    drop(host);
    let lines = written();
    assert!(
        lines.len() == 1 && lines[0].contains("the processor panicked"),
        "reported as the instance went: {lines:?}"
    );
}

/// What a plugin here hands the test, which runs it on the test's own
/// thread.
#[derive(Default)]
struct Handed {
    /// The number the plugin's participant holds.
    zoom: Rc<RefCell<Zoom>>,
    /// What the participant held when the plugin's idle last ran.
    zoom_at_idle: Option<f64>,
    history: Option<History>,
    /// A plain value the history records.
    level: Option<Value<f32>>,
    /// Learn's audio side, which a block would feed.
    learn: Option<LearnAudio>,
}

thread_local! {
    static HANDED: RefCell<Handed> = RefCell::default();
}

fn handed<R>(f: impl FnOnce(&mut Handed) -> R) -> R {
    HANDED.with(|handed| f(&mut handed.borrow_mut()))
}

/// A participant: a number saved under `zoom`, 1 by default.
#[derive(Debug)]
struct Zoom(f64);

impl Default for Zoom {
    fn default() -> Self {
        Zoom(1.0)
    }
}

impl Participant for Zoom {
    fn capture(&self) -> Section {
        Section::from(self.0)
    }

    fn apply(&mut self, section: Option<&Section>) -> Result<(), ApplyError> {
        self.0 = section.and_then(Section::as_f64).unwrap_or(1.0);
        Ok(())
    }
}

/// Registers a fresh [`Zoom`] with `parts`' session, handed to the test.
fn zoom(parts: &Parts) -> Registration {
    let zoom = Rc::new(RefCell::new(Zoom::default()));
    let registration = parts.session().register("zoom", &zoom).expect("a free key");
    handed(|handed| {
        *handed = Handed {
            zoom,
            ..Handed::default()
        }
    });
    registration
}

/// The host's saved block with `zoom` under the participant's key.
fn with_zoom(block: &[u8], zoom: f64) -> Vec<u8> {
    let mut block: Json = serde_json::from_slice(block).expect("JSON");
    block["extra"]["zoom"] = Json::from(zoom);
    serde_json::to_vec(&block).expect("JSON writes")
}

/// Keeps a participant, and notes in its idle what the participant holds.
struct Restoring {
    _zoom: Registration,
}

impl Plugin for Restoring {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    type Processor = Adder;

    fn new(_: Gain, parts: Parts) -> Self {
        Restoring {
            _zoom: zoom(&parts),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        unreachable!("never activated")
    }

    fn idle(&mut self) {
        handed(|handed| handed.zoom_at_idle = Some(handed.zoom.borrow().0));
    }
}

/// Turns undo and learn on, keeps a participant, and writes no idle. It
/// drops its parts, which the engine keeps.
struct Idleless {
    _zoom: Registration,
}

impl Plugin for Idleless {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, mut parts: Parts) -> Self {
        let history = parts.undo(Bound::default());
        let level = Value::new(0.0_f32, parts.set());
        history.enroll(&level, "Level").expect("a new value");
        parts.midi_learn(Config::default());
        parts
            .learn()
            .arm(params.gain.id(), Takes::CONTROLLER)
            .expect("a target");
        // As an activation would take it; this plugin is never activated.
        let learn = Driver::of(&parts).learn_audio().expect("learn is on");
        let registration = zoom(&parts);
        handed(|handed| {
            handed.history = Some(history);
            handed.level = Some(level);
            handed.learn = Some(learn);
        });
        Idleless {
            _zoom: registration,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        unreachable!("never activated")
    }
}

through_every_shell!(
    Restoring:
    hapto_ticks_the_parts_before_the_plugin_s_idle,
);

through_every_shell!(
    Idleless:
    a_plugin_that_writes_no_idle_still_has_its_parts_ticked,
);

through_every_shell!(
    Probe:
    a_plugin_that_turned_nothing_on_reports_nothing_as_it_ticks,
);

fn hapto_ticks_the_parts_before_the_plugin_s_idle<S: Shell>() {
    let mut host = S::create();
    host.tick();
    assert_eq!(handed(|handed| handed.zoom_at_idle), Some(1.0));
    let block = with_zoom(&host.save(), 2.0);
    assert_eq!(host.load(&block), Ok(()));
    host.tick();
    assert_eq!(
        handed(|handed| handed.zoom_at_idle),
        Some(2.0),
        "the idle after a load sees it applied"
    );
    host.expect_faults(0);
}

fn a_plugin_that_writes_no_idle_still_has_its_parts_ticked<S: Shell>() {
    let mut host = S::create();
    // An edit, and a controller learn hears, as a block would bring it.
    handed(|handed| {
        handed.level.as_ref().expect("handed").set(0.5);
        let mut events = EventList::with_capacity(1);
        events.push(upgraded_cc(0, 74, 64));
        handed.learn.as_mut().expect("handed").process(&mut events);
    });
    host.tick();
    let history = handed(|handed| handed.history.clone()).expect("handed");
    assert_eq!(history.len(), 1, "the edit is one undo step");
    let block: Json = serde_json::from_slice(&host.save()).expect("JSON");
    assert_eq!(
        block["extra"][SESSION_KEY]["mappings"][0]["target"], "gain",
        "the learned mapping is saved"
    );

    let block = with_zoom(&host.save(), 2.0);
    assert_eq!(host.load(&block), Ok(()));
    host.tick();
    assert_eq!(handed(|handed| handed.zoom.borrow().0), 2.0, "restored");
    host.expect_faults(0);
}

fn a_plugin_that_turned_nothing_on_reports_nothing_as_it_ticks<S: Shell>() {
    let mut host = S::create();
    written();
    for _ in 0..3 {
        host.tick();
    }
    assert_eq!(written(), Vec::<String>::new());
    host.expect_faults(0);
}

/// Turns learn on and drops its parts, which the engine keeps, so each
/// activation takes learn's audio side.
struct Learning {
    params: Gain,
}

impl Plugin for Learning {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..Probe::INFO
    };
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        Learning { params }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.params.clone())
    }
}

/// Leaves learn off.
struct Unlearned {
    params: Gain,
}

impl Plugin for Unlearned {
    const INFO: PluginInfo = Learning::INFO;
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, _: Parts) -> Self {
        Unlearned { params }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.params.clone())
    }
}

through_every_shell!(
    Learning:
    each_activation_takes_learn_s_audio_side_and_drops_the_last_off_the_audio_thread,
);

through_every_shell!(
    Unlearned:
    an_activation_takes_no_audio_side_of_learn_while_learn_is_off,
);

thread_local! {
    /// Learn's main-thread side of the last [`Released`] made, held weakly.
    static RELEASED_LEARN: RefCell<std::rc::Weak<RefCell<hapto_learn::Learn>>> =
        const { RefCell::new(std::rc::Weak::new()) };
}

/// A learn target that keeps a maker, as a target over a tree of
/// parameters made at run time would. Learn owns it, so a maker that kept
/// the parts alive would make a cycle.
struct Making {
    _maker: crate::Maker,
    _editor: crate::EditorParts,
}

impl hapto_learn::Target for Making {
    fn begin(&mut self) {}

    fn apply(&mut self, _: f64) {}

    fn end(&mut self) {}
}

/// Turns learn on, hands the test a weak link to it, and drops its parts.
struct Released(Gain);

impl Plugin for Released {
    const INFO: PluginInfo = Learning::INFO;
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        let target = Box::new(Making {
            _maker: parts.maker(),
            _editor: crate::EditorParts::of(&parts),
        });
        parts.learn().register("tree", target).expect("a free key");
        let learn = Driver::of(&parts).learn().expect("learn is on");
        RELEASED_LEARN.set(Rc::downgrade(&learn));
        Released(params)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.0.clone())
    }
}

through_every_shell!(
    Released:
    the_engine_keeps_the_parts_that_the_plugin_dropped_until_the_instance_ends,
);

fn the_engine_keeps_the_parts_that_the_plugin_dropped_until_the_instance_ends<S: Shell>() {
    let alive = || RELEASED_LEARN.with_borrow(|learn| learn.strong_count() > 0);
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.tick();
    assert!(alive(), "the engine keeps the parts");
    host.deactivate();
    drop(host);
    assert!(!alive(), "the instance's end frees them");
}

fn each_activation_takes_learn_s_audio_side_and_drops_the_last_off_the_audio_thread<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.holds_learn_audio(), None, "no processor yet");
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.holds_learn_audio(), Some(true));
    host.start();
    assert_eq!(host.play(1.0), [1.0; 8], "a block runs learn, then plays");
    // A rebuild takes a fresh one, and the last goes with its processor, on
    // this thread: dropped on the audio thread, it would panic.
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.holds_learn_audio(), Some(true));
    assert_eq!(host.play(1.0), [1.0; 8]);
    host.deactivate();
    assert_eq!(host.holds_learn_audio(), None);
    assert_eq!(seen(|seen| (seen.drops, seen.drops_marked)), (2, 0));
    host.expect_faults(0);
}

fn an_activation_takes_no_audio_side_of_learn_while_learn_is_off<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.holds_learn_audio(), Some(false));
    assert_eq!(host.play(1.0), [1.0; 8]);
    host.expect_faults(0);
}

/// A shell's test host whose plugin's editor a view opens.
#[cfg(any(feature = "vst3", hapto_au))]
trait Editing: Shell {
    /// Opens an editor as the shell's view opens one, through the engine,
    /// and returns its slot, which the view would hold.
    fn open_editor(&self) -> Rc<EditorSlot>;
}

/// Opens an editor of `engine`'s plugin as a view opens one, in a window
/// that the editor never touches.
#[cfg(any(feature = "vst3", hapto_au))]
fn opened<P: Plugin, H: HostLink>(engine: &Engine<P, H>) -> Rc<EditorSlot> {
    let main = engine.main().expect("this thread's");
    let slot = engine.editor(&main).expect("an editor");
    drop(main);
    let parent = ParentWindow::new(RawWindowHandle::Web(WebWindowHandle::new(1)));
    let opened = engine.open_editor(&slot, &parent, "busy");
    assert!(matches!(opened, Opened::Yes), "{opened:?}");
    slot
}

#[cfg(feature = "vst3")]
impl<P: Plugin> Editing for crate::vst3::TestHost<P> {
    fn open_editor(&self) -> Rc<EditorSlot> {
        opened(self.component().engine().expect("initialized"))
    }
}

#[cfg(hapto_au)]
impl<P: Plugin> Editing for crate::au::TestHost<P> {
    fn open_editor(&self) -> Rc<EditorSlot> {
        opened(self.engine())
    }
}

#[cfg(any(feature = "vst3", hapto_au))]
thread_local! {
    /// The calls of the editors of [`Shown`] on this thread.
    static SHOWN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Takes the calls of the editors of [`Shown`] since the last call.
#[cfg(any(feature = "vst3", hapto_au))]
fn shown() -> Vec<&'static str> {
    SHOWN.take()
}

/// An editor that records its open and its close, and writes the gain as a
/// user's at each tick, through the handle of the editor's parts.
#[cfg(any(feature = "vst3", hapto_au))]
struct Panel {
    ui: hapto_params::UiParams,
    gain: hapto_params::ParamId,
}

#[cfg(any(feature = "vst3", hapto_au))]
impl Editor for Panel {
    fn size(&self) -> Size {
        Size {
            width: 320,
            height: 200,
        }
    }

    fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        SHOWN.with_borrow_mut(|shown| shown.push("open"));
        Ok(())
    }

    fn close(&mut self) {
        SHOWN.with_borrow_mut(|shown| shown.push("close"));
    }

    fn set_size(&mut self, _size: Size) {}
    fn set_scale(&mut self, _scale: f64) {}

    fn tick(&mut self) {
        self.ui.write(self.gain, 5.0);
    }
}

/// A plugin with an editor, a [`Panel`].
#[cfg(any(feature = "vst3", hapto_au))]
struct Shown(Gain);

#[cfg(any(feature = "vst3", hapto_au))]
impl Plugin for Shown {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    type Processor = Adder;

    fn new(params: Gain, _: Parts) -> Self {
        Shown(params)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.0.clone())
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        Some(Box::new(Panel {
            ui: parts.ui().clone(),
            gain: self.0.gain.id(),
        }))
    }
}

#[cfg(any(feature = "vst3", hapto_au))]
through_every_shell!(
    Editing Shown:
    a_release_closes_each_editor_that_a_view_still_holds_open,
    an_editor_writes_through_its_parts_after_the_plugin_dropped_them,
);

#[cfg(any(feature = "vst3", hapto_au))]
fn a_release_closes_each_editor_that_a_view_still_holds_open<S: Editing>() {
    let host = S::create();
    let (first, second) = (host.open_editor(), host.open_editor());
    second.close();
    assert_eq!(shown(), ["open", "open", "close"]);
    drop(host);
    assert_eq!(
        shown(),
        ["close"],
        "the one still open, as the instance went"
    );
    assert!(
        first.is_released() && second.is_released(),
        "both slots marked"
    );
    drop((first, second));
    assert_eq!(
        shown(),
        Vec::<&str>::new(),
        "and none again as the views go"
    );
}

#[cfg(any(feature = "vst3", hapto_au))]
fn an_editor_writes_through_its_parts_after_the_plugin_dropped_them<S: Editing>() {
    let mut host = S::create();
    let _editor = host.open_editor();
    host.tick();
    assert_eq!(host.gain(), 0.5, "the editor's write, as a user's");
}

#[cfg(any(feature = "vst3", hapto_au))]
thread_local! {
    /// The history that an [`Undoable`] made, for its test to read.
    static UNDOABLE_HISTORY: RefCell<Option<History>> = const { RefCell::new(None) };
}

/// A plugin with undo on, whose editors write through the editor's parts.
#[cfg(any(feature = "vst3", hapto_au))]
struct Undoable {
    gain: Gain,
}

#[cfg(any(feature = "vst3", hapto_au))]
impl Plugin for Undoable {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    type Processor = Adder;

    fn new(gain: Gain, mut parts: Parts) -> Self {
        let history = parts.undo(Bound::default());
        UNDOABLE_HISTORY.with_borrow_mut(|kept| *kept = Some(history));
        Undoable { gain }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.gain.clone())
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        Some(Box::new(Panel {
            ui: parts.ui().clone(),
            gain: self.gain.gain.id(),
        }))
    }
}

#[cfg(any(feature = "vst3", hapto_au))]
through_every_shell!(
    Editing Undoable:
    two_editors_write_as_a_user_and_undo_records_one_step,
);

/// Each view's editor gets the editor's parts while another holds them, and
/// a write through them is a user's: the host is told of it, and undo
/// records it as one step.
#[cfg(any(feature = "vst3", hapto_au))]
fn two_editors_write_as_a_user_and_undo_records_one_step<S: Editing>() {
    let mut host = S::create();
    let (_first, _second) = (host.open_editor(), host.open_editor());
    let _ = host.heard();
    // The editors tick after the host is told, so it hears of their writes
    // at the next tick.
    host.tick();
    host.tick();
    assert_eq!(host.gain(), 0.5, "the editors' writes");
    assert!(host.heard().other > 0, "the host is told of the edit");
    let steps = UNDOABLE_HISTORY.with_borrow(|kept| kept.as_ref().map(History::len));
    assert_eq!(steps, Some(1), "one undo step");
}

/// Version 1 of its schema renamed `level` to `gain`.
struct Renamed(Gain);

impl Plugin for Renamed {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    const SCHEMA_VERSION: u64 = 1;
    type Processor = Adder;

    fn new(params: Gain, _: Parts) -> Self {
        Renamed(params)
    }

    fn migrate(
        from: u64,
        block: &mut Map<String, Json>,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        if from < 1 {
            let parameters = block
                .get_mut("parameters")
                .and_then(Json::as_object_mut)
                .ok_or("the parameters are not an object")?;
            if let Some(level) = parameters.remove("level") {
                parameters.entry("gain").or_insert(level);
            }
        }
        Ok(())
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        Adder(self.0.clone())
    }
}

through_every_shell!(
    Renamed:
    the_plugin_s_migration_upgrades_an_older_block,
);

fn the_plugin_s_migration_upgrades_an_older_block<S: Shell>() {
    let mut host = S::create();
    let older = br#"{"haptoStateVersion": 1, "parameters": {"level": 5}}"#;
    assert_eq!(host.load(older), Ok(()));
    assert_eq!(host.gain(), 0.5, "the renamed parameter took the value");
    let saved: Json = serde_json::from_slice(&host.save()).expect("JSON");
    assert_eq!(saved["pluginStateVersion"], 1, "saved at the new version");
    assert_eq!(saved["parameters"]["gain"], 5.0);
}
