//! In each format, the dev host changes the audio as a host does: stopped,
//! deactivated, set up again and activated, the plugin builds a processor
//! for the new rate and maximum; and blocks of no frames and of one past the
//! maximum play with no fault. MIDI goes through the plugin and back out in
//! each format, and the log counts what VST3 has no event for.

use std::cell::RefCell;

use hapto_host::layout::{AnyLayout, Width};
use hapto_host::standalone::StandaloneBlock;
use hapto_host::{
    AuCodes, Block, Category, Event, EventList, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    Status,
};
use hapto_params::{Declarer, Kind, ParamDecl, Params, host_id};
use hapto_ump::{ChannelMessage, ChannelVoice, Midi1Message, Midi1Voice, SysEx7, Upgrade};

use super::host;
use crate::block::Render;
use crate::dev_host::DevMidi;
use crate::dev_host::format::Format;
use crate::dev_host::midi::MidiLog;

thread_local! {
    /// Each activation's sample rate and most frames, on the thread that
    /// activates.
    static ACTIVATIONS: RefCell<Vec<(f64, usize)>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone)]
struct NoParams;

impl Params for NoParams {
    fn declare(_: &mut Declarer) -> Self {
        NoParams
    }
}

/// Plays its input through.
struct Through;

impl Processor for Through {
    type Layout = AnyLayout;

    fn process(&mut self, _block: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }
}

/// A plugin that records each activation.
struct Probe;

impl Plugin for Probe {
    const INFO: PluginInfo = PluginInfo {
        name: "Probe",
        vendor: "Test",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.test.probe",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"prob",
            manufacturer: *b"Test",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = NoParams;
    type Processor = Through;

    fn new(_params: NoParams, _parts: Parts) -> Self {
        Probe
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Through {
        ACTIVATIONS.with_borrow_mut(|a| a.push((setup.sample_rate, setup.max_frames)));
        Through
    }
}

/// A parameter of each kind.
const KNOBS: &[ParamDecl] = &[
    ParamDecl::new(
        "gain",
        "Gain",
        Kind::continuous(-24.0, 24.0, 0.1, None),
        0.0,
    )
    .with_unit("dB"),
    ParamDecl::new("mode", "Mode", Kind::Choice(&["A", "B", "C"]), 0.0),
    ParamDecl::new("on", "On", Kind::Bool, 1.0),
    ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0).as_bypass(),
];

#[derive(Clone)]
struct Table;

impl Params for Table {
    fn declare(p: &mut Declarer) -> Self {
        p.extend(KNOBS.iter().copied());
        Table
    }
}

/// A plugin with a parameter of each kind.
struct Knobs;

impl Plugin for Knobs {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Through;

    fn new(_params: Table, _parts: Parts) -> Self {
        Knobs
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// Plays one stereo block of `frames` frames through `render`.
fn play(render: &mut dyn Render, frames: usize) {
    play_midi(render, frames, &[]);
}

/// Plays `midi` through `render` in one stereo block of `frames` frames,
/// and returns what the plugin sent.
fn play_midi(render: &mut dyn Render, frames: usize, midi: &[Event]) -> Vec<Event> {
    let input = vec![0.5_f32; frames];
    let (mut left, mut right) = (vec![0.0_f32; frames], vec![0.0_f32; frames]);
    let outputs = &mut [&mut left[..], &mut right[..]];
    let mut sent = Vec::new();
    render.render(
        StandaloneBlock::new(&[&input, &input], outputs).with_midi(frames, midi),
        &mut |events| sent.extend_from_slice(events),
    );
    sent
}

#[test]
fn a_change_of_rate_and_maximum_reactivates_the_plugin_in_each_format() {
    for format in Format::ALL {
        ACTIVATIONS.with_borrow_mut(Vec::clear);
        let hosted = host::<Probe>(format);
        let mut render = hosted
            .start(48_000.0, 512, Width::STEREO, &no_midi())
            .expect("started");
        play(&mut *render, 512);
        // As the dev host changes a setting: the device's blocks end, then
        // the plugin stops.
        drop(render);
        hosted.stop();
        let mut render = hosted
            .start(96_000.0, 256, Width::STEREO, &no_midi())
            .expect("started again");
        play(&mut *render, 256);
        drop(render);
        let activations = ACTIVATIONS.with_borrow(Clone::clone);
        assert_eq!(
            activations,
            [(48_000.0, 512), (96_000.0, 256)],
            "{format:?}"
        );
        assert_eq!(hosted.faults(), 0, "{format:?}");
    }
}

#[test]
fn each_format_lists_the_parameters_by_kind_with_hapto_s_host_ids() {
    for format in Format::ALL {
        let hosted = host::<Knobs>(format);
        let params = hosted.params();
        let kinds: Vec<&str> = params.iter().map(|p| p.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "continuous, dB",
                "choice of 3",
                "off or on",
                "the host's bypass"
            ],
            "{format:?}"
        );
        let steps: Vec<u32> = params.iter().map(|p| p.steps).collect();
        assert_eq!(steps, [0, 2, 1, 1], "{format:?}: values but one");
        for (param, decl) in params.iter().zip(KNOBS) {
            assert_eq!(param.host_id, host_id(decl.key), "{format:?}");
        }
    }
    let cabi = host::<Knobs>(Format::Cabi);
    assert_eq!(cabi.params()[0].handle, "gain", "the C interface's key");
    let vst3 = host::<Knobs>(Format::Vst3);
    let id = host_id("gain");
    assert_eq!(vst3.params()[0].handle, format!("id {id:#010x}"));
}

#[test]
fn a_control_moved_while_processing_is_stopped_lands_in_each_format() {
    for format in Format::ALL {
        let hosted = host::<Knobs>(format);
        drop(
            hosted
                .start(48_000.0, 64, Width::STEREO, &no_midi())
                .expect("started"),
        );
        hosted.stop();
        // No block runs to carry the change, as a host's own control sends
        // one while it processes.
        hosted.set(0, 0.25);
        assert_eq!(hosted.value(0).0, 0.25, "{format:?}");
        assert_eq!(hosted.faults(), 0, "{format:?}");
    }
}

#[test]
fn a_block_that_is_not_a_saved_one_is_refused_in_each_format() {
    for format in Format::ALL {
        let hosted = host::<Knobs>(format);
        let refused = hosted.load(b"not a block").expect_err("refused");
        assert!(
            format!("{refused:#}").contains("answered"),
            "{format:?}: {refused:#}"
        );
        let saved = hosted.save().expect("saved");
        assert!(hosted.load(&saved).is_ok(), "{format:?}");
        assert_eq!(hosted.faults(), 0, "{format:?}");
    }
}

#[test]
fn a_plugin_stopped_twice_starts_again_with_no_fault_in_each_format() {
    for format in Format::ALL {
        let hosted = host::<Probe>(format);
        drop(
            hosted
                .start(48_000.0, 64, Width::STEREO, &no_midi())
                .expect("started"),
        );
        // Stopped by the author, then reactivated, which stops it first.
        hosted.stop();
        hosted.stop();
        let mut render = hosted
            .start(48_000.0, 64, Width::STEREO, &no_midi())
            .expect("started again");
        play(&mut *render, 64);
        drop(render);
        assert_eq!(hosted.faults(), 0, "{format:?}");
    }
}

#[test]
fn awkward_blocks_play_with_no_fault_in_each_format() {
    for format in Format::ALL {
        let hosted = host::<Probe>(format);
        let mut render = hosted
            .start(48_000.0, 64, Width::STEREO, &no_midi())
            .expect("started");
        for frames in [1, 0, 64, 65, 3, 0] {
            play(&mut *render, frames);
        }
        drop(render);
        assert_eq!(hosted.faults(), 0, "{format:?}");
    }
}

/// The MIDI log of a dev host that opens no device.
fn no_midi() -> MidiLog {
    MidiLog::new()
}

/// A processor that sends each message back out at its frame.
struct Forwarding;

impl Processor for Forwarding {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi {
            midi_out.send(frame, message);
        }
        Status::Continue
    }
}

/// A plugin that takes MIDI and sends it back out.
struct Thru;

impl Plugin for Thru {
    const INFO: PluginInfo = PluginInfo {
        name: "Thru",
        id: "dev.test.thru",
        midi_input: true,
        midi_output: true,
        ..Probe::INFO
    };
    type Params = NoParams;
    type Processor = Forwarding;

    fn new(_params: NoParams, _parts: Parts) -> Self {
        Thru
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Forwarding {
        Forwarding
    }
}

/// Returns the channel, key and velocity of a note-on in either protocol,
/// with a MIDI 2.0 velocity narrowed to MIDI 1.0's 7 bits.
fn note_on(event: &Event) -> Option<(u8, u8, u16)> {
    if let Some(Midi1Voice {
        channel,
        message: Midi1Message::NoteOn { note, velocity },
        ..
    }) = Midi1Voice::decode(event.words)
    {
        return Some((channel, note, u16::from(velocity)));
    }
    let voice = ChannelVoice::decode(event.words)?;
    match voice.message {
        ChannelMessage::NoteOn { note, velocity, .. } => Some((voice.channel, note, velocity >> 9)),
        _ => None,
    }
}

/// Returns the channel, controller and 7-bit value of a control change in
/// either protocol.
fn control_change(event: &Event) -> Option<(u8, u8, u32)> {
    if let Some(Midi1Voice {
        channel,
        message: Midi1Message::ControlChange { controller, value },
        ..
    }) = Midi1Voice::decode(event.words)
    {
        return Some((channel, controller, u32::from(value)));
    }
    let voice = ChannelVoice::decode(event.words)?;
    match voice.message {
        ChannelMessage::ControlChange { controller, value } => {
            Some((voice.channel, controller, value >> 25))
        }
        _ => None,
    }
}

/// Returns the packets that `messages`, each a channel's controller and a
/// 7-bit value, make on group 1.
fn controllers(messages: &[(u8, u8, u8)]) -> Vec<Event> {
    messages
        .iter()
        .map(|&(channel, controller, value)| {
            let message = Midi1Message::ControlChange { controller, value };
            Midi1Voice {
                group: 0,
                channel,
                message,
            }
            .event(0)
        })
        .collect()
}

#[test]
fn a_note_goes_through_the_plugin_and_back_out_on_its_channel_at_its_frame_in_each_format() {
    let note = Midi1Voice {
        group: 0,
        channel: 3,
        message: Midi1Message::NoteOn {
            note: 60,
            velocity: 100,
        },
    }
    .event(5);
    for format in Format::ALL {
        let hosted = host::<Thru>(format);
        let mut render = hosted
            .start(48_000.0, 64, Width::STEREO, &no_midi())
            .expect("started");
        let sent = play_midi(&mut *render, 64, &[note]);
        let [back] = sent[..] else {
            panic!("{format:?}: one message back, not {sent:?}");
        };
        assert_eq!(back.offset, 5, "{format:?}");
        assert_eq!(note_on(&back), Some((3, 60, 100)), "{format:?}: {back:?}");
    }
}

#[test]
fn a_controller_goes_through_the_plugin_and_back_out_on_its_channel_in_each_format() {
    let controller = Midi1Voice {
        group: 0,
        channel: 2,
        message: Midi1Message::ControlChange {
            controller: 7,
            value: 100,
        },
    }
    .event(9);
    for format in Format::ALL {
        let hosted = host::<Thru>(format);
        let mut render = hosted
            .start(48_000.0, 64, Width::STEREO, &no_midi())
            .expect("started");
        let sent = play_midi(&mut *render, 64, &[controller]);
        let [back] = sent[..] else {
            panic!("{format:?}: one message back, not {sent:?}");
        };
        assert_eq!(back.offset, 9, "{format:?}");
        assert_eq!(
            control_change(&back),
            Some((2, 7, 100)),
            "{format:?}: {back:?}"
        );
    }
}

#[test]
fn an_rpn_that_a_device_sent_reaches_the_plugin_in_each_format() {
    // The device layer upgrades a device's RPN 0 to one registered
    // controller, as it upgrades all MIDI 1.0.
    let mut upgraded = EventList::with_capacity(8);
    Upgrade::new().block(
        &controllers(&[(0, 101, 0), (0, 100, 0), (0, 6, 12), (0, 38, 0)]),
        &mut upgraded,
    );
    for format in Format::ALL {
        let hosted = host::<Thru>(format);
        let mut midi = DevMidi::none();
        let mut render = midi
            .render(&*hosted, 48_000.0, 64, Width::STEREO)
            .expect("started");
        let sent = play_midi(&mut *render, 64, upgraded.as_slice());
        // VST3 sends the plugin's registered controller out as the four
        // controllers that carry it.
        let reached = sent
            .iter()
            .any(|event| match ChannelVoice::decode(event.words) {
                Some(voice) => matches!(
                    voice.message,
                    ChannelMessage::RegisteredController {
                        bank: 0,
                        index: 0,
                        ..
                    }
                ),
                None => control_change(event).is_some_and(|(_, number, _)| number == 101),
            });
        assert!(reached, "{format:?}: {sent:?}");
        let (_, lines) = midi.tick(std::time::Instant::now(), 100);
        assert!(lines.is_empty(), "{format:?}: nothing dropped: {lines:?}");
    }
}

#[test]
fn a_sysex_message_goes_through_the_plugin_and_back_out_in_each_format() {
    let data: Vec<u8> = (1..=20).collect();
    let mut midi = Vec::new();
    SysEx7::packets(0, &data, |words| midi.push(Event::new(4, words)));
    for format in Format::ALL {
        let hosted = host::<Thru>(format);
        let mut render = hosted
            .start(48_000.0, 64, Width::STEREO, &no_midi())
            .expect("started");
        let sent = play_midi(&mut *render, 64, &midi);
        let back: Vec<u8> = sent
            .iter()
            .filter_map(|event| SysEx7::decode(event.words))
            .flat_map(|packet| packet.data().to_vec())
            .collect();
        assert_eq!(back, data, "{format:?}: {sent:?}");
    }
}

#[test]
fn a_message_that_vst3_has_no_event_for_reaches_the_log_s_count() {
    let hosted = host::<Thru>(Format::Vst3);
    let mut midi = DevMidi::none();
    let mut render = midi
        .render(&*hosted, 48_000.0, 64, Width::STEREO)
        .expect("started");
    // A note's own pitch bend, for a note that names no host id.
    let bend = ChannelVoice {
        group: 0,
        channel: 0,
        message: ChannelMessage::PerNotePitchBend { note: 60, value: 1 },
    }
    .event(0);
    play_midi(&mut *render, 64, &[bend]);
    let (seen, lines) = midi.tick(std::time::Instant::now(), 100);
    assert_eq!(seen.len(), 1, "it went in, as the log shows");
    assert_eq!(
        lines,
        [
            "1 MIDI message was dropped so far, because the format has no event for it or the \
             block was full"
        ]
    );
}
