//! `Play` reaching the plugin itself, with a call on its main thread and ticks
//! until its work is done, sending typed MIDI at frames of the play, playing
//! audio through an effect, and playing a host's song.

#![cfg(feature = "test-host")]

use std::time::Duration;

use hapto_host::layout::{Bus, Stereo};
use hapto_host::midi::controller::SUSTAIN;
use hapto_host::midi::{Channel, Group, Key, Message, NoteId, NoteOn, Pedal};
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Event, LoopPoints, MidiSender, Parts, Plugin, PluginInfo,
    ProcessSetup, Processor, Status, TimeSignature, Transport,
};
use hapto_learn::{Config, Takes};
use hapto_params::{Declarer, Float, FloatDecl, Params};
use hapto_ump::{ChannelMessage, Origin, SysEx7};

#[derive(Clone)]
struct Level(Float);

impl Params for Level {
    fn declare(p: &mut Declarer) -> Self {
        Level(p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)))
    }
}

/// Plays its level, and sends on each message that it reads.
impl Processor for Level {
    type Layout = Bus<0, 1>;

    fn process(&mut self, mut block: Block<'_, Bus<0, 1>>) -> Status {
        for [sample] in block.audio.frames_mut() {
            *sample = self.0.get();
        }
        block.midi_out.thru(block.midi);
        Status::Continue
    }
}

/// An instrument with learn on that keeps its parts, as a plugin whose page
/// has a keyboard and a Learn button does. `breaks` makes its ticks panic.
struct Taught {
    level: Level,
    parts: Parts,
    keys: MidiSender,
    breaks: bool,
    /// The ticks it has had.
    ticks: u32,
}

impl Taught {
    /// Plays `key`, as the page's keyboard command does.
    fn press(&self, key: Key) {
        self.keys.send(NoteOn::new(key, 1.0));
    }
}

impl Plugin for Taught {
    const INFO: PluginInfo = PluginInfo {
        name: "Taught",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.test.taught",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"tght",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: true,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = Level;
    type Processor = Level;

    fn new(level: Level, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        let keys = parts.midi_sender();
        Taught {
            level,
            parts,
            keys,
            breaks: false,
            ticks: 0,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Level {
        self.level.clone()
    }

    fn idle(&mut self) {
        assert!(!self.breaks, "the plugin broke");
        self.ticks += 1;
    }
}

/// The channel voice messages that the plugin sent on, each with its frame.
fn sent(events: &[Event]) -> Vec<(u32, ChannelMessage)> {
    events
        .iter()
        .filter_map(|event| Some((event.offset, event.channel_voice()?.message)))
        .collect()
}

#[test]
fn a_note_that_the_plugin_sends_itself_plays_in_the_next_render() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    play.with_plugin(|taught| taught.press(Key::A4));
    let sound = play.render(128);
    let read = sent(sound.sent());
    assert!(
        matches!(read[..], [(0, ChannelMessage::NoteOn { note: 69, .. })]),
        "{read:?}"
    );
}

#[test]
fn learn_armed_on_the_plugin_takes_the_next_controller_and_keeps_it_at_a_tick() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    let armed =
        play.with_plugin(|taught| taught.parts.learn().arm(&taught.level.0, Takes::CONTROLLER));
    assert_eq!(armed, Ok(()));

    // Controller 20 moves in a block, and a tick keeps it as the mapping.
    play.midi1(0, &[0xB0, 20, 64]);
    play.render(64);
    play.tick_until("learn to keep the controller", |taught| {
        taught.parts.learn().mapping(&taught.level.0).is_some()
    });

    // From then on the controller drives the level in the block it arrives.
    play.midi1(64, &[0xB0, 20, 127]);
    let sound = play.render(64);
    assert_eq!(sound.channels()[0][63], 1.0, "fully up");
}

#[test]
fn tick_until_ticks_until_its_work_is_done() {
    let mut play = Play::<Taught>::new(48_000.0);
    let before = play.with_plugin(|taught| taught.ticks);
    play.tick_until("a third tick", |taught| taught.ticks == before + 3);
    assert_eq!(play.with_plugin(|taught| taught.ticks), before + 3);
}

#[test]
#[should_panic(expected = "still waiting for a mapping that nothing makes after 20ms")]
fn tick_until_names_what_it_waited_for_once_its_patience_runs_out() {
    let mut play = Play::<Taught>::new(48_000.0).with_patience(Duration::from_millis(20));
    play.tick_until("a mapping that nothing makes", |taught| {
        taught.parts.learn().mapping(&taught.level.0).is_some()
    });
}

#[test]
#[should_panic(expected = "Taught had a fault in a tick")]
fn tick_until_fails_a_test_whose_plugin_panics_in_a_tick() {
    let mut play = Play::<Taught>::new(48_000.0);
    play.with_plugin(|taught| taught.breaks = true);
    play.tick_until("a tick that panics", |_| false);
}

#[test]
fn a_packet_that_the_plugin_sends_is_at_its_frame_of_its_own_render() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    // Frame 150 of the play, which is frame 30 of the second render.
    play.midi1(150, &[0xB0, 21, 64]);
    let first = play.render(120);
    let second = play.render(80);
    assert!(first.sent().is_empty());
    let read = sent(second.sent());
    let [(30, ChannelMessage::ControlChange { controller: 21, .. })] = read[..] else {
        panic!("{read:?}");
    };
}

#[test]
fn a_typed_message_reaches_the_plugin_at_its_frame_on_its_own_channel() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    let tenth = Channel::number(10);
    play.message(0, NoteOn::new(Key::A4, 1.0));
    // Frame 70 of the play, which is frame 6 of the second block.
    play.message(70, SUSTAIN.message(Group::FIRST, tenth, Pedal::DOWN));
    let sound = play.render(128);
    let read: Vec<(u32, u8, ChannelMessage)> = sound
        .sent()
        .iter()
        .filter_map(|event| {
            let voice = event.channel_voice()?;
            Some((event.offset, voice.channel, voice.message))
        })
        .collect();
    let [
        (0, 0, ChannelMessage::NoteOn { note: 69, .. }),
        (70, channel, ChannelMessage::ControlChange { controller: 64, .. }),
    ] = read[..]
    else {
        panic!("{read:?}");
    };
    assert_eq!(channel, tenth.wire());
}

#[test]
fn a_typed_note_goes_under_a_host_s_name_only_when_its_id_is_a_host_s() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    play.message(0, NoteOn::new(Key::A4, 1.0));
    play.message(10, NoteOn::new(Key::A4, 1.0).with_id(NoteId::hosts(7)));
    let sound = play.render(64);
    let origins: Vec<Origin> = sound.sent().iter().map(|event| event.origin).collect();
    assert_eq!(origins, [Origin::Midi2, Origin::Note { id: 7 }]);
}

#[test]
fn a_typed_sysex_reaches_the_plugin_as_its_packets_in_order_at_one_frame() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    // Eight bytes, which take two packets of at most six bytes each.
    let data = [0x7D, 1, 2, 3, 4, 5, 6, 7];
    let group = Group::FIRST;
    play.message(40, Message::SysEx { group, data: &data });
    let sound = play.render(64);
    let sent: Vec<(u32, [u32; 4])> = sound
        .sent()
        .iter()
        .map(|event| (event.offset, event.words))
        .collect();
    let mut packets = Vec::new();
    SysEx7::packets(group.wire(), &data, |words| packets.push((40, words)));
    assert_eq!(sent, packets);
}

/// An effect that scales its two channels by its level and sends on each
/// message that it reads.
struct Scaled(Level);

impl Processor for Scaled {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        block.audio.apply_gain(self.0.0.get());
        block.midi_out.thru(block.midi);
        Status::Continue
    }
}

impl Plugin for Scaled {
    const INFO: PluginInfo = PluginInfo {
        name: "Scaled",
        id: "dev.hapto.test.scaled",
        category: Category::Effect,
        ..Taught::INFO
    };
    type Params = Level;
    type Processor = Scaled;

    fn new(level: Level, _: Parts) -> Self {
        Scaled(level)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Scaled {
        Scaled(self.0.clone())
    }
}

/// A ramp from `start` that climbs a thousandth each frame.
fn ramp(start: f32, frames: usize) -> Vec<f32> {
    (0..frames).map(|n| start + n as f32 / 1_000.0).collect()
}

#[test]
fn an_effect_plays_its_input_at_any_block_sizes_from_where_the_play_is() {
    let (left, right) = (ramp(0.0, 200), ramp(-1.0, 200));
    let render = |blocks: &[usize]| {
        let mut play = Play::<Scaled>::new(48_000.0).with_blocks(blocks);
        // A controller in the second render, at frame 150 of the play.
        play.midi1(150, &[0xB0, 20, 64]);
        let first = play.render_through(&[&left[..120], &right[..120]]);
        let second = play.render_through(&[&left[120..], &right[120..]]);
        (first, second)
    };
    let (first, second) = render(&[1, 7, 64]);
    // The level is a half.
    let halved = |ramp: &[f32]| ramp.iter().map(|sample| sample * 0.5).collect::<Vec<_>>();
    assert_eq!(
        first.channels(),
        [halved(&left[..120]), halved(&right[..120])]
    );
    assert_eq!(
        second.channels(),
        [halved(&left[120..]), halved(&right[120..])]
    );
    assert!(first.sent().is_empty());
    let read = sent(second.sent());
    assert!(matches!(read[..], [(30, _)]), "{read:?}");
    assert_eq!(render(&[200]), (first, second));
}

#[test]
fn render_plays_an_effect_silence_in_every_block() {
    let mut play = Play::<Scaled>::new(48_000.0).with_blocks(&[7]);
    let sound = play.render(64);
    assert_eq!(sound.channels(), [[0.0; 64], [0.0; 64]]);
}

#[test]
fn rms_is_the_level_of_the_loudest_channel_over_the_frames_asked_for() {
    let mut play = Play::<Scaled>::new(48_000.0);
    // The level at 1, written as a host's automation writes it, in its 0 to 1.
    let level = play.app().params().id("level").expect("declared");
    play.app().params().audio().host_write(level, 1.0);
    // A steady half on the left, and silence then a square of 1 on the right.
    let left = [0.5_f32; 8];
    let right = [0.0, 0.0, 0.0, 0.0, 1.0, -1.0, 1.0, -1.0];
    let sound = play.render_through(&[&left, &right]);
    assert_eq!(sound.rms(0..4), 0.5, "the left alone sounds");
    assert_eq!(sound.rms(4..8), 1.0, "the right is the louder");
    assert_eq!(sound.rms(4..100), 1.0, "clamped to the render");
    assert_eq!(sound.rms(8..8), 0.0, "no frames");
    assert_eq!(sound.rms(20..30), 0.0, "past the render");
}

#[test]
fn rms_is_not_a_number_once_a_channel_holds_one() {
    let mut play = Play::<Scaled>::new(48_000.0);
    let (mut left, right) = ([0.5_f32; 8], [0.0_f32; 8]);
    left[3] = f32::NAN;
    let sound = play.render_through(&[&left, &right]);
    assert!(sound.rms(0..8).is_nan());
    assert_eq!(
        sound.rms(4..8),
        0.25,
        "past the sample that is not a number"
    );
}

#[test]
#[should_panic(expected = "Scaled takes 2 input channels in this layout, and got 1")]
fn render_through_refuses_an_input_with_another_number_of_channels() {
    let mut play = Play::<Scaled>::new(48_000.0);
    play.render_through(&[&[0.0; 8]]);
}

#[test]
#[should_panic(expected = "Taught has no input in this layout, so play it with render")]
fn render_through_refuses_a_plugin_with_no_input() {
    let mut play = Play::<Taught>::new(48_000.0);
    play.render_through(&[]);
}

#[test]
#[should_panic(expected = "the input's channels differ in length: [8, 9]")]
fn render_through_refuses_channels_of_different_lengths() {
    let mut play = Play::<Scaled>::new(48_000.0);
    play.render_through(&[&[0.0; 8], &[0.0; 9]]);
}

#[test]
#[should_panic(expected = "share part of one buffer")]
fn render_through_refuses_channels_that_share_part_of_one_buffer() {
    let mut play = Play::<Scaled>::new(48_000.0);
    // The right channel is the left a frame late, cut from one buffer.
    let both = ramp(0.0, 101);
    play.render_through(&[&both[..100], &both[1..]]);
}

/// An effect whose output is the host's place in beats at each block's first
/// frame, or -1 without one, and its bar's start on the right.
struct Beats;

impl Plugin for Beats {
    const INFO: PluginInfo = PluginInfo {
        name: "Beats",
        id: "dev.hapto.test.beats",
        category: Category::Effect,
        midi_input: false,
        midi_output: false,
        ..Taught::INFO
    };
    type Params = ();
    type Processor = Beats;

    fn new((): (), _: Parts) -> Self {
        Beats
    }

    fn activate(&mut self, _: &ProcessSetup) -> Beats {
        Beats
    }
}

impl Processor for Beats {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        let at = block.transport;
        for [left, right] in block.audio.frames_mut() {
            *left = at.position_beats.unwrap_or(-1.0) as f32;
            *right = at.bar_start.unwrap_or(-1.0) as f32;
        }
        Status::Continue
    }
}

#[test]
fn a_play_s_song_goes_on_with_its_frames_until_it_stops() {
    // Half a second a block, which is one beat at 120 beats per minute.
    let mut play = Play::<Beats>::new(1_000.0).with_blocks(&[500]);
    let blocks = |play: &mut Play<Beats>, count: usize| -> Vec<(f32, f32)> {
        let rendered = play.render(500 * count);
        let [left, right] = rendered.channels() else {
            panic!("two channels");
        };
        let firsts = |channel: &[f32]| channel.iter().step_by(500).copied().collect::<Vec<_>>();
        firsts(left).into_iter().zip(firsts(right)).collect()
    };
    assert_eq!(blocks(&mut play, 1), [(-1.0, -1.0)], "a play has no song");

    let mut song = Transport::default();
    song.playing = Some(true);
    song.tempo = Some(120.0);
    song.time_signature = Some(TimeSignature {
        numerator: 3,
        denominator: 4,
    });
    song.position_beats = Some(1.0);
    song.bar_start = Some(0.0);
    play.set_transport(song);
    assert_eq!(blocks(&mut play, 3), [(1.0, 0.0), (2.0, 0.0), (3.0, 3.0)]);
    assert_eq!(blocks(&mut play, 1), [(4.0, 3.0)], "from one render on");

    song.looping = Some(true);
    song.loop_points = Some(LoopPoints {
        start: 0.0,
        end: 3.0,
    });
    play.set_transport(song);
    let around = [(1.0, 0.0), (2.0, 0.0), (0.0, 0.0), (1.0, 0.0)];
    assert_eq!(blocks(&mut play, 4), around);

    song.playing = Some(false);
    play.set_transport(song);
    assert_eq!(blocks(&mut play, 2), [(1.0, 0.0); 2], "it stands still");
}

#[test]
fn a_long_play_s_song_is_still_on_its_bar_lines() {
    // Two minutes at 120 beats per minute, in blocks that don't fit a beat.
    let mut play = Play::<Beats>::new(48_000.0);
    let mut song = Transport::default();
    song.playing = Some(true);
    song.tempo = Some(120.0);
    song.time_signature = Some(TimeSignature {
        numerator: 4,
        denominator: 4,
    });
    song.position_beats = Some(0.0);
    song.bar_start = Some(0.0);
    play.set_transport(song);
    let rendered = play.render(48_000 * 120);
    // Eight seconds are both 750 blocks and four bars.
    for (bars, frame) in (0..48_000 * 120).step_by(384_000).enumerate() {
        let line = bars as f32 * 16.0;
        let at = rendered.channels().iter().map(|channel| channel[frame]);
        assert_eq!(at.collect::<Vec<_>>(), [line, line], "frame {frame}");
    }
}
