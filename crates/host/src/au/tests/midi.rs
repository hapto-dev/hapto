//! MIDI 2.0 from the host and MIDI out to it:
//!
//! - The protocol that the component reports for each protocol that a host
//!   sets, and the host's event lists in each protocol on their way to the
//!   processor.
//! - The plugin's MIDI out as a host receives it through AudioToolbox, which
//!   sets both of the component's callbacks to its own and passes on what the
//!   component sends in the form that the host's callback takes.
//! - The component's own lists, through callbacks set in the component past
//!   AudioToolbox: in time order, a SysEx whole in a packet list, and a block
//!   that fills a list.
//! - MIDI-CI's replies through a callback, and MIDI-CI in the block without
//!   one.

use std::cell::RefCell;

use hapto_ump::{Event, EventList, SysEx7, SysExJoin, Upgrade};
use objc2_audio_toolbox::{
    kAudioUnitErr_Initialized, kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidPropertyValue,
    kAudioUnitErr_InvalidScope, kAudioUnitProperty_AudioUnitMIDIProtocol,
    kAudioUnitProperty_HostMIDIProtocol, kAudioUnitProperty_MIDIOutputCallback,
    kAudioUnitProperty_MIDIOutputCallbackInfo, kAudioUnitProperty_MIDIOutputEventListCallback,
};
use objc2_core_foundation::{CFArray, CFRetained, CFString};

use super::{Effect, GLOBAL, INPUT, Output, Player, Refused, Synth, Table, TestHost, listen, seen};
use crate::au::data::InData;
use crate::au::midi_out::{MidiProtocol, PacketCallback};
use crate::au::test_host::{MidiOut, MidiOutCallback, time_stamp};
use crate::ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
use crate::layout::{AnyLayout, Width};
use crate::{AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

thread_local! {
    /// Each packet that a [`Relay`] read, at its frame.
    static READ: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// What the next block of a [`Relay`] sends after its MIDI thru.
    static SEND: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

/// Returns the packets that a [`Relay`] read since the last call.
fn read() -> Vec<Event> {
    READ.with_borrow_mut(std::mem::take)
}

/// Has the next block of a [`Relay`] send `events` after its MIDI thru.
fn send(events: impl IntoIterator<Item = Event>) {
    SEND.with_borrow_mut(|send| send.extend(events));
}

/// A processor that keeps each packet it reads, sends the block's MIDI back
/// out as it came, and then sends what [`send`] left for it.
struct Relay;

impl Processor for Relay {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        READ.with_borrow_mut(|read| read.extend(block.midi.packets()));
        let mut out = block.midi_out;
        out.thru(block.midi);
        for event in SEND.with_borrow_mut(std::mem::take) {
            out.send_packet(event);
        }
        Status::Continue
    }
}

/// An effect that takes MIDI and sends it back out.
struct Relaying;

impl Plugin for Relaying {
    const INFO: PluginInfo = PluginInfo {
        name: "Relaying",
        id: "dev.hapto.au.relaying",
        au_codes: AuCodes {
            subtype: *b"rlay",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO],
        midi_input: true,
        midi_output: true,
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Relay;

    fn new(_: Table, _: Parts) -> Self {
        READ.with_borrow_mut(Vec::clear);
        SEND.with_borrow_mut(Vec::clear);
        Relaying
    }

    fn activate(&mut self, _: &ProcessSetup) -> Relay {
        Relay
    }
}

/// An instrument that names a MIDI-CI identity and sends no MIDI of its own.
struct Identified {
    parts: Parts,
}

impl Plugin for Identified {
    const INFO: PluginInfo = PluginInfo {
        name: "Identified",
        id: "dev.hapto.au.identified",
        au_codes: AuCodes {
            subtype: *b"idnt",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        layouts: &[Width::STEREO_OUT],
        midi_input: true,
        ..Effect::INFO
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = super::Seen::default());
        Identified { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// A MIDI 2.0 note-on of middle C at a velocity that MIDI 1.0 can't carry.
const NOTE_ON_2: [u32; 4] = [0x4090_3C00, 0x8001_0000, 0, 0];
/// A MIDI 2.0 per-note controller (7) of middle C, which MIDI 1.0 has no
/// message for.
const PER_NOTE: [u32; 4] = [0x4010_3C07, 0x1234_5678, 0, 0];
/// A MIDI 1.0 note-on of middle C at a velocity of 100.
const NOTE_ON_1: [u32; 4] = [0x2090_3C64, 0, 0, 0];

/// Returns `events` as the engine's upgrade makes them, at their frames.
fn upgraded(events: &[Event]) -> Vec<Event> {
    let mut out = EventList::with_capacity(16);
    Upgrade::new().block(events, &mut out);
    out.as_slice().to_vec()
}

/// Packets at their frames, as a test compares them, without their origins.
type Packets = Vec<(u32, [u32; 4])>;

/// Returns the frames and words of `events`.
fn packets(events: &[Event]) -> Packets {
    events
        .iter()
        .map(|event| (event.offset, event.words))
        .collect()
}

/// Returns the component's own answer to `GetPropertyInfo` for `id` in
/// `scope`, which AudioToolbox may give in its place: the property's size,
/// and whether a host may set it.
fn own_info<P: Plugin>(unit: &TestHost<P>, id: u32, scope: u32) -> Result<(u32, bool), i32> {
    let info = unit.instance().property_info(unit.engine(), id, scope, 0)?;
    Ok((info.size, info.writable))
}

/// Sets property `id` to `value` in the component itself, past AudioToolbox,
/// as its `SetProperty` does.
fn own_set<P: Plugin, T>(unit: &TestHost<P>, id: u32, scope: u32, value: &T) -> Result<(), i32> {
    let size = u32::try_from(size_of::<T>()).expect("small");
    // SAFETY: the value lives through the call.
    let data = unsafe { InData::new(std::ptr::from_ref(value).cast(), size) };
    unit.instance()
        .set_property(unit.engine(), id, scope, 0, data)
        .map(drop)
}

#[test]
fn the_component_reports_midi_2_only_to_a_host_that_sets_midi_2_and_only_while_uninitialized() {
    let synth = TestHost::<Synth>::new();
    assert_eq!(
        synth.midi_protocol(),
        Ok(MidiProtocol::Midi1),
        "no host protocol"
    );
    for protocol in [
        MidiProtocol::Midi1,
        MidiProtocol::Midi2,
        MidiProtocol::Midi1,
    ] {
        assert_eq!(synth.set_host_protocol(protocol), Ok(()));
        assert_eq!(synth.midi_protocol(), Ok(protocol));
    }
    // AudioToolbox answers a host's reads of the host's protocol itself, so
    // these are the component's own answers.
    let host_protocol = kAudioUnitProperty_HostMIDIProtocol;
    assert_eq!(own_info(&synth, host_protocol, GLOBAL), Ok((4, true)));
    assert_eq!(
        own_info(&synth, host_protocol, INPUT),
        Err(kAudioUnitErr_InvalidScope)
    );
    assert_eq!(
        own_set(&synth, host_protocol, GLOBAL, &3_i32),
        Err(kAudioUnitErr_InvalidPropertyValue),
        "a protocol that CoreMIDI doesn't have"
    );

    assert_eq!(synth.set_host_protocol(MidiProtocol::Midi2), Ok(()));
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(own_info(&synth, host_protocol, GLOBAL), Ok((4, false)));
    assert_eq!(
        own_set(&synth, host_protocol, GLOBAL, &MidiProtocol::Midi1.id()),
        Err(kAudioUnitErr_Initialized)
    );
    assert_eq!(
        synth.set_host_protocol(MidiProtocol::Midi2),
        Ok(()),
        "the same"
    );
    assert_eq!(synth.midi_protocol(), Ok(MidiProtocol::Midi2));
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(synth.set_host_protocol(MidiProtocol::Midi1), Ok(()));
    assert_eq!(synth.midi_protocol(), Ok(MidiProtocol::Midi1));

    // An effect that neither takes nor sends MIDI has neither property.
    let effect = TestHost::<Effect>::new();
    for property in [host_protocol, kAudioUnitProperty_AudioUnitMIDIProtocol] {
        assert_eq!(
            own_info(&effect, property, GLOBAL),
            Err(kAudioUnitErr_InvalidProperty),
            "{property}"
        );
    }
}

#[test]
fn a_change_of_the_host_s_protocol_notifies_the_listeners_of_both_protocols() {
    let changes = RefCell::new(Vec::new());
    let synth = TestHost::<Synth>::new();
    let (host, own) = (
        kAudioUnitProperty_HostMIDIProtocol,
        kAudioUnitProperty_AudioUnitMIDIProtocol,
    );
    listen(&synth, host, &changes);
    listen(&synth, own, &changes);
    assert_eq!(synth.set_host_protocol(MidiProtocol::Midi2), Ok(()));
    assert_eq!(synth.set_host_protocol(MidiProtocol::Midi2), Ok(()));
    assert_eq!(
        changes.take(),
        [(own, GLOBAL, 0), (host, GLOBAL, 0)],
        "once, for the change"
    );
}

/// Opens an instance of [`Relaying`] for a host of `protocol` that sets
/// `callbacks` through AudioToolbox, and initializes it.
fn relaying(protocol: Option<MidiProtocol>, callbacks: &[MidiOutCallback]) -> TestHost<Relaying> {
    let unit = TestHost::<Relaying>::new();
    if let Some(protocol) = protocol {
        assert_eq!(unit.set_host_protocol(protocol), Ok(()));
    }
    for &callback in callbacks {
        assert_eq!(unit.catch_midi_out(callback), Ok(()), "{callback:?}");
    }
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    unit
}

#[test]
fn a_midi_2_event_list_from_a_midi_2_host_reaches_the_processor_as_it_came() {
    let unit = relaying(Some(MidiProtocol::Midi2), &[]);
    let sent = [Event::new(3, NOTE_ON_2), Event::new(9, PER_NOTE)];
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &sent), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(packets(&read()), packets(&sent));
}

#[test]
fn a_midi_1_event_list_from_a_midi_1_host_reaches_the_processor_upgraded_as_before() {
    for protocol in [None, Some(MidiProtocol::Midi1)] {
        let unit = relaying(protocol, &[]);
        // A parameter number's address and both data entry bytes, which the
        // upgrade joins into one registered controller.
        let sent = [
            Event::new(3, NOTE_ON_1),
            Event::new(5, [0x20B0_6500, 0, 0, 0]),
            Event::new(5, [0x20B0_6402, 0, 0, 0]),
            Event::new(5, [0x20B0_0640, 0, 0, 0]),
            Event::new(5, [0x20B0_2603, 0, 0, 0]),
        ];
        assert_eq!(unit.midi_list(MidiProtocol::Midi1, &sent), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(packets(&read()), packets(&upgraded(&sent)), "{protocol:?}");
    }
}

/// Returns every UMP message of the event lists in `out`, at its frame, and
/// checks that each list is in `protocol`.
fn ump_out(out: &[MidiOut], protocol: MidiProtocol) -> Packets {
    out.iter()
        .flat_map(|out| match out {
            MidiOut::EventList {
                protocol: sent,
                events,
                ..
            } => {
                assert_eq!(*sent, protocol, "{out:?}");
                packets(events)
            }
            MidiOut::PacketList { .. } => panic!("an event list: {out:?}"),
        })
        .collect()
}

/// Returns every packet of the packet lists in `out`, at its frame.
fn bytes_out(out: &[MidiOut]) -> Vec<(u64, Vec<u8>)> {
    out.iter()
        .flat_map(|out| match out {
            MidiOut::PacketList { packets, .. } => packets.clone(),
            MidiOut::EventList { .. } => panic!("a packet list: {out:?}"),
        })
        .collect()
}

/// Returns the packets of a SysEx of `data` at `frame`.
fn sysex(frame: u32, data: &[u8]) -> Vec<Event> {
    let mut packets = Vec::new();
    SysEx7::packets(0, data, |words| packets.push(Event::new(frame, words)));
    packets
}

/// Returns `data` framed by 0xF0 and 0xF7, as MIDI 1.0's bytes carry it.
fn framed(data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xF0];
    bytes.extend(data);
    bytes.push(0xF7);
    bytes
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
fn a_midi_1_host_s_event_list_callback_gets_the_plugin_s_midi_downgraded() {
    let unit = relaying(Some(MidiProtocol::Midi1), &[MidiOutCallback::EventList]);
    send([Event::new(3, NOTE_ON_2), Event::new(9, PER_NOTE)]);
    assert!(unit.render(64, 2).is_ok());
    // The note-on's velocity loses its low bits, and the per-note
    // controller has no MIDI 1.0 message.
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi1),
        [(3, [0x2090_3C40, 0, 0, 0])]
    );
}

#[test]
fn a_host_that_sets_no_protocol_gets_midi_1_bytes_through_the_packet_list_callback() {
    let unit = relaying(None, &[MidiOutCallback::PacketList]);
    let data: Vec<u8> = (0..20).collect();
    send([Event::new(3, NOTE_ON_2), Event::new(5, PER_NOTE)]);
    send(sysex(7, &data));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        bytes_out(&unit.midi_out()),
        [(3, vec![0x90, 60, 0x40]), (7, framed(&data))]
    );
}

#[test]
fn a_callback_that_a_host_sets_after_initialize_gets_the_next_render_s_midi_out() {
    let unit = relaying(Some(MidiProtocol::Midi2), &[]);
    send([Event::new(0, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.catch_midi_out(MidiOutCallback::EventList), Ok(()));
    assert_eq!(unit.midi_out(), [], "the render before");
    send([Event::new(4, NOTE_ON_2)]);
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        ump_out(&unit.midi_out(), MidiProtocol::Midi2),
        [(4, NOTE_ON_2)]
    );
}

#[test]
fn the_component_s_own_event_list_callback_goes_first_and_its_packet_list_callback_goes_alone() {
    let unit = relaying(Some(MidiProtocol::Midi2), &[]);
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::PacketList, true),
        Ok(())
    );
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, true),
        Ok(())
    );
    let data: Vec<u8> = (0..20).collect();
    let mut sent = vec![Event::new(3, NOTE_ON_2), Event::new(5, PER_NOTE)];
    sent.extend(sysex(7, &data));
    send(sent.clone());
    assert!(unit.render(64, 2).is_ok());
    // One list, which the event list's block alone receives.
    let out = unit.midi_out();
    assert_eq!(out.len(), 1, "{out:?}");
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
    assert_eq!(out.len(), 1, "{out:?}");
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

#[test]
fn each_of_the_component_s_callbacks_gets_the_render_s_time_stamp_and_the_midi_out_in_time_order() {
    for callback in [MidiOutCallback::EventList, MidiOutCallback::PacketList] {
        let unit = relaying(Some(MidiProtocol::Midi2), &[]);
        assert_eq!(unit.set_midi_out_in_component(callback, true), Ok(()));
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
fn a_block_that_fills_a_list_goes_out_in_several_calls_and_loses_nothing() {
    let unit = relaying(None, &[]);
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, true),
        Ok(())
    );
    // Each registered controller downgrades to four MIDI 1.0 controllers, 16
    // bytes of a list each, so 2,048 take more than two lists of 64 KiB.
    let controller = |index: u32| Event::new(index / 64, [0x4020_0000 | (index & 0x7F), 0, 0, 0]);
    send((0..2048).map(controller));
    assert!(unit.render(64, 2).is_ok());
    let out = unit.midi_out();
    assert_eq!(out.len(), 3, "three calls");
    let sent = ump_out(&out, MidiProtocol::Midi1);
    assert_eq!(sent.len(), 4 * 2048);
    assert!(
        sent.windows(2).all(|pair| pair[0].0 <= pair[1].0),
        "in time order across the calls"
    );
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

    let synth = TestHost::<Synth>::new();
    for property in [
        info,
        kAudioUnitProperty_MIDIOutputCallback,
        kAudioUnitProperty_MIDIOutputEventListCallback,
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

/// The MUID of the initiator in the MIDI-CI tests.
fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// Returns a Discovery from [`daw`], as packets of the first group at frame
/// 0.
fn discovery() -> Vec<Event> {
    let message = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(Discovery {
            identity: Identity::default(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 0,
        }),
    );
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    sysex(0, &bytes)
}

/// Returns the data of each SysEx that `packets` carry whole.
fn joined(packets: &Packets) -> Vec<Vec<u8>> {
    let mut join = SysExJoin::with_room(4096);
    packets
        .iter()
        .filter_map(|&(offset, words)| {
            let whole = join.push(&Event::new(offset, words)).whole;
            whole.map(|message| message.data().to_vec())
        })
        .collect()
}

#[test]
fn midi_ci_s_replies_go_out_through_a_callback_from_a_plugin_that_sends_no_midi_of_its_own() {
    for (protocol, callback) in [
        (Some(MidiProtocol::Midi2), MidiOutCallback::EventList),
        (None, MidiOutCallback::PacketList),
    ] {
        let unit = TestHost::<Identified>::new();
        let info = kAudioUnitProperty_MIDIOutputCallbackInfo;
        assert_eq!(unit.info(info, GLOBAL, 0), Ok((8, false)), "an output");
        if let Some(protocol) = protocol {
            assert_eq!(unit.set_host_protocol(protocol), Ok(()));
        }
        assert_eq!(unit.catch_midi_out(callback), Ok(()));
        assert_eq!(unit.initialize(), Ok(()));
        let asked = protocol.unwrap_or(MidiProtocol::Midi1);
        assert_eq!(unit.midi_list(asked, &discovery()), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(
            seen(|seen| seen.heard.clone()),
            [],
            "taken out of the block"
        );
        unit.tick();
        assert!(unit.render(64, 2).is_ok());
        let out = unit.midi_out();
        let replies = match callback {
            MidiOutCallback::EventList => {
                let sent = ump_out(&out, MidiProtocol::Midi2);
                assert!(sent.iter().all(|&(frame, _)| frame == 0), "at frame 0");
                joined(&sent)
            }
            MidiOutCallback::PacketList => bytes_out(&out)
                .into_iter()
                .map(|(frame, bytes)| {
                    assert_eq!(frame, 0, "at frame 0");
                    bytes[1..bytes.len() - 1].to_vec()
                })
                .collect(),
        };
        assert_eq!(replies.len(), 1, "{callback:?}: {out:?}");
        let reply = Message::read(0, &replies[0]).expect("a reply");
        assert_eq!(reply.destination, daw(), "{callback:?}");
        assert!(
            matches!(reply.body, Body::DiscoveryReply { .. }),
            "{reply:?}"
        );
    }
}

#[test]
fn without_a_callback_midi_ci_reaches_the_processor_and_no_reply_goes_out() {
    let unit = TestHost::<Identified>::new();
    assert_eq!(unit.set_host_protocol(MidiProtocol::Midi2), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &discovery()), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    let heard = seen(|seen| seen.heard.clone());
    assert!(
        heard.len() == 1 && heard[0].1.starts_with("SysEx of"),
        "the Discovery, as any SysEx: {heard:?}"
    );
    unit.tick();
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), []);
}
