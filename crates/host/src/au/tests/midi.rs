//! MIDI 2.0 from the host, and MIDI-CI:
//!
//! - The protocol that the component reports for each value that a host sets,
//!   latched at `Initialize`, the notifications of its changes, and the
//!   component's own handling of the host's protocol, past AudioToolbox.
//! - The host's event lists in each protocol on their way to the processor,
//!   and on macOS 26.3 AudioToolbox's conversion of a MIDI 2.0 host's MIDI 1.0
//!   and its refusals of the output callbacks.
//! - MIDI-CI's replies through a callback, and MIDI-CI in the block without
//!   one. A burst of replies and a reply longer than the exporter's budget,
//!   which go out a budget a render, each reply that fits whole in one. The
//!   Discovery that follows an Invalidate MUID for the plugin's MUID, which
//!   goes out through the callback as a reply does. The Discovery that the
//!   plugin sends once, after its first render with a callback, and not
//!   while there is none.
//!
//! The plugins, the hosts and the helpers here serve the MIDI out's tests in
//! `midi/out.rs` too.

mod out;

use std::cell::RefCell;

use hapto_ump::{Event, EventList, SysEx7, SysExJoin, Upgrade};
use objc2_audio_toolbox::{
    kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidScope,
    kAudioUnitProperty_AudioUnitMIDIProtocol, kAudioUnitProperty_HostMIDIProtocol,
    kAudioUnitProperty_MIDIOutputCallbackInfo,
};
use objc2_core_audio_types::kAudio_UnimplementedError;

use super::{Effect, GLOBAL, INPUT, Player, Refused, Synth, Table, TestHost, listen, seen};
use crate::au::data::{InData, OutData};
use crate::au::protocol::MidiProtocol;
use crate::au::test_host::{MidiOut, MidiOutCallback};
use crate::ci::{Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileId};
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

/// An effect that takes MIDI on two groups and sends it back out.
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
        midi_groups: 2,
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

/// Returns the component's own result of `GetPropertyInfo` for `id` in
/// `scope`, which AudioToolbox may give in its place: the property's size,
/// and whether a host may set it.
fn own_info<P: Plugin>(unit: &TestHost<P>, id: u32, scope: u32) -> Result<(u32, bool), i32> {
    let info = unit.instance().property_info(unit.engine(), id, scope, 0)?;
    Ok((info.size, info.writable))
}

/// Returns the component's own result of `GetProperty` for the global
/// `i32` property `id`, which AudioToolbox may give in its place.
fn own_get<P: Plugin>(unit: &TestHost<P>, id: u32) -> Result<i32, i32> {
    let mut value = 0_i32;
    let data = std::ptr::NonNull::from(&mut value).cast();
    // SAFETY: the value lives through the call, and holds four bytes.
    let mut out = unsafe { OutData::new(data, 4) };
    unit.instance()
        .get_property(unit.engine(), id, GLOBAL, 0, &mut out)?;
    Ok(value)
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

/// Returns the protocol that `unit`'s component reports, past AudioToolbox
/// and through it, which must agree.
fn reported<P: Plugin>(unit: &TestHost<P>) -> MidiProtocol {
    let own = own_get(unit, kAudioUnitProperty_AudioUnitMIDIProtocol).expect("the protocol");
    let own = MidiProtocol::of(own).expect("a protocol");
    assert_eq!(unit.midi_protocol(), Ok(own), "through AudioToolbox");
    own
}

/// Sets the host's protocol to `id`, which may be any value, through
/// AudioToolbox.
fn set_host_id<P: Plugin>(unit: &TestHost<P>, id: i32) {
    let set = unit
        .handle()
        .set(kAudioUnitProperty_HostMIDIProtocol, GLOBAL, 0, &id);
    assert_eq!(set, Ok(()), "{id}");
}

#[test]
fn the_component_reports_the_protocol_that_the_host_set_last_and_latches_it_at_initialize() {
    let synth = TestHost::<Synth>::new();
    assert_eq!(reported(&synth), MidiProtocol::Midi1, "no host protocol");
    // A value other than MIDI 1.0 or MIDI 2.0 counts as no protocol.
    for (id, protocol) in [
        (1, MidiProtocol::Midi1),
        (2, MidiProtocol::Midi2),
        (3, MidiProtocol::Midi1),
        (2, MidiProtocol::Midi2),
        (0, MidiProtocol::Midi1),
        (-1, MidiProtocol::Midi1),
    ] {
        set_host_id(&synth, id);
        assert_eq!(reported(&synth), protocol, "{id}");
    }

    set_host_id(&synth, 2);
    assert_eq!(synth.initialize(), Ok(()));
    set_host_id(&synth, 1);
    assert_eq!(
        reported(&synth),
        MidiProtocol::Midi2,
        "latched at Initialize"
    );
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi1, "the value set last");
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi1, "latched again");

    // Past AudioToolbox, which hides this from a host, the component takes
    // every value, while initialized too, and refuses a read.
    let host_protocol = kAudioUnitProperty_HostMIDIProtocol;
    assert_eq!(own_info(&synth, host_protocol, GLOBAL), Ok((4, true)));
    assert_eq!(own_set(&synth, host_protocol, GLOBAL, &3_i32), Ok(()));
    assert_eq!(own_set(&synth, host_protocol, GLOBAL, &2_i32), Ok(()));
    assert_eq!(
        own_get(&synth, host_protocol),
        Err(kAudioUnitErr_InvalidProperty),
        "a host only sets it"
    );
    // On macOS 26.3, AudioToolbox handles a host's read itself, with the
    // value that the host set through it last.
    assert_eq!(synth.handle().get::<i32>(host_protocol, GLOBAL, 0), Ok(1));
    assert_eq!(
        own_info(&synth, host_protocol, INPUT),
        Err(kAudioUnitErr_InvalidScope)
    );
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(reported(&synth), MidiProtocol::Midi2);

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
fn a_change_of_the_reported_protocol_notifies_its_listeners() {
    let changes = RefCell::new(Vec::new());
    let synth = TestHost::<Synth>::new();
    let (host, own) = (
        kAudioUnitProperty_HostMIDIProtocol,
        kAudioUnitProperty_AudioUnitMIDIProtocol,
    );
    listen(&synth, host, &changes);
    listen(&synth, own, &changes);
    let heard = || -> Vec<u32> { changes.take().into_iter().map(|(id, ..)| id).collect() };
    set_host_id(&synth, 2);
    assert_eq!(heard(), [own, host], "both change");
    set_host_id(&synth, 2);
    assert_eq!(heard(), Vec::<u32>::new(), "neither changes");
    set_host_id(&synth, 3);
    assert_eq!(heard(), [own, host], "3 counts as no protocol");
    set_host_id(&synth, 0);
    assert_eq!(heard(), [host], "the reported protocol stays MIDI 1.0");

    assert_eq!(synth.initialize(), Ok(()));
    set_host_id(&synth, 2);
    assert_eq!(heard(), [host], "latched at Initialize");
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(heard(), [own], "the value set while initialized");
    assert_eq!(synth.initialize(), Ok(()));
    assert_eq!(synth.uninitialize(), Ok(()));
    assert_eq!(heard(), Vec::<u32>::new(), "no change");
}

#[test]
fn uninitialize_notifies_nothing_when_the_value_set_meanwhile_counts_as_the_same_protocol() {
    let changes = RefCell::new(Vec::new());
    let synth = TestHost::<Synth>::new();
    listen(&synth, kAudioUnitProperty_AudioUnitMIDIProtocol, &changes);
    let heard = || -> Vec<u32> { changes.take().into_iter().map(|(id, ..)| id).collect() };
    // Each value is set while the one before it is latched, and each counts
    // as MIDI 1.0: no protocol, 3, MIDI 1.0 itself and no protocol again.
    for id in [3, 1, 0] {
        assert_eq!(synth.initialize(), Ok(()));
        set_host_id(&synth, id);
        assert_eq!(synth.uninitialize(), Ok(()));
        assert_eq!(heard(), Vec::<u32>::new(), "{id}");
        assert_eq!(reported(&synth), MidiProtocol::Midi1, "{id}");
    }
}

/// Opens an instance of [`Relaying`] for a host of `protocol` that sets
/// `callbacks` through AudioToolbox, and initializes it.
fn relaying(protocol: Option<MidiProtocol>, callbacks: &[MidiOutCallback]) -> TestHost<Relaying> {
    let unit = TestHost::<Relaying>::new();
    if let Some(protocol) = protocol {
        assert_eq!(unit.set_host_protocol(protocol), Ok(()));
    }
    for &callback in callbacks {
        assert_eq!(unit.record_midi_out(callback), Ok(()), "{callback:?}");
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

/// A MIDI 1.0 parameter number's address and both of its data entry bytes,
/// at frame 5, which the engine's upgrade joins into one registered
/// controller.
const PARAMETER_1: [[u32; 4]; 4] = [
    [0x20B0_6500, 0, 0, 0],
    [0x20B0_6402, 0, 0, 0],
    [0x20B0_0640, 0, 0, 0],
    [0x20B0_2603, 0, 0, 0],
];

#[test]
fn a_midi_1_event_list_from_a_midi_1_host_reaches_the_processor_upgraded_as_before() {
    for protocol in [None, Some(MidiProtocol::Midi1)] {
        let unit = relaying(protocol, &[]);
        let mut sent = vec![Event::new(3, NOTE_ON_1)];
        sent.extend(PARAMETER_1.map(|words| Event::new(5, words)));
        assert_eq!(unit.midi_list(MidiProtocol::Midi1, &sent), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(packets(&read()), packets(&upgraded(&sent)), "{protocol:?}");
    }
}

#[test]
fn on_macos_26_3_a_midi_2_host_s_midi_1_reaches_the_processor_by_coremidi_s_rules() {
    let unit = relaying(Some(MidiProtocol::Midi2), &[]);
    // The parameter number's bytes, then a bank select and a program change.
    for message in [
        [0xB0, 101, 0],
        [0xB0, 100, 2],
        [0xB0, 6, 64],
        [0xB0, 38, 3],
        [0xB0, 0, 5],
        [0xC0, 7, 0],
    ] {
        assert_eq!(unit.midi(message, 4), Ok(()));
    }
    assert!(unit.render(64, 2).is_ok());
    // CoreMIDI sends a registered controller for each data entry byte, and
    // carries the bank in the program change alone, where the engine's
    // upgrade would send one controller and pass bank select on too.
    assert_eq!(
        packets(&read()),
        [
            (4, [0x4020_0002, 0x8000_0000, 0, 0]),
            (4, [0x4020_0002, 0x800C_0060, 0, 0]),
            (4, [0x40C0_0001, 0x0700_0500, 0, 0]),
        ]
    );
}

#[test]
fn on_macos_26_3_audiotoolbox_refuses_each_callback_from_a_host_of_the_other_kind() {
    let unimplemented = Err(Refused(kAudio_UnimplementedError));
    let unit = TestHost::<Relaying>::new();
    assert_eq!(
        unit.record_midi_out(MidiOutCallback::EventList),
        unimplemented,
        "the event list's from a host that set no protocol"
    );
    for protocol in [MidiProtocol::Midi1, MidiProtocol::Midi2] {
        let unit = TestHost::<Relaying>::new();
        assert_eq!(unit.set_host_protocol(protocol), Ok(()));
        assert_eq!(
            unit.record_midi_out(MidiOutCallback::PacketList),
            unimplemented,
            "the packet list's from a host that set {protocol:?}"
        );
        let unit = TestHost::<Relaying>::new();
        assert_eq!(unit.set_host_protocol(protocol), Ok(()));
        assert_eq!(unit.record_midi_out(MidiOutCallback::EventList), Ok(()));
        assert_eq!(
            unit.record_midi_out(MidiOutCallback::PacketList),
            Ok(()),
            "the packet list's after the event list's, {protocol:?}"
        );
    }
}

/// The MUID of the initiator in the MIDI-CI tests.
fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// Returns the packets of a SysEx of `data` at `frame`.
fn sysex(frame: u32, data: &[u8]) -> Vec<Event> {
    let mut packets = Vec::new();
    SysEx7::packets(0, data, |words| packets.push(Event::new(frame, words)));
    packets
}

/// Returns a Discovery from [`daw`], as packets of the first group at frame
/// 0.
fn discovery() -> Vec<Event> {
    discovery_from(daw())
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

/// Returns the MIDI-CI replies that `out` carries, each checked to go out at
/// frame 0.
fn replies(out: &[MidiOut]) -> Vec<Vec<u8>> {
    match out.first() {
        Some(MidiOut::EventList { protocol, .. }) => {
            let sent = ump_out(out, *protocol);
            assert!(sent.iter().all(|&(frame, _)| frame == 0), "at frame 0");
            joined(&sent)
        }
        Some(MidiOut::PacketList { .. }) => bytes_out(out)
            .into_iter()
            .map(|(frame, bytes)| {
                assert_eq!(frame, 0, "at frame 0");
                bytes[1..bytes.len() - 1].to_vec()
            })
            .collect(),
        None => Vec::new(),
    }
}

/// Checks that `replies` is one Reply to Discovery to [`daw`].
fn assert_one_discovery_reply(replies: &[Vec<u8>]) {
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = Message::read(0, &replies[0]).expect("a reply");
    assert_eq!(reply.destination, daw());
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{reply:?}"
    );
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
        assert_eq!(unit.record_midi_out(callback), Ok(()));
        assert_eq!(unit.initialize(), Ok(()));
        let protocol_sent = protocol.unwrap_or(MidiProtocol::Midi1);
        start(&unit, protocol_sent);
        assert_eq!(unit.midi_list(protocol_sent, &discovery()), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        assert_eq!(
            seen(|seen| seen.heard.clone()),
            [],
            "taken out of the block"
        );
        unit.tick();
        assert!(unit.render(64, 2).is_ok());
        assert_one_discovery_reply(&replies(&unit.midi_out()));
    }
}

/// Returns whether the processor of an [`Identified`] heard one SysEx since
/// the last call, and forgets what it heard.
fn heard_one_sysex() -> bool {
    let heard = seen(|seen| std::mem::take(&mut seen.heard));
    heard.len() == 1 && heard[0].1.starts_with("SysEx of")
}

#[test]
fn without_a_callback_midi_ci_reaches_the_processor_and_no_reply_goes_out() {
    let unit = TestHost::<Identified>::new();
    assert_eq!(unit.set_host_protocol(MidiProtocol::Midi2), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &discovery()), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert!(heard_one_sysex(), "the Discovery, as any SysEx");
    unit.tick();
    // A callback set now gets no reply to the Discovery that the processor
    // received, and one to the next.
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, true),
        Ok(())
    );
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), [], "no reply to the first Discovery");
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &discovery()), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    unit.tick();
    assert!(unit.render(64, 2).is_ok());
    // The first tick after a render with a callback also sends the
    // Discovery that the plugin sends when it starts, after the reply.
    let sent = replies(&unit.midi_out());
    let Some((last, rest)) = sent.split_last() else {
        panic!("the reply and the plugin's Discovery");
    };
    assert_one_discovery_reply(rest);
    let announced = Message::read(0, last).expect("a Discovery");
    assert!(
        matches!(announced.body, Body::Discovery(_)),
        "{announced:?}"
    );
    assert_eq!(announced.destination, Muid::BROADCAST);
}

#[test]
fn once_its_callbacks_are_cleared_in_the_component_midi_ci_reaches_the_processor_again() {
    let unit = TestHost::<Identified>::new();
    assert_eq!(unit.set_host_protocol(MidiProtocol::Midi2), Ok(()));
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, true),
        Ok(())
    );
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &discovery()), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(
        seen(|seen| seen.heard.clone()),
        [],
        "taken out of the block"
    );
    assert_eq!(
        unit.set_midi_out_in_component(MidiOutCallback::EventList, false),
        Ok(())
    );
    assert_eq!(unit.midi_list(MidiProtocol::Midi2, &discovery()), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert!(heard_one_sysex(), "the second Discovery, as any SysEx");
}

/// The Piano Profile, which a [`Detailed`] plugin offers.
const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

/// The Piano Profile's details at target `0x40` in a [`Detailed`] plugin,
/// whose reply takes more packets than the exporter's budget.
fn long_details() -> Vec<u8> {
    (0..1000_u32).map(|index| (index % 128) as u8).collect()
}

/// An [`Identified`] instrument that offers the Piano Profile on its function
/// block, with long details.
struct Detailed {
    parts: Parts,
}

impl Plugin for Detailed {
    const INFO: PluginInfo = PluginInfo {
        name: "Detailed",
        id: "dev.hapto.au.detailed",
        au_codes: AuCodes {
            subtype: *b"dtld",
            manufacturer: *b"Hapt",
        },
        ..Identified::INFO
    };
    const MIDI_CI: Option<Identity> = Identified::MIDI_CI;
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = super::Seen::default());
        Detailed { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::function_block(PIANO, true));
    }

    fn profile_details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        let ours = offer.profile == PIANO && target == 0x40;
        if ours {
            reply.extend(long_details());
        }
        ours
    }
}

/// The hosts of the budget's tests: a host's protocol, the callback that it
/// sets, and whether it sets it in the component itself, past AudioToolbox.
const REPLYING: [(Option<MidiProtocol>, MidiOutCallback, bool); 4] = [
    (Some(MidiProtocol::Midi2), MidiOutCallback::EventList, false),
    (Some(MidiProtocol::Midi1), MidiOutCallback::EventList, false),
    (None, MidiOutCallback::PacketList, false),
    (None, MidiOutCallback::PacketList, true),
];

/// Opens an instance of `P` for a host of `protocol` that sets `callback`,
/// through AudioToolbox or `in_component`, and initializes it.
fn opened<P: Plugin>(
    (protocol, callback, in_component): (Option<MidiProtocol>, MidiOutCallback, bool),
) -> TestHost<P> {
    let unit = TestHost::<P>::new();
    if let Some(protocol) = protocol {
        assert_eq!(unit.set_host_protocol(protocol), Ok(()));
    }
    if in_component {
        assert_eq!(unit.set_midi_out_in_component(callback, true), Ok(()));
    } else {
        assert_eq!(unit.record_midi_out(callback), Ok(()));
    }
    assert_eq!(unit.initialize(), Ok(()));
    unit
}

/// Renders, ticks and renders again, which sends the Discovery that the
/// plugin sends when it starts. Checks that the render sent that alone, in
/// `protocol`, and returns the MUID that it came from.
fn start<P: Plugin>(unit: &TestHost<P>, protocol: MidiProtocol) -> Muid {
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.midi_out(), [], "nothing before the tick");
    unit.tick();
    assert!(unit.render(64, 2).is_ok());
    let sent = sysex_out(&unit.midi_out(), protocol);
    let [announced] = sent.as_slice() else {
        panic!("the plugin's Discovery alone: {sent:?}");
    };
    let announced = Message::read(0, announced).expect("a Discovery");
    assert!(
        matches!(announced.body, Body::Discovery(_)),
        "{announced:?}"
    );
    assert_eq!(announced.destination, Muid::BROADCAST);
    announced.source
}

/// Opens an instance as [`opened`] does, and plays it until it has sent the
/// Discovery that it sends when it starts.
fn replying<P: Plugin>(case: (Option<MidiProtocol>, MidiOutCallback, bool)) -> TestHost<P> {
    let unit = opened::<P>(case);
    start(&unit, case.0.unwrap_or(MidiProtocol::Midi1));
    unit
}

/// Returns the packets of `message` on the first group at frame 0.
fn message_packets(message: &Message<'_>) -> Vec<Event> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    sysex(0, &bytes)
}

/// Returns a Discovery from the initiator whose MUID is `from`, as packets
/// of the first group at frame 0.
fn discovery_from(from: Muid) -> Vec<Event> {
    message_packets(&Message::new(
        0,
        Address::FunctionBlock,
        from,
        Muid::BROADCAST,
        Body::Discovery(Discovery {
            identity: Identity::default(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 0,
        }),
    ))
}

/// Renders `count` times, and returns what each render sent.
fn renders<P: Plugin>(unit: &TestHost<P>, count: usize) -> Vec<Vec<MidiOut>> {
    (0..count)
        .map(|_| {
            assert!(unit.render(64, 2).is_ok());
            unit.midi_out()
        })
        .collect()
}

/// Returns how many SysEx7 packets the event lists in `out` hold.
fn sysex7_packets(out: &[MidiOut]) -> usize {
    out.iter()
        .map(|out| match out {
            MidiOut::EventList { events, .. } => events
                .iter()
                .filter(|event| event.sysex7().is_some())
                .count(),
            MidiOut::PacketList { .. } => 0,
        })
        .sum()
}

/// Returns the data of each SysEx that `out` carries whole, joined across
/// its lists and their packets, each checked to go out at frame 0. Its event
/// lists are in `protocol`.
fn sysex_out(out: &[MidiOut], protocol: MidiProtocol) -> Vec<Vec<u8>> {
    match out.first() {
        Some(MidiOut::EventList { .. }) => {
            let sent = ump_out(out, protocol);
            assert!(sent.iter().all(|&(frame, _)| frame == 0), "at frame 0");
            joined(&sent)
        }
        Some(MidiOut::PacketList { .. }) => {
            let sent = bytes_out(out);
            assert!(sent.iter().all(|&(frame, _)| frame == 0), "at frame 0");
            let mut whole = Vec::new();
            let mut under_way: Option<Vec<u8>> = None;
            for &byte in sent.iter().flat_map(|(_, bytes)| bytes) {
                match byte {
                    0xF0 => under_way = Some(Vec::new()),
                    0xF7 => whole.extend(under_way.take()),
                    _ => under_way.iter_mut().for_each(|data| data.push(byte)),
                }
            }
            whole
        }
        None => Vec::new(),
    }
}

#[test]
fn a_burst_of_replies_goes_out_96_packets_a_render_and_each_reply_whole_in_one() {
    let initiators: Vec<Muid> = (1..=30)
        .map(|index| Muid::new(0x0A1B_2C00 + index).expect("28 bits"))
        .collect();
    let burst: Vec<Event> = initiators
        .iter()
        .copied()
        .flat_map(discovery_from)
        .collect();
    for case in REPLYING {
        let unit = replying::<Identified>(case);
        let protocol = case.0.unwrap_or(MidiProtocol::Midi1);
        assert_eq!(unit.midi_list(protocol, &burst), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        unit.tick();
        let renders = renders(&unit, 3);
        // Sixteen Replies to Discovery, of six packets each, fill the budget,
        // and the next render sends the other 14.
        let replies: Vec<Vec<Vec<u8>>> =
            renders.iter().map(|out| sysex_out(out, protocol)).collect();
        let counts: Vec<usize> = replies.iter().map(Vec::len).collect();
        assert_eq!(counts, [16, 14, 0], "{case:?}");
        if case.1 == MidiOutCallback::EventList {
            let packets: Vec<usize> = renders.iter().map(|out| sysex7_packets(out)).collect();
            assert_eq!(packets, [96, 84, 0], "{case:?}");
        }
        let destinations: Vec<Muid> = replies
            .iter()
            .flatten()
            .map(|reply| Message::read(0, reply).expect("a reply").destination)
            .collect();
        assert_eq!(destinations, initiators, "{case:?}");
        assert_eq!(unit.midi_out_lost(), 0, "{case:?}");
    }
}

#[test]
fn the_discovery_after_an_invalidate_muid_goes_out_through_the_callback() {
    for case in REPLYING {
        let unit = replying::<Identified>(case);
        let protocol = case.0.unwrap_or(MidiProtocol::Midi1);
        assert_eq!(unit.midi_list(protocol, &discovery()), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        unit.tick();
        assert!(unit.render(64, 2).is_ok());
        let old = sysex_out(&unit.midi_out(), protocol)
            .iter()
            .find_map(|reply| {
                let reply = Message::read(0, reply).ok()?;
                matches!(reply.body, Body::DiscoveryReply { .. }).then_some(reply.source)
            })
            .expect("a Reply to Discovery");
        let invalidate = Message::new(
            0,
            Address::FunctionBlock,
            daw(),
            Muid::BROADCAST,
            Body::InvalidateMuid { target: old },
        );
        assert_eq!(
            unit.midi_list(protocol, &message_packets(&invalidate)),
            Ok(())
        );
        assert!(unit.render(64, 2).is_ok());
        unit.tick();
        let sent = sysex_out(&renders(&unit, 2).concat(), protocol);
        assert_eq!(sent.len(), 1, "{case:?}");
        let discovery = Message::read(0, &sent[0]).expect("a Discovery");
        assert_eq!(discovery.destination, Muid::BROADCAST, "{case:?}");
        assert_ne!(discovery.source, old, "{case:?}");
        assert!(
            matches!(discovery.body, Body::Discovery(_)),
            "{case:?}: {discovery:?}"
        );
    }
}

#[test]
fn the_plugin_announces_itself_through_the_callback_once_after_its_first_render() {
    for case in REPLYING {
        let unit = opened::<Identified>(case);
        let protocol = case.0.unwrap_or(MidiProtocol::Midi1);
        let announced = start(&unit, protocol);
        // The plugin replies from the MUID that it announced.
        assert_eq!(unit.midi_list(protocol, &discovery()), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        unit.tick();
        let sent = sysex_out(&renders(&unit, 2).concat(), protocol);
        assert_one_discovery_reply(&sent);
        let reply = Message::read(0, &sent[0]).expect("a reply");
        assert_eq!(reply.source, announced, "{case:?}");
        // No later tick announces it again.
        unit.tick();
        let later = sysex_out(&renders(&unit, 2).concat(), protocol);
        assert!(later.is_empty(), "{case:?}: {later:?}");
    }
}

#[test]
fn a_reply_longer_than_the_budget_goes_out_over_two_renders_and_reads_back_whole() {
    let data = long_details();
    let details = Body::DetailsReply {
        profile: PIANO,
        target: 0x40,
        data: &data,
    };
    for case in REPLYING {
        let unit = replying::<Detailed>(case);
        let protocol = case.0.unwrap_or(MidiProtocol::Midi1);
        assert_eq!(unit.midi_list(protocol, &discovery()), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        unit.tick();
        assert!(unit.render(64, 2).is_ok());
        let muid = sysex_out(&unit.midi_out(), protocol)
            .iter()
            .find_map(|reply| {
                let reply = Message::read(0, reply).ok()?;
                matches!(reply.body, Body::DiscoveryReply { .. }).then_some(reply.source)
            })
            .expect("a Reply to Discovery");
        let inquiry = Body::DetailsInquiry {
            profile: PIANO,
            target: 0x40,
        };
        let inquiry = Message::new(0, Address::FunctionBlock, daw(), muid, inquiry);
        assert_eq!(unit.midi_list(protocol, &message_packets(&inquiry)), Ok(()));
        assert!(unit.render(64, 2).is_ok());
        unit.tick();
        let renders = renders(&unit, 3);
        if case.1 == MidiOutCallback::EventList {
            let reply = Message::new(0, Address::FunctionBlock, muid, daw(), details);
            let length = message_packets(&reply).len();
            let packets: Vec<usize> = renders.iter().map(|out| sysex7_packets(out)).collect();
            assert_eq!(packets, [96, length - 96, 0], "{case:?}");
        }
        let replies = sysex_out(&renders.concat(), protocol);
        assert_eq!(replies.len(), 1, "{case:?}");
        let reply = Message::read(0, &replies[0]).expect("a reply");
        assert_eq!(
            (reply.destination, reply.body),
            (daw(), details),
            "{case:?}"
        );
        assert_eq!(unit.midi_out_lost(), 0, "{case:?}");
    }
}
