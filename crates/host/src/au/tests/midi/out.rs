//! The plugin's MIDI out:
//!
//! - As a host receives it through AudioToolbox on macOS 26.3, in each
//!   protocol and through each callback, from a callback set after
//!   `Initialize` too.
//! - The component's own lists, through callbacks set in the component past
//!   AudioToolbox: the event list's alone while both are set, output 0, the
//!   render's time stamp, time order, a block that fills a list, what each
//!   kind of list carries and counts as lost, a SysEx in a packet list, a
//!   reset, and a callback cleared while a render is under way.
//! - The properties of the MIDI output.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use block2::{Block, RcBlock};
use hapto_ump::{Event, SysEx7, SysExForm};
use objc2_audio_toolbox::{
    kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidScope,
    kAudioUnitProperty_MIDIOutputBufferSizeHint, kAudioUnitProperty_MIDIOutputCallback,
    kAudioUnitProperty_MIDIOutputCallbackInfo, kAudioUnitProperty_MIDIOutputEventListCallback,
};
use objc2_core_audio_types::AudioTimeStamp;
use objc2_core_foundation::{CFArray, CFRetained, CFString};

use super::super::{Effect, GLOBAL, INPUT, Output, Refused, Synth, Table, TestHost};
use super::{
    NOTE_ON_2, PER_NOTE, Packets, Relaying, bytes_out, own_info, packets, relaying, send, sysex,
    ump_out, upgraded,
};
use crate::au::Handle;
use crate::au::data::InData;
use crate::au::instance::Instance;
use crate::au::midi_out::{EventListFn, PacketCallback};
use crate::au::protocol::MidiProtocol;
use crate::au::test_host::{MidiOut, MidiOutCallback, time_stamp};
use crate::engine::SYSEX_BYTES;
use crate::layout::{AnyLayout, Width};
use crate::{
    AuCodes, Block as AudioBlock, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};

/// A MIDI 2.0 control change of data entry (6), with no parameter number
/// selected. The engine's downgrade sends the null number before it, and
/// CoreMIDI's translation sends it alone, so a host's bytes show which made
/// them.
const DATA_ENTRY_2: [u32; 4] = [0x40B0_0600, 0x8000_0000, 0, 0];

/// What the engine's downgrade makes of [`DATA_ENTRY_2`], as MIDI 1.0 bytes.
const DATA_ENTRY_BYTES: [[u8; 3]; 3] = [[0xB0, 101, 127], [0xB0, 100, 127], [0xB0, 6, 64]];

/// Returns `data` framed by 0xF0 and 0xF7, as MIDI 1.0's bytes carry it.
fn framed(data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xF0];
    bytes.extend(data);
    bytes.push(0xF7);
    bytes
}

/// Opens an instance of [`Relaying`] for a host of `protocol`, initializes
/// it, and sets `callback` in the component itself.
fn in_component(protocol: Option<MidiProtocol>, callback: MidiOutCallback) -> TestHost<Relaying> {
    let unit = relaying(protocol, &[]);
    assert_eq!(unit.set_midi_out_in_component(callback, true), Ok(()));
    unit
}

#[test]
fn a_midi_2_host_s_event_list_callback_gets_the_plugin_s_midi_2_as_it_was_sent() {
    let unit = relaying(Some(MidiProtocol::Midi2), &[MidiOutCallback::EventList]);
    let mut sent = vec![Event::new(3, NOTE_ON_2), Event::new(9, PER_NOTE)];
    sent.extend(sysex(9, &[1; 20]));
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &sent), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi2),
        packets(&sent)
    );
}

#[test]
fn a_midi_1_host_s_event_list_callback_gets_the_plugin_s_midi_downgraded_by_the_engine() {
    let unit = relaying(Some(MidiProtocol::Midi1), &[MidiOutCallback::EventList]);
    send([
        Event::new(3, NOTE_ON_2),
        Event::new(5, DATA_ENTRY_2),
        Event::new(9, PER_NOTE),
    ]);
    assert!(unit.render(64, 2).is_ok());
    // The note-on's velocity loses its low bits, the data entry goes out
    // after the null number, and the per-note controller has no MIDI 1.0
    // message.
    let words = |[status, data_1, data_2]: [u8; 3]| {
        let word = 0x2000_0000 | u32::from(status) << 16 | u32::from(data_1) << 8;
        [word | u32::from(data_2), 0, 0, 0]
    };
    let mut expected = vec![(3, [0x2090_3C40, 0, 0, 0])];
    expected.extend(DATA_ENTRY_BYTES.map(|bytes| (5, words(bytes))));
    assert_eq!(ump_out(&unit.midi_out(), MidiProtocol::Midi1), expected);
    assert_eq!(unit.midi_out_lost(), 1, "the per-note controller");
}

#[test]
fn a_host_that_sets_no_protocol_gets_midi_1_bytes_through_the_packet_list_callback() {
    let unit = relaying(None, &[MidiOutCallback::PacketList]);
    let data: Vec<u8> = (0..20).collect();
    send([Event::new(3, NOTE_ON_2), Event::new(5, PER_NOTE)]);
    send(sysex(7, &data));
    send([Event::new(9, DATA_ENTRY_2)]);
    assert!(unit.render(64, 2).is_ok());
    // On macOS 26.3, AudioToolbox puts the messages at one frame in one
    // packet.
    assert_eq!(
        bytes_out(&unit.midi_out()),
        [
            (3, vec![0x90, 60, 0x40]),
            (7, framed(&data)),
            (9, DATA_ENTRY_BYTES.concat()),
        ]
    );
}

#[test]
fn a_callback_that_a_host_sets_after_initialize_gets_the_next_render_s_midi_out() {
    let unit = relaying(Some(MidiProtocol::Midi2), &[]);
    send([Event::new(0, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.record_midi_out(MidiOutCallback::EventList), Ok(()));
    assert_eq!(unit.midi_out(), [], "the render before");
    send([Event::new(4, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi2),
        [(4, NOTE_ON_2)]
    );
}

#[test]
fn the_component_calls_the_event_list_s_block_alone_while_both_callbacks_are_set() {
    let unit = in_component(Some(MidiProtocol::Midi2), MidiOutCallback::PacketList);
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, true),
        Ok(())
    );
    let data: Vec<u8> = (0..20).collect();
    let mut sent = vec![Event::new(3, NOTE_ON_2), Event::new(5, PER_NOTE)];
    sent.extend(sysex(7, &data));
    send(sent.clone());
    assert!(unit.render(64, 2).is_ok());
    let out = unit.midi_out();
    assert_eq!(out.len(), 1, "one list: {out:?}");
    assert_eq!(ump_out(&out, MidiProtocol::Midi2), packets(&sent));

    // A packet list holds MIDI 1.0 bytes, a packet for each message, and
    // each SysEx whole in a packet of its own.
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, false),
        Ok(())
    );
    send(sent);
    assert!(unit.render(64, 2).is_ok());
    let out = unit.midi_out();
    assert_eq!(out.len(), 1, "one list: {out:?}");
    assert_eq!(
        bytes_out(&out),
        [(3, vec![0x90, 60, 0x40]), (7, framed(&data))]
    );

    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::PacketList, false),
        Ok(())
    );
    send([Event::new(0, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), [], "no callback");
}

/// The output number that [`note_output`] received last.
static OUTPUT_SEEN: AtomicU32 = AtomicU32::new(u32::MAX);

/// A packet list callback that keeps the output number that it receives.
unsafe extern "C-unwind" fn note_output(
    _data: *mut c_void,
    _time: *const AudioTimeStamp,
    output: u32,
    _list: *const c_void,
) -> i32 {
    OUTPUT_SEEN.store(output, Ordering::Relaxed);
    0
}

/// Sets `callback` in `unit`'s component, as a host's packet list callback.
fn set_packet_callback(unit: &TestHost<Relaying>, callback: PacketCallback) {
    let size = u32::try_from(size_of::<PacketCallback>()).expect("small");
    // SAFETY: the callback lives through the call.
    let data = unsafe { InData::new(std::ptr::from_ref(&callback).cast(), size) };
    assert_eq!(unit.instance().set_packet_callback(data), Ok(()));
}

#[test]
fn each_callback_passes_output_0() {
    let unit = relaying(None, &[]);
    set_packet_callback(
        &unit,
        PacketCallback {
            proc_: Some(note_output),
            data: std::ptr::null_mut(),
        },
    );
    send([Event::new(0, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(OUTPUT_SEEN.load(Ordering::Relaxed), 0, "the packet list's");

    let unit = relaying(Some(MidiProtocol::Midi1), &[]);
    let cable = std::rc::Rc::new(Cell::new(u8::MAX));
    let seen = std::rc::Rc::clone(&cable);
    let block: RcBlock<EventListFn> = RcBlock::new(move |_: i64, cable: u8, _: *const c_void| {
        seen.set(cable);
        0
    });
    let pointer: *const Block<EventListFn> = &*block;
    let size = u32::try_from(size_of::<*const c_void>()).expect("small");
    // SAFETY: the pointer lives through the call.
    let data = unsafe { InData::new(std::ptr::from_ref(&pointer).cast(), size) };
    assert_eq!(unit.instance().set_event_list_callback(data), Ok(()));
    send([Event::new(0, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(cable.get(), 0, "the event list's");
}

#[test]
fn each_of_the_component_s_callbacks_gets_the_render_s_time_stamp_and_the_midi_out_in_time_order() {
    for callback in [MidiOutCallback::EventList, MidiOutCallback::PacketList] {
        let unit = in_component(Some(MidiProtocol::Midi2), callback);
        // The processor sends frame 9 before frame 2, and two at frame 5.
        let off = |key: u32, frame| Event::new(frame, [0x4080_0000 | key << 8, 0, 0, 0]);
        send([off(1, 9), off(2, 2), off(3, 5), off(4, 5)]);
        let mut time = time_stamp();
        time.mSampleTime = 4096.0;
        let mut output = Output::new(2, 64);
        let mut flags = 0;
        let list = output.list(64);
        // SAFETY: the output's own list, with room for 64 frames.
        let rendered = unsafe { unit.handle().render_list_at(&time, &mut flags, 64, list) };
        assert_eq!(rendered, Ok(()));
        let sent: Vec<(u64, u32)> = match unit.midi_out().as_slice() {
            [
                MidiOut::EventList {
                    sample_time,
                    events,
                    ..
                },
            ] => {
                assert_eq!(*sample_time, 4096);
                let key = |event: &Event| event.words[0] >> 8 & 0x7F;
                events
                    .iter()
                    .map(|event| (u64::from(event.offset), key(event)))
                    .collect()
            }
            [
                MidiOut::PacketList {
                    sample_time,
                    packets,
                },
            ] => {
                assert_eq!(*sample_time, 4096.0);
                let key = |bytes: &[u8]| u32::from(bytes[1]);
                packets
                    .iter()
                    .map(|(frame, bytes)| (*frame, key(bytes)))
                    .collect()
            }
            out => panic!("one call: {out:?}"),
        };
        // Those at one frame stay in the order that they were sent.
        assert_eq!(sent, [(2, 2), (5, 3), (5, 4), (9, 1)], "{callback:?}");
    }
}

#[test]
fn many_packets_at_one_frame_keep_the_order_sent() {
    let unit = in_component(Some(MidiProtocol::Midi2), MidiOutCallback::EventList);
    // 600 notes at two frames, the later frame's first, each numbered in its
    // velocity by the order sent.
    let sent: Vec<Event> = (0..600_u32)
        .map(|index| {
            let frame = if index % 2 == 0 { 9 } else { 5 };
            Event::new(frame, [0x4090_0000 | (index % 128) << 8, index << 16, 0, 0])
        })
        .collect();
    send(sent.iter().copied());
    assert!(unit.render(64, 2).is_ok());
    let mut expected = packets(&sent);
    expected.sort_by_key(|&(frame, _)| frame);
    assert_eq!(ump_out(&unit.midi_out(), MidiProtocol::Midi2), expected);
}

/// 2,048 registered controllers over 32 frames, which downgrade to four MIDI
/// 1.0 controllers each, more than two lists of 64 KiB hold.
fn controllers() -> impl Iterator<Item = Event> {
    (0..2048).map(|index: u32| Event::new(index / 64, [0x4020_0000 | (index & 0x7F), 0, 0, 0]))
}

#[test]
fn a_block_that_fills_a_list_goes_out_in_several_calls_and_loses_nothing() {
    for callback in [MidiOutCallback::EventList, MidiOutCallback::PacketList] {
        let protocol = (callback == MidiOutCallback::EventList).then_some(MidiProtocol::Midi1);
        let unit = in_component(protocol, callback);
        send(controllers());
        assert!(unit.render(64, 2).is_ok());
        let out = unit.midi_out();
        assert!(out.len() > 1, "{callback:?}: several calls: {}", out.len());
        let frames: Vec<u64> = match callback {
            MidiOutCallback::EventList => ump_out(&out, MidiProtocol::Midi1)
                .into_iter()
                .map(|(frame, _)| u64::from(frame))
                .collect(),
            MidiOutCallback::PacketList => bytes_out(&out)
                .into_iter()
                .map(|(frame, _)| frame)
                .collect(),
        };
        assert_eq!(frames.len(), 4 * 2048, "{callback:?}");
        assert!(
            frames.is_sorted(),
            "{callback:?}: in time order across the calls"
        );
        assert_eq!(unit.midi_out_lost(), 0);
    }
}

#[test]
fn nothing_goes_out_and_a_loss_is_counted_when_the_downgrade_drops_every_message() {
    for (protocol, callback) in [
        (Some(MidiProtocol::Midi1), MidiOutCallback::EventList),
        (None, MidiOutCallback::PacketList),
    ] {
        let unit = in_component(protocol, callback);
        send([Event::new(1, PER_NOTE)]);
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(
            unit.midi_out(),
            [],
            "{callback:?}: no call with an empty list"
        );
        assert_eq!(unit.midi_out_lost(), 1, "{callback:?}");
    }
}

/// A packet of each type that both protocols allow, besides the channel
/// voice messages: a utility message, a system message, an 8-bit SysEx, flex
/// data and a stream message.
const EITHER_PROTOCOL: [[u32; 4]; 5] = [
    [0x0010_0000, 0, 0, 0],
    [0x10F8_0000, 0, 0, 0],
    [0x5001_0001, 0x0203_0405, 0x0607_0809, 0x0A0B_0C0D],
    [0xD010_0100, 0x0102_0304, 0, 0],
    [0xF002_0000, 0, 0, 0],
];

#[test]
fn an_event_list_carries_what_its_protocol_allows_and_counts_a_reserved_type_as_lost() {
    for protocol in [MidiProtocol::Midi1, MidiProtocol::Midi2] {
        let unit = in_component(Some(protocol), MidiOutCallback::EventList);
        send(EITHER_PROTOCOL.map(|words| Event::new(2, words)));
        send([Event::new(3, [0x6000_0000, 0, 0, 0])]);
        assert!(unit.render(64, 2).is_ok());
        let expected: Packets = EITHER_PROTOCOL.map(|words| (2, words)).to_vec();
        assert_eq!(
            ump_out(&unit.midi_out(), protocol),
            expected,
            "{protocol:?}"
        );
        assert_eq!(unit.midi_out_lost(), 1, "{protocol:?}: the reserved type");
    }
}

#[test]
fn a_midi_2_event_list_takes_midi_1_s_channel_voice_messages_upgraded_with_each_group_s_state() {
    let unit = in_component(Some(MidiProtocol::Midi2), MidiOutCallback::EventList);
    // A parameter number's address on group 2 in one block, and its data
    // entry in the next, with a note on group 1 between them.
    let address = [[0x21B0_6500, 0, 0, 0], [0x21B0_6402, 0, 0, 0]];
    let data_entry = [[0x21B0_0640, 0, 0, 0], [0x21B0_2603, 0, 0, 0]];
    send(address.map(|words| Event::new(1, words)));
    send([Event::new(2, super::NOTE_ON_1)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi2),
        [(2, [0x4090_3C00, 0xC924_0000, 0, 0])],
        "the note upgraded, and nothing yet for the address"
    );
    send(data_entry.map(|words| Event::new(4, words)));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi2),
        // Index 2 scales up by zero extension, so the low bits stay 0.
        [(4, [0x4120_0002, 0x800C_0000, 0, 0])],
        "one registered controller on group 2, from both blocks"
    );
}

#[test]
fn a_message_on_a_sysex_s_group_ends_it_in_a_packet_list_and_the_sysex_counts_as_lost() {
    let unit = in_component(None, MidiOutCallback::PacketList);
    send([
        SysEx7::new(0, SysExForm::Start, &[1, 2, 3, 4, 5, 6]).event(0),
        Event::new(5, [0x2090_3C64, 0, 0, 0]),
        SysEx7::new(0, SysExForm::End, &[7]).event(9),
    ]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(bytes_out(&unit.midi_out()), [(5, vec![0x90, 0x3C, 0x64])]);
    assert_eq!(unit.midi_out_lost(), 1);
}

#[test]
fn a_packet_list_holds_each_group_s_sysex_whole_and_every_group_in_one_byte_stream() {
    let unit = in_component(None, MidiOutCallback::PacketList);
    // A SysEx on group 2 with a short one and a note on group 1 inside it.
    send([
        SysEx7::new(1, SysExForm::Start, &[1, 2, 3, 4, 5, 6]).event(0),
        SysEx7::new(0, SysExForm::Complete, &[7, 8]).event(10),
        Event::new(15, [0x2090_3C64, 0, 0, 0]),
        SysEx7::new(1, SysExForm::End, &[9]).event(20),
        Event::new(25, [0x2180_3C40, 0, 0, 0]),
    ]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        bytes_out(&unit.midi_out()),
        [
            (10, vec![0xF0, 7, 8, 0xF7]),
            (15, vec![0x90, 0x3C, 0x64]),
            (20, vec![0xF0, 1, 2, 3, 4, 5, 6, 9, 0xF7]),
            (25, vec![0x80, 0x3C, 0x40]),
        ]
    );
    assert_eq!(unit.midi_out_lost(), 0);
}

#[test]
fn a_sysex_that_spans_renders_goes_out_whole_in_the_last_unless_a_reset_comes_between() {
    let unit = in_component(None, MidiOutCallback::PacketList);
    let start = SysEx7::new(0, SysExForm::Start, &[1, 2, 3, 4, 5, 6]);
    let end = SysEx7::new(0, SysExForm::End, &[7]);
    send([start.event(60)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), [], "nothing whole yet");
    send([end.event(2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        bytes_out(&unit.midi_out()),
        [(2, vec![0xF0, 1, 2, 3, 4, 5, 6, 7, 0xF7])]
    );

    send([start.event(60)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.reset(), Ok(()));
    send([end.event(2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), [], "the reset forgot the start");

    // Only the render after the reset forgets, so the next SysEx that spans
    // renders goes out whole again.
    send([start.event(60)]);
    assert!(unit.render(64, 2).is_ok());
    send([end.event(2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        bytes_out(&unit.midi_out()),
        [(2, vec![0xF0, 1, 2, 3, 4, 5, 6, 7, 0xF7])],
        "after the render that the reset applied to"
    );
}

#[test]
fn a_reset_forgets_the_parameter_number_that_the_upgrade_for_a_midi_2_event_list_keeps() {
    let unit = in_component(Some(MidiProtocol::Midi2), MidiOutCallback::EventList);
    let address = [[0x20B0_6500, 0, 0, 0], [0x20B0_6402, 0, 0, 0]];
    let data_entry = Event::new(4, [0x20B0_0640, 0, 0, 0]);
    send(address.map(|words| Event::new(1, words)));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.reset(), Ok(()));
    send([data_entry]);
    assert!(unit.render(64, 2).is_ok());
    // With no parameter number selected, the data entry goes out as a
    // control change of its own, as a new upgrade makes it.
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi2),
        packets(&upgraded(&[data_entry]))
    );
}

#[test]
fn a_sysex_that_a_packet_list_s_join_drops_counts_as_lost() {
    let unit = in_component(None, MidiOutCallback::PacketList);
    // A SysEx that a second one on its group cuts short.
    let start = SysEx7::new(0, SysExForm::Start, &[1, 2, 3, 4, 5, 6]);
    let end = SysEx7::new(0, SysExForm::End, &[7]);
    send([start.event(0), start.event(5), end.event(9)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        bytes_out(&unit.midi_out()),
        [(9, vec![0xF0, 1, 2, 3, 4, 5, 6, 7, 0xF7])]
    );
    assert_eq!(unit.midi_out_lost(), 1, "the SysEx cut short");

    // A SysEx one byte longer than the join holds.
    send(sysex(3, &vec![0x11_u8; SYSEX_BYTES + 1]));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), [], "nothing whole");
    assert_eq!(unit.midi_out_lost(), 2, "the SysEx too long to join");
}

#[test]
fn the_longest_sysex_goes_out_whole_in_a_packet_list() {
    let unit = in_component(None, MidiOutCallback::PacketList);
    let data = vec![0x11_u8; SYSEX_BYTES];
    send(sysex(3, &data));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(bytes_out(&unit.midi_out()), [(3, framed(&data))]);
}

/// A packet list callback that refuses every list.
unsafe extern "C-unwind" fn refuse(
    _data: *mut c_void,
    _time: *const AudioTimeStamp,
    _output: u32,
    _list: *const c_void,
) -> i32 {
    -1
}

#[test]
fn the_packets_of_a_list_that_its_callback_refuses_count_as_lost() {
    let unit = relaying(None, &[]);
    set_packet_callback(
        &unit,
        PacketCallback {
            proc_: Some(refuse),
            data: std::ptr::null_mut(),
        },
    );
    send([Event::new(0, NOTE_ON_2), Event::new(1, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out_lost(), 2);
}

#[test]
fn the_messages_of_an_event_list_that_its_block_refuses_count_as_lost() {
    for protocol in [MidiProtocol::Midi1, MidiProtocol::Midi2] {
        let unit = relaying(Some(protocol), &[]);
        let block: RcBlock<EventListFn> = RcBlock::new(|_: i64, _: u8, _: *const c_void| -1);
        let pointer: *const Block<EventListFn> = &*block;
        let size = u32::try_from(size_of::<*const c_void>()).expect("small");
        // SAFETY: the pointer lives through the call.
        let data = unsafe { InData::new(std::ptr::from_ref(&pointer).cast(), size) };
        assert_eq!(unit.instance().set_event_list_callback(data), Ok(()));
        send([Event::new(0, NOTE_ON_2), Event::new(1, NOTE_ON_2)]);
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(unit.midi_out_lost(), 2, "{protocol:?}");
    }
}

#[test]
fn an_event_list_callback_gets_no_empty_list_when_nothing_goes_out() {
    for protocol in [MidiProtocol::Midi1, MidiProtocol::Midi2] {
        let unit = in_component(Some(protocol), MidiOutCallback::EventList);
        // A parameter number's address, which the upgrade for a MIDI 2.0
        // list holds until its data entry.
        if protocol == MidiProtocol::Midi2 {
            send(
                [[0x20B0_6500, 0, 0, 0], [0x20B0_6402, 0, 0, 0]].map(|words| Event::new(1, words)),
            );
            assert!(unit.render(64, 2).is_ok());
            assert_eq!(unit.midi_out(), [], "no call for the address alone");
            assert_eq!(unit.midi_out_lost(), 0);
        }
        // A reserved type alone, which neither protocol carries.
        send([Event::new(1, [0x6000_0000, 0, 0, 0])]);
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(
            unit.midi_out(),
            [],
            "{protocol:?}: no call for a reserved type alone"
        );
        assert_eq!(unit.midi_out_lost(), 1, "{protocol:?}");
    }
}

#[test]
fn the_event_lists_stay_in_the_protocol_latched_at_initialize_while_the_host_sets_another() {
    for (latched, set) in [
        (MidiProtocol::Midi2, MidiProtocol::Midi1),
        (MidiProtocol::Midi1, MidiProtocol::Midi2),
    ] {
        let unit = in_component(Some(latched), MidiOutCallback::EventList);
        assert_eq!(unit.set_host_protocol(set), Ok(()));
        send([Event::new(3, super::NOTE_ON_1)]);
        assert!(unit.render(64, 2).is_ok());
        // `ump_out` checks each list's protocol.
        let out = ump_out(&unit.midi_out(), latched);
        assert_eq!(out.len(), 1, "{latched:?}: {out:?}");
    }
}

/// The calls of [`clear_itself`], and whether its clear returned.
static CLEAR_CALLS: AtomicU32 = AtomicU32::new(0);
static CLEARED: AtomicBool = AtomicBool::new(false);

/// A packet list callback that clears itself in the instance at `data`, as a
/// host may from its render thread.
unsafe extern "C-unwind" fn clear_itself(
    data: *mut c_void,
    _time: *const AudioTimeStamp,
    _output: u32,
    _list: *const c_void,
) -> i32 {
    CLEAR_CALLS.fetch_add(1, Ordering::SeqCst);
    // SAFETY: the test's instance, which stays open through the render.
    let instance = unsafe { &*data.cast::<Instance<Relaying>>() };
    let none = PacketCallback {
        proc_: None,
        data: std::ptr::null_mut(),
    };
    let size = u32::try_from(size_of::<PacketCallback>()).expect("small");
    // SAFETY: the callback lives through the call.
    let data = unsafe { InData::new(std::ptr::from_ref(&none).cast(), size) };
    let cleared = instance.set_packet_callback(data);
    CLEARED.store(cleared.is_ok(), Ordering::SeqCst);
    0
}

#[test]
fn a_callback_that_clears_itself_on_the_render_s_thread_does_not_wait_for_the_render() {
    let unit = relaying(None, &[]);
    let instance = std::ptr::from_ref(unit.instance()).cast_mut().cast();
    set_packet_callback(
        &unit,
        PacketCallback {
            proc_: Some(clear_itself),
            data: instance,
        },
    );
    // SAFETY: the instance stays open while the render runs: until it
    // returns, or for good if it never does.
    let handle = unsafe { Handle::of(unit.unit()) };
    let (done, finished) = std::sync::mpsc::channel();
    // The processor reads what `send` left on its own thread.
    std::thread::spawn(move || {
        send([Event::new(0, NOTE_ON_2)]);
        let _sent = done.send(handle.render(64, 2).is_ok());
    });
    let Ok(rendered) = finished.recv_timeout(std::time::Duration::from_secs(10)) else {
        // The render still waits for itself, so the instance stays open.
        std::mem::forget(unit);
        panic!("the clear on the render's own thread waited for the render");
    };
    assert!(rendered);
    assert!(CLEARED.load(Ordering::SeqCst), "the clear returned Ok");
    send([Event::new(0, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        CLEAR_CALLS.load(Ordering::SeqCst),
        1,
        "cleared after one call"
    );
}

static STALL: AtomicBool = AtomicBool::new(false);
static REACHED: AtomicBool = AtomicBool::new(false);
static RELEASED: AtomicBool = AtomicBool::new(false);

/// Sends a note, then waits in the block while [`STALL`] is set, until the
/// test sets [`RELEASED`].
struct Stall;

impl Processor for Stall {
    type Layout = AnyLayout;

    fn process(&mut self, block: AudioBlock<'_, AnyLayout>) -> Status {
        let mut out = block.midi_out;
        out.send_packet(Event::new(0, super::NOTE_ON_1));
        if STALL.load(Ordering::SeqCst) {
            REACHED.store(true, Ordering::SeqCst);
            while !RELEASED.load(Ordering::SeqCst) {
                std::hint::spin_loop();
            }
        }
        Status::Continue
    }
}

/// An effect whose blocks a test can hold up.
struct Stalling;

impl Plugin for Stalling {
    const INFO: PluginInfo = PluginInfo {
        name: "Stalling",
        id: "dev.hapto.au.stalling",
        au_codes: AuCodes {
            subtype: *b"stal",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO],
        midi_input: true,
        midi_output: true,
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Stall;

    fn new(_: Table, _: Parts) -> Self {
        Stalling
    }

    fn activate(&mut self, _: &ProcessSetup) -> Stall {
        Stall
    }
}

#[test]
fn a_callback_cleared_while_a_render_is_under_way_is_not_called_once_the_clear_returns() {
    for callback in [MidiOutCallback::PacketList, MidiOutCallback::EventList] {
        STALL.store(false, Ordering::SeqCst);
        REACHED.store(false, Ordering::SeqCst);
        RELEASED.store(false, Ordering::SeqCst);
        let unit = TestHost::<Stalling>::new();
        assert_eq!(unit.set_host_protocol(MidiProtocol::Midi1), Ok(()));
        assert_eq!(unit.feed(), Ok(()));
        assert_eq!(unit.initialize(), Ok(()));
        assert_eq!(unit.set_midi_out_in_component(callback, true), Ok(()));
        STALL.store(true, Ordering::SeqCst);
        let handle = unit.handle();
        let waited = std::thread::scope(|scope| {
            let render = scope.spawn(move || handle.render(64, 2));
            while !REACHED.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            let release = scope.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                RELEASED.store(true, Ordering::SeqCst);
            });
            // The host clears its callback while the render is held up in
            // its block, and may free the callback's data once the clear
            // returns.
            assert_eq!(unit.set_midi_out_in_component(callback, false), Ok(()));
            let waited = RELEASED.load(Ordering::SeqCst);
            release.join().expect("the release");
            assert!(render.join().expect("the render").is_ok());
            waited
        });
        STALL.store(false, Ordering::SeqCst);
        assert!(waited, "{callback:?}: the clear returned before the render");
        let out = unit.midi_out();
        assert_eq!(out.len(), 1, "{callback:?}: the render's own list: {out:?}");
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(unit.midi_out(), [], "{callback:?}: none after the clear");
    }
}

#[test]
fn a_plugin_that_sends_midi_names_one_output_and_one_that_sends_none_offers_no_callbacks() {
    let unit = TestHost::<Relaying>::new();
    let info = kAudioUnitProperty_MIDIOutputCallbackInfo;
    assert_eq!(unit.info(info, GLOBAL, 0), Ok((8, false)));
    let names: *const CFArray<CFString> = unit.get(info, GLOBAL, 0).expect("the outputs");
    let names = std::ptr::NonNull::new(names.cast_mut()).expect("a list");
    // SAFETY: the component handed the list to the host, which releases it.
    let names = unsafe { CFRetained::from_raw(names) };
    let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    assert_eq!(names, ["MIDI Out"]);
    let callback = u32::try_from(size_of::<PacketCallback>()).expect("small");
    assert_eq!(
        own_info(&unit, kAudioUnitProperty_MIDIOutputCallback, GLOBAL),
        Ok((callback, true))
    );
    assert_eq!(
        own_info(
            &unit,
            kAudioUnitProperty_MIDIOutputEventListCallback,
            GLOBAL
        ),
        Ok((8, true))
    );
    assert_eq!(
        own_info(&unit, info, INPUT),
        Err(kAudioUnitErr_InvalidScope)
    );
    // The buffer size hint covers four messages for each packet of a
    // block's MIDI out: 2,048 for the plugin's own and 1,024 for MIDI-CI's
    // replies, which this plugin has no identity for.
    let hint = kAudioUnitProperty_MIDIOutputBufferSizeHint;
    assert_eq!(unit.info(hint, GLOBAL, 0), Ok((4, true)));
    assert_eq!(unit.get::<u32>(hint, GLOBAL, 0), Ok(4 * 2048));
    assert_eq!(unit.set(hint, GLOBAL, 0, &100_u32), Ok(()));
    assert_eq!(unit.get::<u32>(hint, GLOBAL, 0), Ok(4 * 2048), "unchanged");

    let synth = TestHost::<Synth>::new();
    for property in [
        info,
        kAudioUnitProperty_MIDIOutputCallback,
        kAudioUnitProperty_MIDIOutputEventListCallback,
        hint,
    ] {
        assert_eq!(
            own_info(&synth, property, GLOBAL),
            Err(kAudioUnitErr_InvalidProperty),
            "{property}"
        );
    }
    assert_eq!(
        synth.info(info, GLOBAL, 0),
        Err(Refused(kAudioUnitErr_InvalidProperty))
    );
}
