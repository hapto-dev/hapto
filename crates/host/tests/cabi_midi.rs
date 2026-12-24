//! MIDI through the C interface, as the JUCE adapter passes it. Packets in,
//! in MIDI 1.0 or 2.0, are upgraded before the plugin reads them, and packets
//! out are downgraded for a caller that takes only MIDI 1.0.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::cell::{Cell, RefCell};

use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
use hapto_host::layout::{Stereo, Width};
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, Preset, Presets, ProcessSetup, Processor,
    RegisteredController, Status,
};
use hapto_midi::{Dropped, Group, Message};
use hapto_params::{Declarer, FloatDecl, Params};
use hapto_ump::SysEx7;

/// MIDI thru, which sends on every packet as it came.
struct Thru;

struct ThruProcessor;

impl Processor for ThruProcessor {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        midi_out.thru(midi);
        Status::Continue
    }
}

impl Plugin for Thru {
    const INFO: PluginInfo = PluginInfo {
        name: "Thru",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.thru",
        vst3_class_id: [3; 16],
        au_codes: AuCodes {
            subtype: *b"thru",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: true,
        midi_groups: 2,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = ();
    type Processor = ThruProcessor;

    fn new(_: (), _parts: Parts) -> Self {
        Thru
    }

    fn activate(&mut self, _: &ProcessSetup) -> ThruProcessor {
        ThruProcessor
    }
}

/// Sends on every packet that it gets, whatever its type.
struct Echo;

struct EchoProcessor;

impl Processor for EchoProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        block.midi_out.extend(block.midi.packets());
        Status::Continue
    }
}

impl Plugin for Echo {
    const INFO: PluginInfo = PluginInfo {
        name: "Echo",
        id: "dev.hapto.echo",
        vst3_class_id: [6; 16],
        au_codes: AuCodes {
            subtype: *b"echo",
            manufacturer: *b"Hapt",
        },
        ..Thru::INFO
    };
    type Params = ();
    type Processor = EchoProcessor;

    fn new(_: (), _parts: Parts) -> Self {
        Echo
    }

    fn activate(&mut self, _: &ProcessSetup) -> EchoProcessor {
        EchoProcessor
    }
}

fn packet(frame: u32, first: u32) -> HaptoPacket {
    HaptoPacket {
        frame,
        words: [first, 0, 0, 0],
    }
}

/// Plays one block of 16 frames with `midi_in` and room for `room` packets
/// out, and returns what came out.
fn play<P: Plugin>(
    host: &TestHost<P>,
    midi_in: &[HaptoPacket],
    room: usize,
    midi_1_out: bool,
) -> Vec<HaptoPacket> {
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let mut out = vec![HaptoPacket::NONE; room];
    let midi = MidiBlock {
        midi_in,
        midi_out: &mut out,
        midi_1_out,
        midi_in_dropped: 0,
    };
    let (_, sent) = host.process_with_midi(&mut [&mut left[..], &mut right[..]], 16, midi);
    assert!(sent <= room, "{sent} packets written into room for {room}");
    out.truncate(sent);
    out
}

fn running() -> TestHost<Thru> {
    let host = TestHost::<Thru>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    host
}

#[test]
fn midi_1_in_is_upgraded_and_goes_out_as_midi_2() {
    let host = running();
    // A MIDI 1.0 note-on at frame 3, as a MIDI 1.0 host sends it.
    let out = play(&host, &[packet(3, 0x2090_3C7F)], 8, false);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].frame, 3);
    assert_eq!(
        out[0].words,
        [0x4090_3C00, 0xFFFF_0000, 0, 0],
        "MIDI 2.0's note-on"
    );
}

#[test]
fn a_caller_that_takes_midi_1_alone_gets_a_note_and_a_controller_back_as_sent() {
    let host = running();
    let sent = [
        packet(0, 0x2090_3C7F),
        packet(5, 0x20B0_0764),
        packet(9, 0x2080_3C40),
    ];
    let out = play(&host, &sent, 8, true);
    let words: Vec<(u32, u32)> = out.iter().map(|p| (p.frame, p.words[0])).collect();
    assert_eq!(
        words,
        [(0, 0x2090_3C7F), (5, 0x20B0_0764), (9, 0x2080_3C40)]
    );
}

#[test]
fn a_caller_that_takes_midi_1_alone_gets_no_packet_midi_1_has_no_place_for() {
    let host = TestHost::<Echo>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    // A note-on, then flex data, a utility message and SysEx8, which MIDI
    // 1.0 has no place for.
    let sent = [
        packet(0, 0x2090_3C7F),
        packet(1, 0xD010_0000),
        packet(2, 0x0020_0010),
        packet(3, 0x5001_0000),
    ];
    let types =
        |out: &[HaptoPacket]| -> Vec<u32> { out.iter().map(|p| p.words[0] >> 28).collect() };
    assert_eq!(types(&play(&host, &sent, 8, true)), [0x2]);
    assert_eq!(
        types(&play(&host, &sent, 8, false)),
        [0x4, 0xD, 0x0, 0x5],
        "every packet, to a caller that takes MIDI 2.0"
    );
}

#[test]
fn past_the_room_out_a_packet_is_dropped_and_the_count_says_what_fit() {
    let host = running();
    let sent = [packet(0, 0x2090_3C7F), packet(1, 0x2090_3E7F)];
    // The count itself, not the room cut to it, so a wrong count fails.
    for (room, fits) in [(1, 1), (0, 0), (3, 2)] {
        let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
        let mut out = vec![HaptoPacket::NONE; room];
        let midi = MidiBlock {
            midi_in: &sent,
            midi_out: &mut out,
            midi_1_out: true,
            midi_in_dropped: 0,
        };
        let (_, count) = host.process_with_midi(&mut [&mut left[..], &mut right[..]], 16, midi);
        assert_eq!(count, fits, "room for {room}");
    }
}

#[test]
fn midi_2_in_and_a_sysex_go_through_and_back_out() {
    let host = running();
    let sent = [
        // A MIDI 2.0 note-on, and a SysEx in two packets.
        HaptoPacket {
            frame: 1,
            words: [0x4090_3C00, 0x8000_0000, 0, 0],
        },
        HaptoPacket {
            frame: 2,
            words: [0x3016_7E7F, 0x0601_0203, 0, 0],
        },
        HaptoPacket {
            frame: 2,
            words: [0x3032_0405, 0, 0, 0],
        },
    ];
    let out = play(&host, &sent, 8, false);
    let heads: Vec<(u32, u32)> = out.iter().map(|p| (p.frame, p.words[0])).collect();
    assert_eq!(
        heads,
        [(1, 0x4090_3C00), (2, 0x3016_7E7F), (2, 0x3032_0405)],
        "the note as it came, and the SysEx whole again"
    );
}

#[test]
fn a_block_with_no_midi_or_no_processor_sends_none() {
    let host = running();
    assert_eq!(play(&host, &[], 4, false).len(), 0);
    host.deactivate();
    assert_eq!(play(&host, &[packet(0, 0x2090_3C7F)], 4, false).len(), 0);
}

/// Sends on what it gets, then panics, while `PANIC_AFTER_SENDING` is set.
struct SendsThenPanics;

thread_local! {
    static PANIC_AFTER_SENDING: Cell<bool> = const { Cell::new(true) };
}

impl Processor for SendsThenPanics {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        block.midi_out.extend(block.midi.packets());
        assert!(!PANIC_AFTER_SENDING.get(), "a processor's bug");
        Status::Continue
    }
}

impl Plugin for SendsThenPanics {
    const INFO: PluginInfo = PluginInfo {
        name: "Sends then panics",
        id: "dev.hapto.sends-then-panics",
        vst3_class_id: [9; 16],
        au_codes: AuCodes {
            subtype: *b"stps",
            manufacturer: *b"Hapt",
        },
        ..Thru::INFO
    };
    type Params = ();
    type Processor = SendsThenPanics;

    fn new(_: (), _parts: Parts) -> Self {
        SendsThenPanics
    }

    fn activate(&mut self, _: &ProcessSetup) -> SendsThenPanics {
        SendsThenPanics
    }
}

#[test]
fn a_processor_that_sends_and_then_panics_hands_nothing_out() {
    let host = TestHost::<SendsThenPanics>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    host.expect_faults(1);
    let note = [packet(0, 0x2090_3C7F)];
    assert!(
        play(&host, &note, 4, false).is_empty(),
        "and the count is 0"
    );
    // A fresh processor that sends and does not panic, to show the block
    // above had something to hand out.
    PANIC_AFTER_SENDING.set(false);
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    assert_eq!(play(&host, &note, 4, false).len(), 1);
}

#[test]
fn a_high_byte_at_a_block_s_end_is_refined_by_its_low_byte_in_the_next() {
    let control =
        |frame, controller: u32, value: u32| packet(frame, 0x20B0_0000 | controller << 8 | value);
    // The bend range at 12 semitones by its high byte alone at the block's
    // last frame, then 50 cents more by its low byte in the next block.
    let first = [control(15, 101, 0), control(15, 100, 0), control(15, 6, 12)];
    let second = [control(0, 38, 50)];
    for activated_between in [false, true] {
        let host = recording();
        let (messages, _) = heard(&host, &first);
        let lines: Vec<&str> = messages.iter().map(|(_, line)| line.as_str()).collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("pitch bend range 12.00 semitones"),
            "{lines:?}"
        );
        if activated_between {
            host.deactivate();
            assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
        }
        let (messages, dropped) = heard(&host, &second);
        let lines: Vec<&str> = messages.iter().map(|(_, line)| line.as_str()).collect();
        assert_eq!(lines.len(), 1, "activated between {activated_between}");
        assert!(
            lines[0].starts_with("pitch bend range 12.50 semitones"),
            "activated between {activated_between}: {lines:?}"
        );
        assert_eq!(dropped, Dropped::default());
    }
}

#[test]
fn a_data_entry_high_byte_sent_alone_reaches_the_plugin_before_what_the_host_sent_after_it() {
    let host = TestHost::<Echo>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    // The bend range set to 12 semitones by its high byte alone, then a note
    // and a bend that rely on it, as a sender sets the range before it plays.
    let control =
        |frame, controller: u32, value: u32| packet(frame, 0x20B0_0000 | controller << 8 | value);
    let sent = [
        control(0, 101, 0),
        control(0, 100, 0),
        control(0, 6, 12),
        packet(1, 0x2090_3C7F),
        packet(2, 0x20E0_0040),
    ];
    let out = play(&host, &sent, 8, false);
    let heads: Vec<(u32, u32)> = out.iter().map(|p| (p.frame, p.words[0])).collect();
    assert_eq!(
        heads,
        [(0, 0x4020_0000), (1, 0x4090_3C00), (2, 0x40E0_0000)],
        "the bend range at its own frame, ahead of the note and the bend"
    );
}

/// What a recorder heard in one block: its messages as lines with their
/// frames, and its drops.
type Heard = (Vec<(usize, String)>, Dropped);

thread_local! {
    /// What a recorder on this thread heard in each block. The C test host
    /// calls the plugin on the thread that calls it.
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
    /// How many resets a recorder on this thread ran.
    static RESETS: Cell<u32> = const { Cell::new(0) };
}

/// Records what each block decoded.
struct Recorder;

#[derive(Default)]
struct Recording;

impl Processor for Recording {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let messages = block
            .midi
            .iter()
            .map(|(frame, message)| (frame, message.to_string()))
            .collect();
        HEARD.with_borrow_mut(|heard| heard.push((messages, block.midi.dropped())));
        Status::Continue
    }

    fn reset(&mut self) {
        RESETS.set(RESETS.get() + 1);
    }
}

impl Plugin for Recorder {
    const INFO: PluginInfo = PluginInfo {
        name: "Recorder",
        id: "dev.hapto.recorder",
        vst3_class_id: [7; 16],
        au_codes: AuCodes {
            subtype: *b"reco",
            manufacturer: *b"Hapt",
        },
        midi_output: false,
        ..Thru::INFO
    };
    type Params = ();
    type Processor = Recording;

    fn new(_: (), _parts: Parts) -> Self {
        Recorder
    }

    fn activate(&mut self, _: &ProcessSetup) -> Recording {
        Recording
    }
}

/// Plays `midi_in` through a recorder and returns what its block heard.
fn heard(host: &TestHost<Recorder>, midi_in: &[HaptoPacket]) -> Heard {
    HEARD.with_borrow_mut(Vec::clear);
    play(host, midi_in, 0, false);
    HEARD.with_borrow_mut(Vec::pop).expect("a block played")
}

fn recording() -> TestHost<Recorder> {
    let host = TestHost::<Recorder>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    host
}

/// Returns `length` bytes of SysEx on `group` at `frame` as 7-bit SysEx
/// packets.
fn sysex_packets(group: u8, frame: u32, length: usize) -> Vec<HaptoPacket> {
    let data: Vec<u8> = (0..length).map(|index| (index % 128) as u8).collect();
    let mut packets = Vec::new();
    SysEx7::packets(group, &data, |words| {
        packets.push(HaptoPacket { frame, words });
    });
    packets
}

fn lengths(messages: &[(usize, String)]) -> Vec<String> {
    messages
        .iter()
        .filter(|(_, line)| line.starts_with("SysEx"))
        .map(|(_, line)| line.split(':').next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_sysex_too_long_is_dropped_whole_and_the_note_off_after_it_arrives() {
    let host = recording();
    heard(&host, &[packet(0, 0x2090_3C7F)]);
    // More packets than a block's room, which the caller may pass.
    let mut midi_in = sysex_packets(0, 0, 13_000);
    midi_in.push(packet(1, 0x2080_3C40));
    let (messages, dropped) = heard(&host, &midi_in);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].1.starts_with("note off C4"), "{messages:?}");
    assert_eq!((dropped.sysex, dropped.messages), (1, 0), "counted once");
}

#[test]
fn the_longest_sysex_arrives_and_one_byte_more_does_not() {
    let host = recording();
    let longest = hapto_midi::SYSEX_BYTES;
    let (messages, _) = heard(&host, &sysex_packets(0, 0, longest));
    assert_eq!(lengths(&messages), [format!("SysEx of {longest} bytes")]);
    let (messages, dropped) = heard(&host, &sysex_packets(0, 0, longest + 1));
    assert_eq!((lengths(&messages).len(), dropped.sysex), (0, 1));
}

#[test]
fn a_sysex_that_leaves_no_room_for_the_messages_after_it_is_dropped_and_they_arrive() {
    let host = recording();
    let mut midi_in = sysex_packets(0, 0, 4_104);
    midi_in.extend((0..1_500_u32).map(|index| packet(1, 0x2090_007F | (index % 128) << 8)));
    let (messages, dropped) = heard(&host, &midi_in);
    assert_eq!((lengths(&messages).len(), messages.len()), (0, 1_500));
    assert_eq!((dropped.sysex, dropped.messages), (1, 0));
}

#[test]
fn what_arrives_on_a_group_past_the_plugin_s_is_dropped_and_counted() {
    let host = recording();
    // Middle C on the second group, which the recorder takes, and on the
    // third, which it doesn't, then the third group's SysEx.
    let mut midi_in = vec![packet(0, 0x2190_3C7F), packet(0, 0x2290_3C7F)];
    midi_in.extend(sysex_packets(2, 1, 8));
    let (messages, dropped) = heard(&host, &midi_in);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!((dropped.sysex, dropped.messages), (1, 1));
}

#[test]
fn a_sysex_begun_inside_one_going_in_leaves_it_its_room() {
    let host = recording();
    // The longest SysEx in 1,366 packets, and one of 700 packets on the
    // second group begun after its first, which both together overfill
    // the block's room.
    let mut midi_in = sysex_packets(0, 0, hapto_midi::SYSEX_BYTES);
    assert_eq!(midi_in.len(), 1_366);
    let second = sysex_packets(1, 0, 4_200);
    assert_eq!(second.len(), 700);
    midi_in.splice(1..1, second);
    let (messages, dropped) = heard(&host, &midi_in);
    assert_eq!(lengths(&messages), ["SysEx of 8192 bytes"]);
    assert_eq!((dropped.sysex, dropped.messages), (1, 0));
}

#[test]
fn a_message_of_several_packets_goes_out_whole_or_not_at_all() {
    let host = TestHost::<Echo>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    let control =
        |frame, controller: u32, value: u32| packet(frame, 0x20B0_0000 | controller << 8 | value);
    // The bend range, which goes out to MIDI 1.0 as four controllers, then
    // a note-off.
    let range = [
        control(0, 101, 0),
        control(0, 100, 0),
        control(0, 6, 2),
        control(0, 38, 0),
        packet(1, 0x2080_3C40),
    ];
    let heads = |out: &[HaptoPacket]| -> Vec<u32> { out.iter().map(|p| p.words[0]).collect() };
    assert_eq!(
        heads(&play(&host, &range, 3, true)),
        [0x2080_3C40],
        "not 101 and 100 alone"
    );
    assert_eq!(heads(&play(&host, &range, 5, true)).len(), 5);
    // Program 6 of bank 1/2, which goes out to MIDI 1.0 as three packets,
    // then a note-off.
    let program = [
        HaptoPacket {
            frame: 0,
            words: [0x40C0_0001, 0x0500_0102, 0, 0],
        },
        packet(1, 0x2080_3C40),
    ];
    assert_eq!(
        heads(&play(&host, &program, 2, true)),
        [0x2080_3C40],
        "not the bank alone"
    );
    assert_eq!(
        heads(&play(&host, &program, 4, true)),
        [0x20B0_0001, 0x20B0_2002, 0x20C0_0500, 0x2080_3C40]
    );
    // A SysEx of two packets into room for one goes out not at all.
    let mut sysex = sysex_packets(0, 0, 8);
    sysex.push(packet(1, 0x2080_3C40));
    assert_eq!(heads(&play(&host, &sysex, 1, true)), [0x2080_3C40]);
    assert_eq!(heads(&play(&host, &sysex, 1, false)), [0x4080_3C00]);
}

/// Returns each packet's group and, for a 7-bit SysEx packet, its form, from
/// 0 for a whole SysEx to 3 for its end, or `None` for any other message.
fn forms(out: &[HaptoPacket]) -> Vec<(u32, Option<u32>)> {
    out.iter()
        .map(|packet| {
            let word = packet.words[0];
            (
                word >> 24 & 0xF,
                (word >> 28 == 3).then_some(word >> 20 & 0xF),
            )
        })
        .collect()
}

#[test]
fn a_message_inside_a_sysex_goes_out_and_the_sysex_only_with_room_for_both() {
    let host = running();
    // The timing clock, then the second group's note-off as MIDI 2.0 sends
    // it, each after the first of a SysEx's three packets.
    for inside in [[0x10F8_0000, 0], [0x4180_3C00, 0x8000_0000]] {
        let group = inside[0] >> 24 & 0xF;
        let mut midi_in = sysex_packets(0, 0, 18);
        let message = HaptoPacket {
            frame: 0,
            words: [inside[0], inside[1], 0, 0],
        };
        midi_in.insert(1, message);
        for midi_1_out in [false, true] {
            assert_eq!(
                forms(&play(&host, &midi_in, 3, midi_1_out)),
                [(group, None)],
                "the message alone, MIDI 1.0 out {midi_1_out}"
            );
            assert_eq!(
                forms(&play(&host, &midi_in, 4, midi_1_out)),
                [(0, Some(1)), (group, None), (0, Some(2)), (0, Some(3))],
                "all four in the order they came, MIDI 1.0 out {midi_1_out}"
            );
        }
    }
}

/// Sends one SysEx of 12,000 bytes each block, 2,000 packets.
struct Dump;

struct DumpProcessor {
    data: Vec<u8>,
}

impl Processor for DumpProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        let dump = Message::SysEx {
            group: Group::FIRST,
            data: &self.data,
        };
        block.midi_out.send(0, dump);
        Status::Continue
    }
}

impl Plugin for Dump {
    const INFO: PluginInfo = PluginInfo {
        name: "Dump",
        id: "dev.hapto.dump",
        vst3_class_id: [8; 16],
        au_codes: AuCodes {
            subtype: *b"dump",
            manufacturer: *b"Hapt",
        },
        ..Thru::INFO
    };
    type Params = ();
    type Processor = DumpProcessor;

    fn new(_: (), _parts: Parts) -> Self {
        Dump
    }

    fn activate(&mut self, _: &ProcessSetup) -> DumpProcessor {
        DumpProcessor {
            data: vec![1; 12_000],
        }
    }
}

#[test]
fn a_plugin_s_sysex_longer_than_the_limit_in_goes_out_whole_or_not_at_all() {
    let host = TestHost::<Dump>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    for midi_1_out in [false, true] {
        let out = play(&host, &[], 4_096, midi_1_out);
        assert_eq!(out.len(), 2_000);
        assert_eq!(forms(&out[1_999..]), [(0, Some(3))], "to its end");
        assert_eq!(play(&host, &[], 1_500, midi_1_out).len(), 0);
    }
}

#[test]
fn a_stray_sysex_packet_takes_none_of_the_room_a_sysex_going_out_still_needs() {
    let host = running();
    let mut midi_in = sysex_packets(0, 0, 18);
    // Two continue packets on the second group, whose start never came.
    let stray = HaptoPacket {
        frame: 0,
        words: [0x3126_0102, 0x0304_0506, 0, 0],
    };
    midi_in.splice(1..1, [stray, stray]);
    for midi_1_out in [false, true] {
        assert_eq!(
            forms(&play(&host, &midi_in, 3, midi_1_out)),
            [(0, Some(1)), (0, Some(2)), (0, Some(3))],
            "MIDI 1.0 out {midi_1_out}"
        );
    }
}

#[test]
fn a_sysex_begun_inside_one_going_out_leaves_it_its_room() {
    let host = running();
    let mut midi_in = sysex_packets(0, 0, 18);
    midi_in.splice(1..1, sysex_packets(1, 0, 18));
    for midi_1_out in [false, true] {
        assert_eq!(
            forms(&play(&host, &midi_in, 5, midi_1_out)),
            [(0, Some(1)), (0, Some(2)), (0, Some(3))],
            "the first alone, MIDI 1.0 out {midi_1_out}"
        );
        assert_eq!(
            forms(&play(&host, &midi_in, 6, midi_1_out)),
            [
                (0, Some(1)),
                (1, Some(1)),
                (1, Some(2)),
                (1, Some(3)),
                (0, Some(2)),
                (0, Some(3))
            ],
            "both in the order they came, MIDI 1.0 out {midi_1_out}"
        );
    }
}

#[test]
fn a_message_inside_two_sysex_going_out_takes_its_room_once() {
    let host = running();
    // The first group's SysEx, the second's begun after its first packet,
    // and the timing clock inside both.
    let mut midi_in = sysex_packets(0, 0, 18);
    let mut second = sysex_packets(1, 0, 18);
    second.insert(1, packet(0, 0x10F8_0000));
    midi_in.splice(1..1, second);
    for midi_1_out in [false, true] {
        assert_eq!(
            forms(&play(&host, &midi_in, 7, midi_1_out)),
            [
                (0, Some(1)),
                (1, Some(1)),
                (0, None),
                (1, Some(2)),
                (1, Some(3)),
                (0, Some(2)),
                (0, Some(3))
            ],
            "all seven, MIDI 1.0 out {midi_1_out}"
        );
    }
}

#[test]
fn a_message_inside_one_sysex_going_out_after_another_ended_keeps_its_room() {
    let host = running();
    // The first group's SysEx, the second's whole after its first packet,
    // then the timing clock, still inside the first.
    let mut midi_in = sysex_packets(0, 0, 18);
    let mut inner = sysex_packets(1, 0, 18);
    inner.push(packet(0, 0x10F8_0000));
    midi_in.splice(1..1, inner);
    for midi_1_out in [false, true] {
        assert_eq!(
            forms(&play(&host, &midi_in, 7, midi_1_out)),
            [
                (0, Some(1)),
                (1, Some(1)),
                (1, Some(2)),
                (1, Some(3)),
                (0, None),
                (0, Some(2)),
                (0, Some(3))
            ],
            "all seven, MIDI 1.0 out {midi_1_out}"
        );
    }
}

#[test]
fn a_stray_packet_after_a_sysex_going_out_ended_takes_none_of_its_room() {
    let host = running();
    // The second group's SysEx, the first's of two packets after its first
    // packet, then a continue packet of the first group, whose SysEx has
    // ended.
    let mut midi_in = sysex_packets(1, 0, 18);
    let mut inner = sysex_packets(0, 0, 12);
    inner.push(HaptoPacket {
        frame: 0,
        words: [0x3026_0102, 0x0304_0506, 0, 0],
    });
    midi_in.splice(1..1, inner);
    for midi_1_out in [false, true] {
        assert_eq!(
            forms(&play(&host, &midi_in, 5, midi_1_out)),
            [
                (1, Some(1)),
                (0, Some(1)),
                (0, Some(3)),
                (1, Some(2)),
                (1, Some(3))
            ],
            "both SysEx and not the stray, MIDI 1.0 out {midi_1_out}"
        );
    }
}

#[test]
fn a_sysex_that_a_message_on_its_group_cuts_short_does_not_go_out() {
    let host = running();
    // A SysEx of four packets on the first group, and that group's note-off
    // as MIDI 2.0 sends it after its second packet, which ends it there.
    let mut midi_in = sysex_packets(0, 0, 24);
    let note_off = HaptoPacket {
        frame: 0,
        words: [0x4080_3C00, 0x8000_0000, 0, 0],
    };
    midi_in.insert(2, note_off);
    for midi_1_out in [false, true] {
        // The two packets after the cut belong to no SysEx going out, so
        // they go out as the room allows.
        assert_eq!(
            forms(&play(&host, &midi_in, 2, midi_1_out)),
            [(0, None), (0, Some(2))],
            "the note-off and not the start, MIDI 1.0 out {midi_1_out}"
        );
        for room in [3, 5] {
            assert_eq!(
                forms(&play(&host, &midi_in, room, midi_1_out)),
                [(0, None), (0, Some(2)), (0, Some(3))],
                "room for {room}, MIDI 1.0 out {midi_1_out}"
            );
        }
    }
}

#[test]
fn a_sysex_that_another_sysex_on_its_group_cuts_short_does_not_go_out() {
    let host = running();
    // The first two packets of a SysEx of four on the first group, then a
    // whole SysEx of two packets on that group, which ends the first.
    let mut midi_in = sysex_packets(0, 0, 24);
    midi_in.truncate(2);
    midi_in.extend(sysex_packets(0, 0, 12));
    let whole = [(0, Some(1)), (0, Some(3))];
    for midi_1_out in [false, true] {
        for room in [2, 3, 4] {
            assert_eq!(
                forms(&play(&host, &midi_in, room, midi_1_out)),
                whole,
                "room for {room}, MIDI 1.0 out {midi_1_out}"
            );
        }
        // With the second group's note-off behind them, the whole SysEx and
        // the note-off both go out.
        let mut with_note_off = midi_in.clone();
        with_note_off.push(HaptoPacket {
            frame: 0,
            words: [0x4180_3C00, 0x8000_0000, 0, 0],
        });
        assert_eq!(
            forms(&play(&host, &with_note_off, 3, midi_1_out)),
            [(0, Some(1)), (0, Some(3)), (1, None)],
            "the note-off, MIDI 1.0 out {midi_1_out}"
        );
    }
}

/// 2,100 points of the mod wheel (1) over frames 0 to 14, more than a
/// block's room, then `last` at frame 15.
fn wheel_then(last: HaptoPacket) -> Vec<HaptoPacket> {
    let mut midi_in: Vec<HaptoPacket> = (0..2_100_u32)
        .map(|index| packet(index * 15 / 2_100, 0x20B0_0100 | (index % 128)))
        .collect();
    midi_in.push(last);
    midi_in
}

/// The wheel's points that a full block keeps: its room, less the share
/// kept for what ends a sound.
const WHEEL_KEPT: usize = 2_048 - 256;

#[test]
fn what_ends_a_sound_arrives_after_dense_midi_fills_the_block() {
    let host = recording();
    let releases = [
        // A note-off, then a MIDI 1.0 note-on at velocity 0, as a keyboard
        // sends most releases.
        (packet(15, 0x2080_3C40), "note off C4"),
        (packet(15, 0x2090_3C00), "note off C4"),
        // The sustain pedal (64) released.
        (
            packet(15, 0x20B0_4000),
            "controller 64 (Sustain Pedal) 0.000",
        ),
    ];
    for (last, line) in releases {
        heard(&host, &[packet(0, 0x2090_3C7F)]);
        let (messages, dropped) = heard(&host, &wheel_then(last));
        assert_eq!(messages.len(), WHEEL_KEPT + 1, "{line}");
        let (frame, heard) = messages.last().expect("one at least");
        assert_eq!(*frame, 15, "{line}");
        assert!(heard.starts_with(line), "{heard}");
        assert_eq!(dropped.messages, (2_100 - WHEEL_KEPT) as u64, "{line}");
    }
}

#[test]
fn a_midi_2_note_on_at_velocity_0_takes_no_room_kept_for_what_ends_a_sound() {
    let host = recording();
    let quiet = HaptoPacket {
        frame: 15,
        words: [0x4090_3C00, 0, 0, 0],
    };
    let (messages, dropped) = heard(&host, &wheel_then(quiet));
    assert_eq!(messages.len(), WHEEL_KEPT, "a note in MIDI 2.0");
    assert_eq!(dropped.messages, (2_100 - WHEEL_KEPT + 1) as u64);
}

#[test]
fn a_note_off_past_a_full_room_in_a_block_of_no_frames_still_arrives() {
    let host = recording();
    heard(&host, &[packet(0, 0x2090_3C7F)]);
    assert_eq!(
        heard_in(&host, 0, &wheel_then(packet(15, 0x2080_3C40)), 0),
        None
    );
    let (messages, dropped) = heard_in(&host, 16, &[], 0).expect("played");
    assert_eq!(messages.len(), WHEEL_KEPT + 1);
    assert!(
        messages[WHEEL_KEPT].1.starts_with("note off C4"),
        "{messages:?}"
    );
    assert_eq!(dropped.messages, (2_100 - WHEEL_KEPT) as u64);
}

/// Sends a note each block, though it declares no MIDI out.
#[cfg(debug_assertions)]
struct Unheard;

#[cfg(debug_assertions)]
struct UnheardProcessor;

#[cfg(debug_assertions)]
impl Processor for UnheardProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        let note = hapto_host::Event::new(0, [0x2090_3C7F, 0, 0, 0]);
        block.midi_out.send_packet(note);
        Status::Continue
    }
}

#[cfg(debug_assertions)]
impl Plugin for Unheard {
    const INFO: PluginInfo = PluginInfo {
        name: "Unheard",
        id: "dev.hapto.unheard",
        vst3_class_id: [10; 16],
        au_codes: AuCodes {
            subtype: *b"unhd",
            manufacturer: *b"Hapt",
        },
        midi_output: false,
        ..Thru::INFO
    };
    type Params = ();
    type Processor = UnheardProcessor;

    fn new(_: (), _parts: Parts) -> Self {
        Unheard
    }

    fn activate(&mut self, _: &ProcessSetup) -> UnheardProcessor {
        UnheardProcessor
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_plugin_that_sends_midi_without_declaring_it_is_told_by_a_fault() {
    let host = TestHost::<Unheard>::new();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    host.expect_faults(1);
    assert!(play(&host, &[], 8, false).is_empty(), "nothing goes out");
    assert_eq!(host.faults(), 1);
}

#[test]
fn the_messages_a_caller_lost_reach_the_plugin_as_lost_messages() {
    let host = recording();
    HEARD.with_borrow_mut(Vec::clear);
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let midi = MidiBlock {
        midi_in: &[packet(0, 0x2090_3C7F)],
        midi_in_dropped: 3,
        ..MidiBlock::default()
    };
    host.process_with_midi(&mut [&mut left[..], &mut right[..]], 16, midi);
    let (messages, dropped) = HEARD.with_borrow_mut(Vec::pop).expect("a block played");
    assert_eq!(messages.len(), 1);
    assert_eq!((dropped.messages, dropped.sysex), (3, 0));
}

/// Plays one block of `frames` frames through a recorder, with `midi_in`
/// and `lost` messages its host lost, and returns what it heard, or `None`
/// if nothing played.
fn heard_in(
    host: &TestHost<Recorder>,
    frames: usize,
    midi_in: &[HaptoPacket],
    lost: u32,
) -> Option<Heard> {
    HEARD.with_borrow_mut(Vec::clear);
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let midi = MidiBlock {
        midi_in,
        midi_in_dropped: lost,
        ..MidiBlock::default()
    };
    host.process_with_midi(&mut [&mut left[..], &mut right[..]], frames, midi);
    HEARD.with_borrow_mut(Vec::pop)
}

#[test]
fn a_note_off_in_a_block_of_no_frames_ends_its_note_at_the_next_block_s_first_frame() {
    let host = recording();
    heard_in(&host, 16, &[packet(3, 0x2090_3C7F)], 0);
    let empty = heard_in(&host, 0, &[packet(5, 0x2080_3C40)], 2);
    assert_eq!(empty, None, "nothing plays");
    let (messages, dropped) = heard_in(&host, 16, &[], 0).expect("played");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].0, 0);
    assert!(messages[0].1.starts_with("note off C4"), "{messages:?}");
    assert_eq!(dropped.messages, 2, "the empty block's lost messages too");
    let (messages, _) = heard_in(&host, 16, &[], 0).expect("played");
    assert!(messages.is_empty(), "played once");
}

#[test]
fn a_reset_asked_meanwhile_runs_before_the_kept_midi() {
    let host = recording();
    RESETS.set(0);
    heard_in(&host, 0, &[packet(0, 0x2090_3C7F)], 0);
    host.reset();
    let (messages, _) = heard_in(&host, 16, &[], 0).expect("played");
    assert_eq!(RESETS.get(), 1);
    assert!(messages[0].1.starts_with("note on C4"), "{messages:?}");
}

#[test]
fn an_activation_drops_the_midi_a_block_of_no_frames_kept() {
    let host = recording();
    heard_in(&host, 0, &[packet(0, 0x2080_3C40)], 3);
    host.deactivate();
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    let (messages, dropped) = heard_in(&host, 16, &[], 0).expect("played");
    assert_eq!((messages.len(), dropped), (0, Dropped::default()));
}

#[test]
fn what_the_host_s_midi_1_selected_outlives_an_activation() {
    let control =
        |frame, controller: u32, value: u32| packet(frame, 0x20B0_0000 | controller << 8 | value);
    // The bend range's address and a bank, then, after the activation, the
    // range's value and a program, as a sender that set them up once sends.
    let before = [
        control(0, 101, 0),
        control(0, 100, 0),
        control(1, 0, 1),
        control(1, 32, 2),
    ];
    let after = [control(0, 6, 12), packet(1, 0x20C0_0500)];
    for deactivated in [true, false] {
        let host = recording();
        heard(&host, &before);
        if deactivated {
            host.deactivate();
        }
        assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
        let (messages, dropped) = heard(&host, &after);
        let lines: Vec<&str> = messages.iter().map(|(_, line)| line.as_str()).collect();
        assert_eq!(lines.len(), 2, "deactivated first {deactivated}: {lines:?}");
        assert!(
            lines[0].starts_with("pitch bend range 12.00 semitones"),
            "{lines:?}"
        );
        // Bank 1/2, as one number.
        assert!(lines[1].starts_with("program 6, bank 130,"), "{lines:?}");
        assert_eq!(dropped, Dropped::default());
    }
}

#[test]
fn an_activation_that_replaces_a_live_processor_drops_the_kept_midi() {
    let host = recording();
    heard_in(&host, 0, &[packet(0, 0x2080_3C40)], 3);
    // Activated again while active, as a host that changes the block size
    // may.
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    let (messages, dropped) = heard_in(&host, 16, &[], 0).expect("played");
    assert_eq!((messages.len(), dropped), (0, Dropped::default()));
}

#[test]
fn a_block_of_no_frames_before_an_activation_keeps_nothing() {
    let host = TestHost::<Recorder>::new();
    heard_in(&host, 0, &[packet(0, 0x2090_3C7F)], 1);
    assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
    let (messages, dropped) = heard_in(&host, 16, &[], 0).expect("played");
    assert_eq!((messages.len(), dropped), (0, Dropped::default()));
}

#[test]
fn a_block_of_no_frames_on_one_thread_plays_in_the_next_block_on_another() {
    let host = recording();
    let side = host.audio_side();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let midi = MidiBlock {
                midi_in: &[packet(0, 0x2090_3C7F)],
                ..MidiBlock::default()
            };
            side.process_with_midi(&mut [], 0, midi);
        });
    });
    let (messages, _) = heard_in(&host, 16, &[], 0).expect("played");
    assert!(messages[0].1.starts_with("note on C4"), "{messages:?}");
}

#[test]
fn midi_1_thru_comes_back_changed_where_the_upgrade_and_downgrade_say() {
    let host = running();
    let control =
        |frame, controller: u32, value: u32| packet(frame, 0x20B0_0000 | controller << 8 | value);
    let sent = [
        // A note-on at velocity 0.
        packet(0, 0x2090_3C00),
        // The bend range by its high byte alone.
        control(1, 101, 0),
        control(1, 100, 0),
        control(1, 6, 2),
        // A second value, with no address before it.
        control(2, 6, 3),
        // A data increment, then the null parameter number and a data entry
        // with none selected.
        control(2, 96, 1),
        control(3, 101, 127),
        control(3, 100, 127),
        control(4, 6, 5),
        // Bank 1/2 and program 6, then program 8 alone.
        control(5, 0, 1),
        control(5, 32, 2),
        packet(5, 0x20C0_0500),
        packet(6, 0x20C0_0700),
    ];
    let out = play(&host, &sent, 32, true);
    let heads: Vec<(u32, u32)> = out.iter().map(|p| (p.frame, p.words[0])).collect();
    assert_eq!(
        heads,
        [
            // A note-off at velocity 64.
            (0, 0x2080_3C40),
            // The address sent with its value, and a low byte of 0.
            (1, 0x20B0_6500),
            (1, 0x20B0_6400),
            (1, 0x20B0_0602),
            (1, 0x20B0_2600),
            // The address again with the second value.
            (2, 0x20B0_6500),
            (2, 0x20B0_6400),
            (2, 0x20B0_0603),
            (2, 0x20B0_2600),
            // The increment without the number it steps.
            (2, 0x20B0_6001),
            // The null number is gone, but it comes back before the data
            // entry sent under it, so a receiver reads that with no number.
            (4, 0x20B0_657F),
            (4, 0x20B0_647F),
            (4, 0x20B0_0605),
            // Bank select comes twice before the program.
            (5, 0x20B0_0001),
            (5, 0x20B0_2002),
            (5, 0x20B0_0001),
            (5, 0x20B0_2002),
            (5, 0x20C0_0500),
            // The bank is held and sent again with the next program.
            (6, 0x20B0_0001),
            (6, 0x20B0_2002),
            (6, 0x20C0_0700),
        ]
    );
}

#[derive(Clone)]
struct Level;

impl Params for Level {
    fn declare(p: &mut Declarer) -> Self {
        p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5));
        Level
    }
}

/// An instrument that ties the registered controller 0x3D 0x00 to its level,
/// which its one preset sets too. It drops its parts, so its instance may be
/// bound to no thread.
struct Tying;

impl Plugin for Tying {
    const INFO: PluginInfo = PluginInfo {
        name: "Tying",
        id: "dev.hapto.tying",
        vst3_class_id: [9; 16],
        au_codes: AuCodes {
            subtype: *b"tyng",
            manufacturer: *b"Hapt",
        },
        registered_controllers: &[RegisteredController::new(0x3D, 0, "level")],
        ..Thru::INFO
    };
    const PRESETS: Presets = Presets::new(&[Preset::new(
        "Low",
        r#"{"haptoStateVersion":1,"parameters":{"level":0.25}}"#,
    )])
    .with_program_change();
    type Params = Level;
    type Processor = ThruProcessor;

    fn new(_: Level, _parts: Parts) -> Self {
        Tying
    }

    fn activate(&mut self, _: &ProcessSetup) -> ThruProcessor {
        ThruProcessor
    }
}

/// An instance that the caller may drive from any thread has no parts to tick,
/// and its Program Change gives way to a later controller all the same.
#[test]
fn a_tied_controller_after_a_program_change_keeps_its_value_on_any_thread() {
    let program = packet(0, 0x40C0_0000);
    let controller = HaptoPacket {
        frame: 1,
        words: [0x4020_3D00, 0xFFFF_FFFF, 0, 0],
    };
    for host in [TestHost::<Tying>::new(), TestHost::created_elsewhere()] {
        assert_eq!(host.activate(48_000.0, 16, Width::STEREO), Ok(()));
        let _ = play(&host, &[program, controller], 8, false);
        host.idle();
        assert_eq!(host.get(0), 1.0, "the controller's");
        let _ = play(&host, &[controller, packet(2, 0x40C0_0000)], 8, false);
        host.idle();
        assert_eq!(host.get(0), 0.25, "the preset's");
    }
}
