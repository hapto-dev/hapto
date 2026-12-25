//! The component as a host drives it, through the test host in
//! `test_host.rs`.
//!
//! AudioToolbox calls an in-process component on the calling thread, so each
//! test's instance, its processor and its editor run on the test's thread,
//! and the test plugins keep what they see in a thread-local.

mod listeners;
mod midi;
mod params;
mod presets;
mod properties;
mod record;
mod render;
mod state;
mod view;

use std::cell::RefCell;
use std::error::Error;
use std::ffi::c_void;
use std::ptr::NonNull;

use hapto_params::{AudioParams, Declarer, Kind, Labels, ParamDecl, ParamId, Params, host_id};
use objc2_audio_toolbox::{
    AUParameterEventType, AudioComponentInstance, AudioUnitAddPropertyListener,
    AudioUnitConnection, AudioUnitParameterInfo, kAudioUnitErr_FailedInitialization,
    kAudioUnitErr_Initialized, kAudioUnitErr_InvalidElement, kAudioUnitErr_InvalidProperty,
    kAudioUnitErr_InvalidPropertyValue, kAudioUnitErr_InvalidScope,
    kAudioUnitErr_PropertyNotWritable, kAudioUnitErr_TooManyFramesToProcess,
    kAudioUnitErr_Uninitialized, kAudioUnitProperty_BypassEffect, kAudioUnitProperty_ElementCount,
    kAudioUnitProperty_LastRenderError, kAudioUnitProperty_MakeConnection,
    kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitProperty_SetRenderCallback,
    kAudioUnitProperty_StreamFormat,
};
use objc2_core_audio_types::{AudioStreamBasicDescription, kAudio_UnimplementedError};
use objc2_core_foundation::{CFRetained, CFString};

use super::buses::{Format, RenderCallback};
use super::data::AnyBitPattern;
use super::instance::{OK, PARAM_ERROR};
use super::midi::read_event_list;
use super::selectors::ParameterEvent;
use super::test_host::{GLOBAL, INPUT, OUTPUT, Output, Refused, TestHost, Told};
use crate::boundary::queue::Timed;
use crate::engine::SYSEX_BYTES;
use crate::layout::{AnyLayout, Width};
use crate::{
    AuCodes, Block, Category, Editor, EditorParts, ParentWindow, Parts, Plugin, PluginInfo,
    ProcessSetup, Processor, Size, Status, Tail,
};

const PARAMS: &[ParamDecl] = &[
    ParamDecl::new(
        "gain",
        "Gain",
        Kind::continuous(-24.0, 24.0, 0.1, None),
        0.0,
    )
    .with_unit("dB"),
    ParamDecl::new("mode", "Mode", Kind::Choice(MODES), 1.0),
];

/// The labels "A" to "C", from a function.
const MODES: Labels = Labels::from_fn(3, |index| char::from(b'A' + index as u8).to_string());

const GAIN: u32 = host_id("gain");
const MODE: u32 = host_id("mode");
const BYPASS: u32 = host_id("bypass");

/// The test plugins' parameters, declared from [`PARAMS`].
struct Table;

impl Params for Table {
    fn declare(p: &mut Declarer) -> Self {
        p.extend(PARAMS.iter().copied());
        Table
    }
}

/// [`Table`]'s parameters and a bypass of the plugin's own.
struct WithBypass;

impl Params for WithBypass {
    fn declare(p: &mut Declarer) -> Self {
        p.extend(PARAMS.iter().copied());
        p.extend([ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0).as_bypass()]);
        WithBypass
    }
}

/// What the test plugins saw on this thread, and what they return.
#[derive(Default)]
struct Seen {
    setups: Vec<ProcessSetup>,
    blocks: Vec<usize>,
    /// Each message the processor heard, at its frame.
    heard: Vec<(usize, String)>,
    /// The messages and the whole SysEx that the blocks lost.
    dropped: (u64, u64),
    resets: u32,
    /// How many editors the plugin made.
    editors_made: u32,
    /// The editor's calls, in order.
    editor: Vec<String>,
    /// The plugin's main-thread ticks.
    ticks: u32,
    /// Whether the next block panics.
    panic_in_process: bool,
    /// The latency that [`Effect`] returns, in frames.
    latency: u32,
    /// The tail that [`Effect`] returns, or none.
    tail: Option<Tail>,
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::default();
    /// What runs inside the next activation, as a host's other thread would
    /// call in while `Initialize` runs.
    static DURING_ACTIVATE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

fn seen<R>(f: impl FnOnce(&mut Seen) -> R) -> R {
    SEEN.with(|seen| f(&mut seen.borrow_mut()))
}

/// Runs `during` inside the next activation.
fn during_activate(during: impl FnOnce() + 'static) {
    DURING_ACTIVATE.with(|slot| *slot.borrow_mut() = Some(Box::new(during)));
}

/// An editor that records each of its calls.
struct Recorder;

impl Editor for Recorder {
    fn size(&self) -> Size {
        Size {
            width: 320,
            height: 200,
        }
    }

    fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        seen(|seen| seen.editor.push("open".to_owned()));
        Ok(())
    }

    fn close(&mut self) {
        seen(|seen| seen.editor.push("close".to_owned()));
    }

    fn set_size(&mut self, size: Size) {
        seen(|seen| {
            seen.editor
                .push(format!("size {}x{}", size.width, size.height));
        });
    }

    fn set_scale(&mut self, _scale: f64) {}
    fn tick(&mut self) {}
}

/// A processor that adds the gain to each sample, and records each block's
/// frames, the MIDI it hears, what the block lost, and its resets.
struct Player {
    params: AudioParams,
    gain: ParamId,
}

impl Player {
    /// Records the setup, and runs what [`during_activate`] left for the
    /// activation.
    fn new(parts: &Parts, setup: &ProcessSetup) -> Player {
        seen(|seen| seen.setups.push(*setup));
        if let Some(during) = DURING_ACTIVATE.with(|slot| slot.borrow_mut().take()) {
            during();
        }
        Player {
            params: parts.set().audio(),
            gain: parts.set().id("gain").expect("declared"),
        }
    }
}

impl Processor for Player {
    type Layout = AnyLayout;

    fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
        assert!(!seen(|seen| seen.panic_in_process), "a processor's bug");
        seen(|seen| {
            seen.blocks.push(block.audio.frames());
            seen.heard.extend(
                block
                    .midi
                    .iter()
                    .map(|(frame, message)| (frame, message.to_string())),
            );
            let dropped = block.midi.dropped();
            seen.dropped.0 += dropped.messages;
            seen.dropped.1 += dropped.sysex;
        });
        let add = self.params.value(self.gain);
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

/// An effect, with an editor, which returns the latency and tail that
/// [`Seen`] holds and counts its ticks.
struct Effect {
    parts: Parts,
}

impl Plugin for Effect {
    const INFO: PluginInfo = PluginInfo {
        name: "Effect",
        vendor: "Hapto",
        url: "https://hapto.example",
        email: "effect@hapto.example",
        description: "",
        version: "1.2.3",
        id: "dev.hapto.au.effect",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"efct",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO, Width::MONO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = Seen::default());
        Effect { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }

    fn latency(&self) -> u32 {
        seen(|seen| seen.latency)
    }

    fn tail(&self) -> Tail {
        seen(|seen| seen.tail).unwrap_or(Tail::None)
    }

    fn idle(&mut self) {
        seen(|seen| seen.ticks += 1);
    }

    fn editor(&mut self, _parts: &EditorParts) -> Option<Box<dyn Editor>> {
        seen(|seen| seen.editors_made += 1);
        Some(Box::new(Recorder))
    }
}

/// An instrument, with no editor.
struct Synth {
    parts: Parts,
}

impl Plugin for Synth {
    const INFO: PluginInfo = PluginInfo {
        name: "Synth",
        id: "dev.hapto.au.synth",
        au_codes: AuCodes {
            subtype: *b"synt",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        layouts: &[Width::STEREO_OUT],
        midi_input: true,
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = Seen::default());
        Synth { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// An effect that takes MIDI, with no bypass parameter.
struct MidiEffect {
    parts: Parts,
}

impl Plugin for MidiEffect {
    const INFO: PluginInfo = PluginInfo {
        name: "MIDI effect",
        id: "dev.hapto.au.midi-effect",
        au_codes: AuCodes {
            subtype: *b"mfct",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO],
        midi_input: true,
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = Seen::default());
        MidiEffect { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// An effect with a bypass parameter of its own.
struct Bypassable {
    parts: Parts,
}

impl Plugin for Bypassable {
    const INFO: PluginInfo = PluginInfo {
        name: "Bypassable",
        id: "dev.hapto.au.bypassable",
        au_codes: AuCodes {
            subtype: *b"bpss",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO],
        ..Effect::INFO
    };
    type Params = WithBypass;
    type Processor = Player;

    fn new(_: WithBypass, parts: Parts) -> Self {
        seen(|seen| *seen = Seen::default());
        Bypassable { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// An instrument with an input bus, as a vocoder has.
struct Sampler {
    parts: Parts,
}

impl Plugin for Sampler {
    const INFO: PluginInfo = PluginInfo {
        name: "Sampler",
        id: "dev.hapto.au.sampler",
        au_codes: AuCodes {
            subtype: *b"smpl",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO],
        ..Synth::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = Seen::default());
        Sampler { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// Every sample of `channels` channels of `frames` frames.
fn filled(channels: usize, frames: usize, sample: f32) -> Vec<Vec<f32>> {
    vec![vec![sample; frames]; channels]
}

// SAFETY: numbers, raw pointers, and newtypes of numbers.
unsafe impl AnyBitPattern for AudioUnitParameterInfo {}

#[test]
fn the_effect_plays_its_input_through_the_processor() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.set_parameter(GAIN, 1.5), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.render(64, 2), Ok(filled(2, 64, 1.75)));
    let setup = seen(|seen| seen.setups[0]);
    assert_eq!(
        (setup.sample_rate, setup.max_frames, setup.layout),
        (44_100.0, 1156, Width::STEREO)
    );
    assert_eq!(seen(|seen| seen.blocks.clone()), [64]);
}

#[test]
fn each_kind_of_plugin_is_a_component_of_its_own_type() {
    use super::type_code;

    assert_eq!(type_code::<Effect>(), *b"aufx", "an effect");
    assert_eq!(
        type_code::<MidiEffect>(),
        *b"aumf",
        "an effect that takes MIDI"
    );
    assert_eq!(type_code::<Synth>(), *b"aumu", "an instrument");
    assert_eq!(
        type_code::<Sampler>(),
        *b"aumu",
        "an instrument with inputs"
    );
}

#[test]
fn a_render_needs_an_initialized_instance_and_no_more_frames_than_the_maximum_per_slice() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(
        unit.render(64, 2),
        Err(Refused(kAudioUnitErr_Uninitialized))
    );
    assert_eq!(unit.set_max_frames(128), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(
        unit.render(129, 2),
        Err(Refused(kAudioUnitErr_TooManyFramesToProcess))
    );
    assert_eq!(
        unit.set_max_frames(256),
        Err(Refused(kAudioUnitErr_Initialized))
    );
    assert!(unit.render(128, 2).is_ok());
}

#[test]
fn the_most_frames_per_slice_a_host_may_set_is_hapto_s_limit() {
    let unit = TestHost::<Effect>::new();
    let invalid = Err(Refused(kAudioUnitErr_InvalidPropertyValue));
    assert_eq!(unit.set_max_frames(65_537), invalid);
    assert_eq!(unit.set_max_frames(0), invalid);
    let frames = kAudioUnitProperty_MaximumFramesPerSlice;
    assert_eq!(unit.get::<u32>(frames, GLOBAL, 0), Ok(1156), "unchanged");
    assert_eq!(unit.set_max_frames(65_536), Ok(()));
    assert_eq!(unit.get::<u32>(frames, GLOBAL, 0), Ok(65_536));
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert!(unit.render(65_536, 2).is_ok());
}

#[test]
fn a_format_changes_only_while_uninitialized() {
    let unit = TestHost::<Effect>::new();
    let format = kAudioUnitProperty_StreamFormat;
    let mono = Format {
        channels: 1,
        rate: 48_000.0,
    };
    let stereo = Format {
        channels: 2,
        ..mono
    };
    assert_eq!(unit.set(format, INPUT, 0, &mono.description()), Ok(()));
    assert_eq!(unit.set(format, OUTPUT, 0, &mono.description()), Ok(()));
    assert_eq!(unit.info(format, OUTPUT, 0), Ok((40, true)));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.info(format, OUTPUT, 0), Ok((40, false)));
    assert_eq!(
        unit.set(format, OUTPUT, 0, &stereo.description()),
        Err(Refused(kAudioUnitErr_PropertyNotWritable))
    );
    assert_eq!(
        unit.set(format, OUTPUT, 0, &mono.description()),
        Ok(()),
        "the same"
    );
    let read: AudioStreamBasicDescription = unit.get(format, OUTPUT, 0).expect("a format");
    assert_eq!(Format::of(&read), Some(mono));
    let setup = seen(|seen| seen.setups[0]);
    assert_eq!((setup.sample_rate, setup.layout), (48_000.0, Width::MONO));
}

#[test]
fn properties_check_their_scope_and_element() {
    let effect = TestHost::<Effect>::new();
    let synth = TestHost::<Synth>::new();
    let format = kAudioUnitProperty_StreamFormat;
    assert!(effect.info(format, INPUT, 0).is_ok());
    assert_eq!(
        effect.info(format, INPUT, 1),
        Err(Refused(kAudioUnitErr_InvalidElement))
    );
    assert_eq!(
        effect.info(format, 7, 0),
        Err(Refused(kAudioUnitErr_InvalidScope))
    );
    assert_eq!(
        synth.info(format, INPUT, 0),
        Err(Refused(kAudioUnitErr_InvalidElement))
    );
    assert_eq!(
        effect.info(9_999, GLOBAL, 0),
        Err(Refused(kAudioUnitErr_InvalidProperty))
    );
    let count = kAudioUnitProperty_ElementCount;
    assert_eq!(effect.get::<u32>(count, INPUT, 0), Ok(1));
    assert_eq!(synth.get::<u32>(count, INPUT, 0), Ok(0));
    assert_eq!(synth.get::<u32>(count, OUTPUT, 0), Ok(1));
}

/// Returns the text of a string that the component handed to the host,
/// which the host releases.
fn text_of(string: *const CFString) -> String {
    let string = NonNull::new(string.cast_mut()).expect("a string");
    // SAFETY: the component's string, which the caller owns.
    unsafe { CFRetained::from_raw(string) }.to_string()
}

/// Calls the component's own SysEx selector, as AudioToolbox calls it where
/// it does not hand a SysEx over as an event list.
fn sysex_selector<P: Plugin>(unit: &TestHost<P>, bytes: &[u8]) -> i32 {
    let length = u32::try_from(bytes.len()).expect("short");
    // SAFETY: an open instance, and the message's bytes.
    unsafe { super::midi::sysex(unit.instance(), bytes.as_ptr(), length) }
}

/// The SysEx that asks a device who it is.
const IDENTITY: [u8; 6] = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];

/// Returns a SysEx of `data` data bytes, each 1.
fn long_sysex(data: usize) -> Vec<u8> {
    let mut bytes = vec![0x01; data + 2];
    (bytes[0], bytes[data + 1]) = (0xF0, 0xF7);
    bytes
}

/// The note on that `unit.midi([0x90, 60, 100], ..)` makes, as the
/// processor prints it. Its velocity of 100 is upgraded to 16 bits.
const NOTE: &str = "note on C4, velocity 0.786, channel 1, group 1, note 0";

/// A note on of middle C at a velocity of 100.
const NOTE_ON: [u8; 3] = [0x90, 60, 100];

#[test]
fn midi_reaches_the_processor_as_midi_2_at_its_frame() {
    let unit = TestHost::<Synth>::new();
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi(NOTE_ON, 10), Ok(()));
    assert_eq!(unit.sysex(&IDENTITY), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    // The SysEx was handed over after the note, at the block's start.
    let heard = seen(|seen| seen.heard.clone());
    assert_eq!(
        heard,
        [
            (0, "SysEx of 4 bytes: 7E 7F 06 01, group 1".to_owned()),
            (10, NOTE.to_owned()),
        ]
    );
}

#[test]
fn a_sysex_from_audiotoolbox_past_the_limit_is_dropped_whole_and_counted() {
    let unit = TestHost::<Synth>::new();
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.sysex(&long_sysex(SYSEX_BYTES)), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    let heard = seen(|seen| std::mem::take(&mut seen.heard));
    assert!(
        heard.len() == 1
            && heard[0]
                .1
                .starts_with(&format!("SysEx of {SYSEX_BYTES} bytes")),
        "the longest SysEx arrives whole: {heard:?}"
    );

    assert_eq!(unit.sysex(&long_sysex(SYSEX_BYTES + 1)), Ok(()));
    assert_eq!(unit.midi(NOTE_ON, 0), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        seen(|seen| seen.heard.clone()),
        [(0, NOTE.to_owned())],
        "the note behind it"
    );
    assert_eq!(seen(|seen| seen.dropped), (0, 1), "one whole SysEx");
}

#[test]
fn the_sysex_selector_refuses_a_sysex_before_initialize_and_drops_and_counts_one_past_the_limit() {
    let unit = TestHost::<Synth>::new();
    assert_eq!(
        sysex_selector(&unit, &IDENTITY),
        kAudioUnitErr_Uninitialized
    );
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(sysex_selector(&unit, &long_sysex(SYSEX_BYTES + 1)), OK);
    assert_eq!(sysex_selector(&unit, &IDENTITY), OK);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        seen(|seen| seen.heard.clone()),
        [(0, "SysEx of 4 bytes: 7E 7F 06 01, group 1".to_owned())],
        "the SysEx behind it"
    );
    assert_eq!(
        seen(|seen| seen.dropped),
        (0, 1),
        "one whole SysEx, as the event list's path counts it"
    );
}

#[test]
fn the_midi_event_selector_queues_a_message_at_its_frame_and_refuses_a_byte_that_starts_none() {
    let unit = TestHost::<Synth>::new();
    let instance = unit.instance();
    let midi_event = super::midi::midi_event::<Synth>;
    // A message before `Initialize` is taken too, as Apple's base classes
    // take it.
    assert_eq!(midi_event(instance, 0x90, 60, 100, 10), OK);
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(
        midi_event(instance, 0x3C, 60, 0, 0),
        PARAM_ERROR,
        "a data byte"
    );
    assert_eq!(
        midi_event(instance, 0xF0, 0, 0, 0),
        PARAM_ERROR,
        "a SysEx's start"
    );
    assert_eq!(
        midi_event(instance, 0xF4, 0, 0, 0),
        PARAM_ERROR,
        "an undefined status"
    );
    // Each argument's low byte is its byte, and a data byte's top bit is
    // cleared.
    assert_eq!(midi_event(instance, 0x180, 0x1BC, 0x40, 20), OK);
    assert!(unit.render(64, 2).is_ok());
    let heard = seen(|seen| seen.heard.clone());
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert_eq!(heard[0], (10, NOTE.to_owned()));
    assert!(
        heard[1].0 == 20 && heard[1].1.starts_with("note off C4,"),
        "{heard:?}"
    );
}

#[test]
fn an_instance_initialized_again_renders_and_hears_no_midi_from_before() {
    let unit = TestHost::<Synth>::new();
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi(NOTE_ON, 5), Ok(()));
    assert_eq!(unit.uninitialize(), Ok(()));
    assert_eq!(
        unit.render(64, 2),
        Err(Refused(kAudioUnitErr_Uninitialized))
    );
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi(NOTE_ON, 10), Ok(()));
    assert_eq!(unit.render(64, 2), Ok(filled(2, 64, 0.0)));
    assert_eq!(seen(|seen| seen.heard.clone()), [(10, NOTE.to_owned())]);
    assert_eq!(seen(|seen| seen.setups.len()), 2, "a processor for each");
}

/// Returns a MIDI event list as a host lays one out, packed to four bytes.
/// It holds its protocol and its packet count, then each packet's 64-bit
/// time stamp, word count and words.
fn event_list(packets: &[(u64, &[u32])]) -> Vec<u32> {
    let mut words = vec![2, u32::try_from(packets.len()).expect("few")];
    for &(stamp, packet) in packets {
        let [low, high] = [stamp as u32, (stamp >> 32) as u32];
        words.extend([low, high, u32::try_from(packet.len()).expect("short")]);
        words.extend_from_slice(packet);
    }
    words
}

#[test]
fn an_event_list_is_read_by_its_counts_and_a_message_its_packet_cuts_short_is_dropped() {
    let (note_on, note_off) = (0x2090_3C64, 0x2080_3C40);
    let note_on_2 = [0x4090_3C00, 0xC800_0000];
    // The first packet ends at an odd word, so the second's time stamp is
    // read from an address that is not a multiple of eight.
    let list = event_list(&[
        (5, &[note_on, note_on_2[0], note_on_2[1], note_off]),
        ((1 << 32) + 3, &[note_off, note_on_2[0]]),
    ]);
    let mut read = Vec::new();
    // SAFETY: a whole event list.
    unsafe { read_event_list(list.as_ptr().cast(), 10, |packet| read.push(packet)) };
    let at = |offset, words| Timed { offset, words };
    assert_eq!(
        read,
        [
            at(15, [note_on, 0, 0, 0]),
            at(15, [note_on_2[0], note_on_2[1], 0, 0]),
            at(15, [note_off, 0, 0, 0]),
            at(u32::MAX, [note_off, 0, 0, 0]),
        ],
        "a time stamp past 32 bits is as late as a frame can be"
    );
}

#[test]
fn an_effect_offers_no_midi_selectors() {
    let unit = TestHost::<Effect>::new();
    // AudioToolbox returns this for a selector that the lookup does not have.
    let unimplemented = Err(Refused(kAudio_UnimplementedError));
    assert_eq!(unit.midi(NOTE_ON, 0), unimplemented);
    assert_eq!(unit.sysex(&[0xF0, 0xF7]), unimplemented);
}

#[test]
fn a_main_thread_selector_on_another_thread_is_refused_and_counted_as_a_fault() {
    let unit = TestHost::<Effect>::new();
    let handle = unit.handle();
    let status = std::thread::scope(|scope| scope.spawn(move || handle.initialize()).join())
        .expect("the other thread");
    assert_eq!(status, Err(Refused(kAudioUnitErr_FailedInitialization)));
    unit.expect_faults(1);
    assert_eq!(unit.faults(), 1);
    assert_eq!(unit.initialize(), Ok(()), "on the thread that opened it");
}

#[test]
fn the_instance_s_timer_ticks_the_plugin_on_the_run_loop_of_the_thread_that_opened_it() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(seen(|seen| seen.ticks), 0, "no tick until the loop runs");
    assert!(
        unit.pump_until(|| seen(|seen| seen.ticks) >= 3),
        "three ticks"
    );
}

#[test]
fn a_bypass_with_no_parameter_passes_the_input_through_drops_midi_and_ends_with_a_reset() {
    let unit = TestHost::<MidiEffect>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.render(16, 2), Ok(filled(2, 16, 1.25)), "playing");

    let bypass = kAudioUnitProperty_BypassEffect;
    assert_eq!(unit.set(bypass, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!(unit.get::<u32>(bypass, GLOBAL, 0), Ok(1));
    assert_eq!(unit.midi(NOTE_ON, 0), Ok(()));
    assert_eq!(unit.render(16, 2), Ok(filled(2, 16, 0.25)), "the input");

    assert_eq!(unit.set(bypass, GLOBAL, 0, &0_u32), Ok(()));
    assert_eq!(seen(|seen| seen.resets), 0, "not until a block");
    assert_eq!(unit.render(16, 2), Ok(filled(2, 16, 1.25)));
    assert_eq!(seen(|seen| seen.resets), 1, "once, before the block");
    assert_eq!(
        seen(|seen| (seen.blocks.clone(), seen.heard.clone())),
        (vec![16, 16], vec![]),
        "the plugin heard nothing of the bypassed block"
    );
}

#[test]
fn a_bypass_parameter_and_the_bypass_property_follow_each_other() {
    let unit = TestHost::<Bypassable>::new();
    let bypass = kAudioUnitProperty_BypassEffect;
    assert_eq!(unit.get::<u32>(bypass, GLOBAL, 0), Ok(0));
    assert_eq!(unit.set(bypass, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!(unit.parameter(BYPASS), Ok(1.0));
    assert_eq!(
        unit.told(),
        [Told::Value(BYPASS)],
        "the host's own controls of the parameter follow it"
    );
    assert_eq!(unit.set_parameter(BYPASS, 0.0), Ok(()));
    assert_eq!(unit.get::<u32>(bypass, GLOBAL, 0), Ok(0));
    assert_eq!(unit.set(bypass, GLOBAL, 0, &0_u32), Ok(()), "already off");
    assert_eq!(unit.told(), [], "no change");
}

/// An event that sets parameter `id` to `value` at once.
fn immediate(id: u32, value: f32) -> ParameterEvent {
    ParameterEvent {
        scope: GLOBAL,
        element: 0,
        parameter: id,
        event_type: AUParameterEventType::ParameterEvent_Immediate.0,
        values: [0, value.to_bits(), 0, 0],
    }
}

/// An event that ramps parameter `id` from `start` to `end` over 64 frames.
fn ramp(id: u32, start: f32, end: f32) -> ParameterEvent {
    ParameterEvent {
        event_type: AUParameterEventType::ParameterEvent_Ramped.0,
        values: [0, 64, start.to_bits(), end.to_bits()],
        ..immediate(id, 0.0)
    }
}

#[test]
fn scheduled_parameter_events_land_at_once_and_a_ramp_at_its_end() {
    let unit = TestHost::<Effect>::new();
    let events = [
        immediate(GAIN, 3.0),
        immediate(9_999, 1.0),
        ramp(MODE, 0.0, 2.0),
    ];
    assert_eq!(unit.schedule(&events), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(3.0));
    assert_eq!(
        unit.parameter(MODE),
        Ok(2.0),
        "after an event that names no parameter"
    );
    assert_eq!(unit.schedule(&[ramp(GAIN, -6.0, 6.0)]), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(6.0));
}

/// A connection to `from`'s output 0.
fn connection(from: AudioComponentInstance) -> AudioUnitConnection {
    AudioUnitConnection {
        sourceAudioUnit: from,
        sourceOutputNumber: 0,
        destInputNumber: 0,
    }
}

/// Mono at 48 kHz.
const MONO_48K: Format = Format {
    channels: 1,
    rate: 48_000.0,
};

/// Returns an effect whose output is mono at 48 kHz, fed with 0.25 and
/// adding 1.
fn mono_source() -> TestHost<Effect> {
    let source = TestHost::<Effect>::new();
    assert_eq!(source.set_buses(1, 48_000.0), Ok(()));
    assert_eq!(source.feed(), Ok(()));
    assert_eq!(source.set_parameter(GAIN, 1.0), Ok(()));
    source
}

#[test]
fn a_unit_takes_its_input_from_another_unit_s_output_but_not_from_its_own() {
    let source = mono_source();
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.set_parameter(GAIN, 2.0), Ok(()));
    let property = kAudioUnitProperty_MakeConnection;
    assert_eq!(
        unit.set(property, INPUT, 0, &connection(unit.unit())),
        Err(Refused(kAudioUnitErr_InvalidPropertyValue)),
        "it would pull its input from itself"
    );
    assert_eq!(
        unit.set(property, INPUT, 0, &connection(source.unit())),
        Ok(())
    );
    let input: AudioStreamBasicDescription = unit
        .get(kAudioUnitProperty_StreamFormat, INPUT, 0)
        .expect("a format");
    assert_eq!(
        Format::of(&input),
        Some(MONO_48K),
        "the source's output format"
    );
    let output = MONO_48K.description();
    assert_eq!(
        unit.set(kAudioUnitProperty_StreamFormat, OUTPUT, 0, &output),
        Ok(())
    );
    assert_eq!(source.initialize(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.render(32, 1), Ok(filled(1, 32, 3.25)));
}

/// Renders 32 frames of two channels into buffers whose data pointers are
/// null, so the component renders into buffers of its own, and returns the
/// status, the flags after the render, and what the buffers hold.
fn render_into_its_own<P: Plugin>(
    unit: &TestHost<P>,
    flags: u32,
) -> (Result<(), Refused>, u32, Vec<Vec<f32>>) {
    let mut output = Output::new(2, 32);
    let list = output.list(32);
    for buffer in output.buffers() {
        buffer.mData = std::ptr::null_mut();
    }
    let mut flags = flags;
    // SAFETY: the list holds two buffers with no data, which the component
    // points at its own.
    let rendered = unsafe { unit.handle().render_list(&mut flags, 32, list) };
    let channels = output
        .buffers()
        .iter()
        .map(|buffer| {
            assert_eq!(buffer.mDataByteSize, 32 * 4);
            let data = buffer.mData.cast::<f32>();
            assert!(!data.is_null(), "the component's own buffer");
            // SAFETY: the component's buffer, which holds the 32 frames it
            // rendered until the next render.
            unsafe { std::slice::from_raw_parts(data, 32) }.to_vec()
        })
        .collect();
    (rendered, flags, channels)
}

#[test]
fn a_render_into_buffers_with_no_data_fills_the_component_s_own() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    let (rendered, _, channels) = render_into_its_own(&unit, 0);
    assert_eq!((rendered, channels), (Ok(()), filled(2, 32, 1.25)));
}

#[test]
fn the_first_render_error_waits_until_the_host_reads_it() {
    let unit = TestHost::<Effect>::new();
    let error = kAudioUnitProperty_LastRenderError;
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.get::<i32>(error, GLOBAL, 0), Ok(OK));
    assert_eq!(
        unit.render(2_000, 2),
        Err(Refused(kAudioUnitErr_TooManyFramesToProcess))
    );
    assert_eq!(
        unit.render(32, 3),
        Err(Refused(PARAM_ERROR)),
        "a channel too many"
    );
    assert!(unit.render(32, 2).is_ok());
    assert_eq!(
        unit.get::<i32>(error, GLOBAL, 0),
        Ok(kAudioUnitErr_TooManyFramesToProcess),
        "the first"
    );
    assert_eq!(unit.get::<i32>(error, GLOBAL, 0), Ok(OK), "once read");
}

#[test]
fn an_instrument_with_an_input_bus_renders_silent_input_while_nothing_feeds_it() {
    let unit = TestHost::<Sampler>::new();
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.render(32, 2), Ok(filled(2, 32, 1.0)));
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.render(32, 2), Ok(filled(2, 32, 1.25)));
    let none = RenderCallback {
        proc_: None,
        data: std::ptr::null_mut(),
    };
    assert_eq!(
        unit.set(kAudioUnitProperty_SetRenderCallback, INPUT, 0, &none),
        Ok(())
    );
    assert_eq!(
        unit.render(32, 2),
        Ok(filled(2, 32, 1.0)),
        "silence, not what the callback left"
    );
}

/// Records each property listener's call in the list that its data names,
/// with the property, scope and element it was for.
unsafe extern "C-unwind" fn heard_change(
    data: NonNull<c_void>,
    _unit: AudioComponentInstance,
    id: u32,
    scope: u32,
    element: u32,
) {
    // SAFETY: the test's own list, which outlives the instance.
    unsafe { data.cast::<RefCell<Vec<(u32, u32, u32)>>>().as_ref() }
        .borrow_mut()
        .push((id, scope, element));
}

/// Adds [`heard_change`] as a listener of `property`, with `changes` as its
/// list.
fn listen<P: Plugin>(unit: &TestHost<P>, property: u32, changes: &RefCell<Vec<(u32, u32, u32)>>) {
    let data = NonNull::from(changes).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and a list that outlives it.
    let status =
        unsafe { AudioUnitAddPropertyListener(unit.unit(), property, Some(heard_change), data) };
    assert_eq!(status, OK);
}
