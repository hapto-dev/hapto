//! MIDI-CI through the C interface, for a plugin that names an identity and
//! one that doesn't:
//! - The processor receives a Set Profile On or Off at its frame, and each
//!   change that the plugin makes itself before `process`, in the first
//!   block after the tick that read it, and each only once.
//! - The replies leave a plugin that sends no MIDI of its own, at frame 0,
//!   and the JUCE settings declare that it sends MIDI. In a release build,
//!   what its processor sends is dropped.
//! - A plugin without an identity receives MIDI-CI as any SysEx, and the
//!   engine replies to none of it. A plugin with an identity receives every
//!   other SysEx, and so does one whose host doesn't set `HAPTO_MIDI_CI`.
//! - A change of channels, the plugin's own included, and a profile that the
//!   plugin removes reach the processor. A new processor receives none of the
//!   old one's changes, which the old one took at the request's frame, and
//!   the reports still go out.
//! - Details and Profile Specific Data reach the plugin.
//! - A block returns `HAPTO_STATUS_CONTINUE` until its MIDI-CI's replies go
//!   out, whatever the processor returns.
//! - The C interface sets no budget for the replies, so one block sends a
//!   burst of them whole.
//! - A panic in a profile method is a fault, and the host is still told what
//!   the tick did.
//! - MIDI-CI past the inbox's room is dropped, the replies past their
//!   queue's room go out at the next ticks, and the next message is read.
//! - A message split across two blocks is read, two offers at one place
//!   reach the processor as the first, and a reply past 4,096 bytes goes out
//!   as a NAK.
//! - A plugin with an identity that takes no MIDI takes no part in MIDI-CI.
//! - A SysEx that passes the processor's own room, beside the replies' room,
//!   goes out whole or not at all.
//! - An Invalidate MUID for the plugin's MUID gets a Discovery from its new
//!   MUID to every device, at frame 0 of the block after the tick, and the
//!   Reply to Discovery that comes back gets nothing.
//! - The plugin sends a Discovery from its MUID to every device once, at
//!   frame 0 of the block after the first tick that follows a block whose
//!   host sets `HAPTO_MIDI_CI`, after the replies to that block's MIDI-CI.
//!   The block before that tick may not sleep. Blocks without the flag,
//!   later ticks and an activation send none.
//! - A plugin that lists the Default Control Change Mapping Profile as off
//!   while the user has reassigned one of its controllers sends one Disabled
//!   Report once learn maps the controller, refuses a Set Profile On with the
//!   same report, and sends an Enabled Report once the mapping goes. Nothing
//!   but the tick after the change is needed. One that shares a controller
//!   while the profile is on grants the request if it hands learn the new
//!   list in `set_profile`.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};

use hapto_ci::profiles::cc_map;
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
};
use hapto_host::cabi::{
    HaptoPacket, HostCall, MidiBlock, STATUS_CONTINUE, STATUS_SLEEP, TestHost, juce_settings,
};
use hapto_host::layout::Width;
use hapto_host::midi::{Channel, Group};
use hapto_host::{
    AuCodes, Block, Category, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_learn::{Config, Control, Learn, Mapping, Remap, SharedControllers, Source, Takes};
use hapto_params::{Declarer, Float, FloatDecl, ParamId, Params};
use hapto_ump::{Event, SysEx7, SysExJoin};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;

const INFO: PluginInfo = PluginInfo {
    name: "Profiled",
    vendor: "Hapto",
    url: "",
    email: "",
    description: "",
    version: "0.1.0",
    id: "dev.hapto.profiled",
    vst3_class_id: [0; 16],
    au_codes: AuCodes {
        subtype: *b"Prfl",
        manufacturer: *b"Hapt",
    },
    category: Category::Instrument,
    features: &[],
    layouts: &[],
    midi_input: true,
    midi_output: false,
    midi_groups: 1,
    note_controllers: &[],
    registered_controllers: &[],
};

const IDENTITY: Option<Identity> = Some(Identity {
    manufacturer: [0x7D, 0, 0],
    family: 1,
    model: 1,
    revision: [0, 1, 0, 0],
});

/// What a [`Records`] processor had of the Piano Profile when `process`
/// last ran: 0 before anything, then 1 for off and 2 for on.
static RECEIVED: AtomicU32 = AtomicU32::new(0);
/// How many changes a [`Records`] processor has received.
static CHANGES: AtomicU32 = AtomicU32::new(0);
/// Set to have a [`Profiled`] plugin turn its profile on in its next idle.
static TURN_ON: AtomicBool = AtomicBool::new(false);

/// A piano that offers the Piano Profile and sends no MIDI of its own.
struct Profiled {
    on: bool,
}

impl Plugin for Profiled {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Records;

    fn new(_: (), _: Parts) -> Self {
        Profiled { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Records {
        Records { piano: 0 }
    }

    fn idle(&mut self) {
        if TURN_ON.swap(false, Ordering::Relaxed) {
            self.on = true;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.on = change.on;
    }
}

/// Keeps what it receives of the Piano Profile, and stores it in
/// [`RECEIVED`] from `process`, so a test reads what `process` had.
struct Records {
    piano: u32,
}

impl Processor for Records {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, _: Block<'_, Self::Layout>) -> Status {
        RECEIVED.store(self.piano, Ordering::Relaxed);
        Status::Continue
    }

    fn profile(&mut self, offer: &Offer) {
        CHANGES.fetch_add(1, Ordering::Relaxed);
        if offer.profile == PIANO {
            self.piano = 1 + u32::from(offer.on);
        }
    }
}

/// A plugin without an identity, which sends back the MIDI that it receives.
struct Plain;

impl Plugin for Plain {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.plain",
        midi_output: true,
        ..INFO
    };
    type Params = ();
    type Processor = Echo;

    fn new(_: (), _: Parts) -> Self {
        Plain
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }
}

struct Echo;

impl Processor for Echo {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let mut out = block.midi_out;
        out.thru(block.midi);
        Status::Continue
    }
}

/// A plugin without an identity that sends no MIDI.
struct Quiet;

impl Plugin for Quiet {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.quiet",
        ..INFO
    };
    type Params = ();
    type Processor = Echo;

    fn new(_: (), _: Parts) -> Self {
        Quiet
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }
}

/// How many changes a [`Deaf`] plugin's processor has received.
static DEAF_CHANGES: AtomicU32 = AtomicU32::new(0);

/// A plugin with an identity that takes no MIDI, and turns its profile on in
/// its first idle.
struct Deaf {
    on: bool,
}

impl Plugin for Deaf {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.deaf",
        midi_input: false,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Counts;

    fn new(_: (), _: Parts) -> Self {
        Deaf { on: false }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Counts {
        Counts
    }

    fn idle(&mut self) {
        self.on = true;
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }
}

struct Counts;

impl Processor for Counts {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, _: Block<'_, Self::Layout>) -> Status {
        Status::Continue
    }

    fn profile(&mut self, _: &Offer) {
        DEAF_CHANGES.fetch_add(1, Ordering::Relaxed);
    }
}

/// Returns the packets of a message from the initiator.
fn packets(message: &Message<'_>) -> Vec<HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| {
        packets.push(HaptoPacket { frame: 0, words })
    });
    packets
}

/// Plays one block with `midi_in` and returns its status and what came out.
fn play_status<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> (u32, Vec<HaptoPacket>) {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let mut out = vec![HaptoPacket::NONE; 4096];
    let midi = MidiBlock {
        midi_in,
        midi_out: &mut out,
        midi_1_out: false,
        midi_in_dropped: 0,
    };
    let (status, sent) = host.process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
    (status, out[..sent].to_vec())
}

/// Plays one block with `midi_in` and returns what came out.
fn play<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<HaptoPacket> {
    play_status(host, midi_in).1
}

fn words(packets: &[HaptoPacket]) -> Vec<[u32; 4]> {
    packets.iter().map(|packet| packet.words).collect()
}

/// Returns the whole SysEx in `packets`, each as bytes.
fn joined(packets: &[HaptoPacket]) -> Vec<Vec<u8>> {
    let mut join = SysExJoin::with_room(4096);
    packets
        .iter()
        .filter_map(|packet| {
            let whole = join.push(&Event::new(packet.frame, packet.words)).whole;
            whole.map(|message| message.data().to_vec())
        })
        .collect()
}

fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

fn discovery() -> Message<'static> {
    discovery_from(daw())
}

/// Plays a block that carries MIDI-CI, the tick after it, and the block that
/// sends the Discovery that the plugin sends when it starts. Checks that the
/// block sends that alone, and returns the MUID that it came from.
fn start<P: Plugin>(host: &TestHost<P>) -> Muid {
    assert!(play(host, &[]).is_empty(), "nothing before the tick");
    host.idle();
    let sent = joined(&play(host, &[]));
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

/// Returns a Discovery from the initiator whose MUID is `from`.
fn discovery_from(from: Muid) -> Message<'static> {
    let asking = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    Message::new(
        0,
        Address::FunctionBlock,
        from,
        Muid::BROADCAST,
        Body::Discovery(asking),
    )
}

#[test]
fn the_processor_receives_each_change_before_process_and_the_replies_leave_a_plugin_that_sends_no_midi()
 {
    let host = TestHost::<Profiled>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let started = start(&host);
    assert!(play(&host, &packets(&discovery())).is_empty());
    host.idle();
    let out = play(&host, &[]);
    assert!(out.iter().all(|packet| packet.frame == 0));
    let replies = joined(&out);
    let reply = Message::read(0, &replies[0]).expect("a reply");
    let Body::DiscoveryReply { device, .. } = reply.body else {
        panic!("not a Reply to Discovery: {reply:?}");
    };
    assert_eq!(device.max_sysex, 4096);
    let piano = reply.source;
    assert_eq!(piano, started);
    // An activation's processor reads the profile's state from the plugin.
    assert_eq!(RECEIVED.load(Ordering::Relaxed), 0);

    let off = Message::new(
        0,
        Address::Channel(0),
        daw(),
        piano,
        Body::SetProfileOff { profile: PIANO },
    );
    play(&host, &packets(&off));
    assert_eq!(
        RECEIVED.load(Ordering::Relaxed),
        1,
        "off, at the request's frame"
    );
    host.idle();
    let out = play(&host, &[]);
    assert_eq!(RECEIVED.load(Ordering::Relaxed), 1, "and not again");
    let reports = joined(&out);
    let report = Message::read(0, &reports[0]).expect("a report");
    assert_eq!(
        report.body,
        Body::ProfileDisabled {
            profile: PIANO,
            channels: 1,
        }
    );
    play(&host, &[]);
    assert_eq!(CHANGES.load(Ordering::Relaxed), 1, "received once");

    // The plugin turns it on itself, as a change of program might.
    TURN_ON.store(true, Ordering::Relaxed);
    host.idle();
    let out = play(&host, &[]);
    assert_eq!(
        RECEIVED.load(Ordering::Relaxed),
        2,
        "on, in that block's process"
    );
    let reports = joined(&out);
    let report = Message::read(0, &reports[0]).expect("a report");
    assert!(matches!(
        report.body,
        Body::ProfileEnabled { profile: PIANO, .. }
    ));
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_plugin_without_an_identity_receives_midi_ci_as_any_sysex() {
    let host = TestHost::<Plain>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let sent = packets(&discovery());
    let echoed = play(&host, &sent);
    assert_eq!(
        words(&echoed),
        words(&sent),
        "the processor receives it and sends it back"
    );
    host.idle();
    assert!(play(&host, &[]).is_empty(), "no reply");
}

#[test]
fn the_juce_settings_declare_midi_out_for_a_plugin_with_an_identity_that_takes_midi() {
    let settings = juce_settings::<Profiled>("tests/midi_ci.rs");
    assert!(settings.contains("set(HAPTO_PLUGIN_MIDI_OUTPUT TRUE)"));
    for settings in [
        juce_settings::<Quiet>("tests/midi_ci.rs"),
        juce_settings::<Deaf>("tests/midi_ci.rs"),
    ] {
        assert!(settings.contains("set(HAPTO_PLUGIN_MIDI_OUTPUT FALSE)"));
    }
}

#[test]
fn a_plugin_with_an_identity_that_takes_no_midi_takes_no_part_in_midi_ci() {
    let host = TestHost::<Deaf>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    host.idle();
    assert!(play(&host, &[]).is_empty());
    assert_eq!(DEAF_CHANGES.load(Ordering::Relaxed), 0);
}

/// One slot for each test of a [`Flexible`] plugin.
const SLOTS: usize = 15;

/// What each [`Flexible`] processor received last of the Piano Profile and
/// of MPE: 0 before anything, else 1, then the channels times 2, plus 1 when
/// on.
static PIANO_RECEIVED: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];
static MPE_RECEIVED: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];
/// Set to have a [`Flexible`] plugin remove its Piano Profile in its next
/// idle.
static REMOVE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have a [`Flexible`] plugin give MPE this many channels in its next
/// idle.
static RECOUNT: [AtomicU16; SLOTS] = [const { AtomicU16::new(0) }; SLOTS];
/// Set to have a [`Flexible`] plugin's `profiles` panic.
static PANIC: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Each [`Flexible`] plugin's latency.
static LATENCY: [AtomicU32; SLOTS] = [const { AtomicU32::new(0) }; SLOTS];
/// Set to have a [`Flexible`] plugin list its Piano Profile twice, the
/// second time with the opposite state.
static TWICE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];

/// Returns what a processor stores for `offer`.
fn received(offer: &Offer) -> u32 {
    1 + u32::from(offer.channels) * 2 + u32::from(offer.on)
}

/// The Piano Profile's details at target `0x40` in a [`Flexible`] plugin.
const DETAILS: [u8; 3] = [1, 2, 3];

/// A plugin with an identity that offers the Piano Profile on channel 1 and
/// MPE on channel 2 for up to 16 channels, and whose processor sends back the
/// MIDI that it receives, returns `Status::Sleep`, and keeps what it receives
/// of the profiles in slot `N`.
struct Flexible<const N: usize> {
    piano: Option<bool>,
    mpe: Offer,
}

impl<const N: usize> Plugin for Flexible<N> {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.flexible",
        midi_output: true,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = FlexibleRecords<N>;

    fn new(_: (), _: Parts) -> Self {
        Flexible {
            piano: Some(true),
            mpe: Offer {
                max_channels: 16,
                ..Offer::channel(MPE, 0, 1, false)
            },
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> FlexibleRecords<N> {
        FlexibleRecords
    }

    fn latency(&self) -> u32 {
        LATENCY[N].load(Ordering::Relaxed)
    }

    fn idle(&mut self) {
        if REMOVE[N].swap(false, Ordering::Relaxed) {
            self.piano = None;
        }
        let channels = RECOUNT[N].swap(0, Ordering::Relaxed);
        if channels > 0 {
            self.mpe.channels = channels;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        assert!(
            !PANIC[N].load(Ordering::Relaxed),
            "a mistake in the plugin's profiles"
        );
        if let Some(on) = self.piano {
            offers.push(Offer::channel(PIANO, 0, 0, on));
            if TWICE[N].load(Ordering::Relaxed) {
                offers.push(Offer::channel(PIANO, 0, 0, !on));
            }
        }
        offers.push(self.mpe);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if change.offer.profile == PIANO {
            self.piano = Some(change.on);
        } else {
            self.mpe.on = change.on;
            self.mpe.channels = change.channels.clamp(1, 16);
        }
    }

    fn profile_details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        match (offer.profile == PIANO, target) {
            (true, 0x40) => reply.extend_from_slice(&DETAILS),
            // Past the 4,096 bytes of a reply, and within the queue's room.
            (true, 0x41) => reply.resize(5000, 0),
            _ => return false,
        }
        true
    }

    fn profile_data(&mut self, _: &Offer, data: &[u8], _: Muid, reply: &mut Vec<u8>) {
        reply.extend(data.iter().rev());
    }
}

struct FlexibleRecords<const N: usize>;

impl<const N: usize> Processor for FlexibleRecords<N> {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let mut out = block.midi_out;
        out.thru(block.midi);
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        let slot = if offer.profile == PIANO {
            &PIANO_RECEIVED[N]
        } else {
            &MPE_RECEIVED[N]
        };
        slot.store(received(offer), Ordering::Relaxed);
    }
}

/// Returns a running host of `Flexible<N>` that has sent its Discovery and
/// replied to the initiator's, and the MUID of its responder.
fn flexible<const N: usize>() -> (TestHost<Flexible<N>>, Muid) {
    let host = TestHost::<Flexible<N>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let started = start(&host);
    play(&host, &packets(&discovery()));
    host.idle();
    let replies = joined(&play(&host, &[]));
    let reply = Message::read(0, &replies[0]).expect("a reply");
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{reply:?}"
    );
    assert_eq!(reply.source, started);
    (host, reply.source)
}

/// Sends `body` from the initiator to `to` at `address`, ticks, and returns
/// what the next block sent.
fn request<P: Plugin>(
    host: &TestHost<P>,
    to: Muid,
    address: Address,
    body: Body<'_>,
) -> Vec<Vec<u8>> {
    play(host, &packets(&Message::new(0, address, daw(), to, body)));
    host.idle();
    joined(&play(host, &[]))
}

/// Returns the body of the first message in `replies`.
fn first(replies: &[Vec<u8>]) -> Body<'_> {
    Message::read(0, &replies[0]).expect("a message").body
}

#[test]
fn an_invalidate_muid_for_the_plugin_gets_a_discovery_from_its_new_muid() {
    let (host, piano) = flexible::<12>();
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target: piano },
    );
    assert!(play(&host, &packets(&invalidate)).is_empty(), "taken");
    host.idle();
    let out = play(&host, &[]);
    assert!(out.iter().all(|packet| packet.frame == 0));
    let sent = joined(&out);
    assert_eq!(sent.len(), 1, "{sent:?}");
    let discovery = Message::read(0, &sent[0]).expect("a Discovery");
    let Body::Discovery(device) = discovery.body else {
        panic!("not a Discovery: {discovery:?}");
    };
    assert_eq!(discovery.destination, Muid::BROADCAST);
    assert_ne!(discovery.source, piano);
    assert_eq!(
        (Some(device.identity), device.max_sysex, device.output_path),
        (IDENTITY, 4096, 0)
    );
    // The initiator's Reply to Discovery gets nothing, and the new MUID
    // replies to the next inquiry.
    let back = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        discovery.source,
        Body::DiscoveryReply {
            device: Discovery {
                identity: Identity::default(),
                categories: Categories::PROFILES,
                max_sysex: 4096,
                output_path: 0,
            },
            function_block: None,
        },
    );
    assert!(play(&host, &packets(&back)).is_empty(), "taken");
    host.idle();
    assert!(play(&host, &[]).is_empty(), "no NAK");
    let replies = request(
        &host,
        discovery.source,
        Address::Channel(0),
        Body::ProfileInquiry,
    );
    assert!(matches!(first(&replies), Body::ProfileReply { .. }));
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_plugin_announces_itself_once_after_its_first_block_that_carries_midi_ci() {
    let host = TestHost::<Flexible<13>>::new();
    host.set_midi_ci(false);
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    // Blocks whose host passes no MIDI-CI give the Discovery nowhere to go,
    // and may sleep.
    for _ in 0..2 {
        let (status, out) = play_status(&host, &[]);
        assert_eq!((status, out.len()), (STATUS_SLEEP, 0));
        host.idle();
    }
    host.set_midi_ci(true);
    // The first block that carries MIDI-CI may not sleep before the tick has
    // made the Discovery.
    let (status, out) = play_status(&host, &[]);
    assert!(out.is_empty(), "not before the tick");
    assert_eq!(status, STATUS_CONTINUE);
    host.idle();
    let (status, out) = play_status(&host, &[]);
    assert!(out.iter().all(|packet| packet.frame == 0));
    assert_eq!(status, STATUS_SLEEP, "it went out");
    let sent = joined(&out);
    let [announced] = sent.as_slice() else {
        panic!("one message: {sent:?}");
    };
    let announced = Message::read(0, announced).expect("a Discovery");
    let Body::Discovery(device) = announced.body else {
        panic!("not a Discovery: {announced:?}");
    };
    assert_eq!(
        (announced.address, announced.destination),
        (Address::FunctionBlock, Muid::BROADCAST)
    );
    assert_eq!(
        (Some(device.identity), device.max_sysex, device.output_path),
        (IDENTITY, 4096, 0)
    );
    // The plugin replies to an initiator from the MUID that it announced.
    play(&host, &packets(&discovery()));
    host.idle();
    let replies = joined(&play(&host, &[]));
    let reply = Message::read(0, &replies[0]).expect("a reply");
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{reply:?}"
    );
    assert_eq!(reply.source, announced.source);
    // No later tick announces it again, after blocks without MIDI-CI or an
    // activation either.
    host.set_midi_ci(false);
    play(&host, &[]);
    host.idle();
    host.set_midi_ci(true);
    assert_eq!(host.activate(44_100.0, FRAMES, Width::STEREO_OUT), Ok(()));
    for _ in 0..2 {
        assert!(play(&host, &[]).is_empty());
        host.idle();
    }
    assert_eq!(host.faults(), 0);
}

#[test]
fn the_replies_to_the_first_block_s_midi_ci_go_out_ahead_of_the_plugin_s_discovery() {
    let host = TestHost::<Flexible<14>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    assert!(play(&host, &packets(&discovery())).is_empty(), "taken");
    host.idle();
    let out = play(&host, &[]);
    assert!(out.iter().all(|packet| packet.frame == 0));
    let sent = joined(&out);
    let messages: Vec<Message<'_>> = sent
        .iter()
        .map(|bytes| Message::read(0, bytes).expect("a message"))
        .collect();
    // So an initiator that learns the MUID from the Discovery has its reply
    // already, and doesn't take the reply for a second device's.
    let [reply, announced] = messages.as_slice() else {
        panic!("the reply, then the Discovery: {messages:?}");
    };
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{messages:?}"
    );
    assert_eq!(reply.destination, daw());
    assert!(matches!(announced.body, Body::Discovery(_)), "{messages:?}");
    assert_eq!(
        (announced.source, announced.destination),
        (reply.source, Muid::BROADCAST)
    );
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_plugin_with_an_identity_receives_every_sysex_but_midi_ci() {
    let (host, _) = flexible::<0>();
    // An Identity Request is a universal SysEx that isn't MIDI-CI.
    let mut identity = Vec::new();
    SysEx7::packets(0, &[0x7E, 0x7F, 0x06, 0x01], |words| {
        identity.push(HaptoPacket { frame: 0, words });
    });
    assert_eq!(words(&play(&host, &identity)), words(&identity));
    assert!(play(&host, &packets(&discovery())).is_empty());
}

#[test]
fn a_new_processor_receives_none_of_the_old_one_s_changes_and_the_report_still_goes_out() {
    let (host, piano) = flexible::<1>();
    let off = Message::new(
        0,
        Address::Channel(0),
        daw(),
        piano,
        Body::SetProfileOff { profile: PIANO },
    );
    play(&host, &packets(&off));
    // The old processor took the change at the request's frame.
    let piano_off = received(&Offer::channel(PIANO, 0, 0, false));
    assert_eq!(PIANO_RECEIVED[1].load(Ordering::Relaxed), piano_off);
    PIANO_RECEIVED[1].store(0, Ordering::Relaxed);
    host.idle();
    // The tick's change waits for a block, and an activation comes first.
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let replies = joined(&play(&host, &[]));
    assert_eq!(
        first(&replies),
        Body::ProfileDisabled {
            profile: PIANO,
            channels: 1,
        }
    );
    assert_eq!(
        PIANO_RECEIVED[1].load(Ordering::Relaxed),
        0,
        "the new processor read the profile's state from the plugin"
    );
}

#[test]
fn a_change_of_channels_and_a_removed_profile_reach_the_processor() {
    let (host, piano) = flexible::<2>();
    let mpe = |channels| Offer {
        channels,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, true)
    };
    let on = |channels| Body::SetProfileOn {
        profile: MPE,
        channels,
    };
    request(&host, piano, Address::Channel(1), on(4));
    assert_eq!(MPE_RECEIVED[2].load(Ordering::Relaxed), received(&mpe(4)));
    request(&host, piano, Address::Channel(1), on(8));
    assert_eq!(MPE_RECEIVED[2].load(Ordering::Relaxed), received(&mpe(8)));

    // The plugin's own change of channels reaches the processor and the
    // initiator.
    RECOUNT[2].store(6, Ordering::Relaxed);
    host.idle();
    let replies = joined(&play(&host, &[]));
    assert_eq!(MPE_RECEIVED[2].load(Ordering::Relaxed), received(&mpe(6)));
    assert_eq!(
        first(&replies),
        Body::ProfileEnabled {
            profile: MPE,
            channels: 6,
        }
    );

    REMOVE[2].store(true, Ordering::Relaxed);
    host.idle();
    play(&host, &[]);
    assert_eq!(
        PIANO_RECEIVED[2].load(Ordering::Relaxed),
        received(&Offer::channel(PIANO, 0, 0, false))
    );
}

#[test]
fn midi_ci_past_the_inbox_s_room_is_dropped_and_the_next_message_is_read() {
    let (host, _) = flexible::<3>();
    // Three hundred Discoveries, past the inbox's room for 1024 packets.
    let flood: Vec<HaptoPacket> = (0..300).flat_map(|_| packets(&discovery())).collect();
    assert!(flood.len() > 1024);
    play(&host, &flood);
    host.idle();
    let mut replies = joined(&play(&host, &[])).len();
    // The replies that didn't fit their queue wait for the next ticks, and
    // the blocks continue until they have gone out, within a few ticks.
    let mut slept = false;
    for _ in 0..16 {
        host.idle();
        let (status, out) = play_status(&host, &[]);
        replies += joined(&out).len();
        if status == STATUS_SLEEP {
            slept = true;
            break;
        }
    }
    assert!(slept, "the blocks still continue after 16 ticks");
    assert!(
        (1..300).contains(&replies),
        "the whole Discoveries that fit get replies: {replies}"
    );
    play(&host, &packets(&discovery()));
    host.idle();
    assert_eq!(joined(&play(&host, &[])).len(), 1, "the next Discovery");
}

#[test]
fn a_midi_ci_message_split_across_two_blocks_is_read() {
    let (host, _) = flexible::<8>();
    let sent = packets(&discovery());
    assert!(play(&host, &sent[..2]).is_empty());
    assert!(play(&host, &sent[2..]).is_empty());
    host.idle();
    assert_eq!(joined(&play(&host, &[])).len(), 1);
}

#[test]
fn two_offers_at_one_place_reach_the_processor_as_the_first() {
    let (host, _) = flexible::<9>();
    TWICE[9].store(true, Ordering::Relaxed);
    for _ in 0..3 {
        host.idle();
        play(&host, &[]);
    }
    assert_eq!(PIANO_RECEIVED[9].load(Ordering::Relaxed), 0, "no change");
}

#[test]
fn a_reply_past_4096_bytes_goes_out_as_a_nak() {
    let (host, piano) = flexible::<10>();
    // An initiator that takes any size, so only the plugin's limit applies.
    let asking = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 0x0FFF_FFFF,
        output_path: 0,
    };
    let wide = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(asking),
    );
    play(&host, &packets(&wide));
    host.idle();
    play(&host, &[]);
    let inquiry = Body::DetailsInquiry {
        profile: PIANO,
        target: 0x41,
    };
    let replies = request(&host, piano, Address::Channel(0), inquiry);
    assert!(
        matches!(first(&replies), Body::Nak(_)),
        "{:?}",
        first(&replies)
    );
}

#[test]
fn a_block_continues_until_the_replies_to_its_midi_ci_go_out() {
    let (host, _) = flexible::<4>();
    assert_eq!(play_status(&host, &[]).0, STATUS_SLEEP);
    assert_eq!(
        play_status(&host, &packets(&discovery())).0,
        STATUS_CONTINUE
    );
    assert_eq!(
        play_status(&host, &[]).0,
        STATUS_CONTINUE,
        "before the tick"
    );
    host.idle();
    let (status, out) = play_status(&host, &[]);
    assert_eq!(joined(&out).len(), 1);
    assert_eq!(status, STATUS_SLEEP, "the reply went out");
}

#[test]
fn a_burst_of_replies_goes_out_whole_in_one_block_through_the_c_interface() {
    let host = TestHost::<Flexible<11>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    start(&host);
    let initiators: Vec<Muid> = (1..=30)
        .map(|index| Muid::new(0x0A1B_2C00 + index).expect("28 bits"))
        .collect();
    let burst: Vec<HaptoPacket> = initiators
        .iter()
        .flat_map(|&from| packets(&discovery_from(from)))
        .collect();
    assert!(play(&host, &burst).is_empty());
    host.idle();
    // The C interface sets no budget, so the next block sends all 30 Replies
    // to Discovery, six packets each.
    let (status, out) = play_status(&host, &[]);
    assert_eq!((out.len(), status), (30 * 6, STATUS_SLEEP));
    let replies = joined(&out);
    let destinations: Vec<Muid> = replies
        .iter()
        .map(|reply| Message::read(0, reply).expect("a reply").destination)
        .collect();
    assert_eq!(destinations, initiators);
}

#[test]
fn a_host_that_doesn_t_set_the_flag_gets_no_replies_and_its_processor_receives_midi_ci() {
    let host = TestHost::<Flexible<5>>::new();
    host.set_midi_ci(false);
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let sent = packets(&discovery());
    assert_eq!(words(&play(&host, &sent)), words(&sent));
    host.idle();
    assert!(play(&host, &[]).is_empty(), "no reply");
}

#[test]
fn details_and_profile_specific_data_reach_the_plugin() {
    let (host, piano) = flexible::<6>();
    let inquiry = Body::DetailsInquiry {
        profile: PIANO,
        target: 0x40,
    };
    let replies = request(&host, piano, Address::Channel(0), inquiry);
    assert_eq!(
        first(&replies),
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &DETAILS,
        }
    );
    let data = Body::ProfileData {
        profile: PIANO,
        data: &[4, 5, 6],
    };
    let replies = request(&host, piano, Address::Channel(0), data);
    assert_eq!(
        first(&replies),
        Body::ProfileData {
            profile: PIANO,
            data: &[6, 5, 4],
        }
    );
}

#[test]
fn a_panic_in_a_profile_method_is_a_fault_and_the_host_is_still_told_what_the_tick_did() {
    let (host, _) = flexible::<7>();
    let _ = host.calls();
    LATENCY[7].store(64, Ordering::Relaxed);
    PANIC[7].store(true, Ordering::Relaxed);
    host.idle();
    let restarts = host
        .calls()
        .iter()
        .filter(|call| matches!(call, HostCall::Restart(_)))
        .count();
    assert_eq!(restarts, 1, "the latency's change");
    PANIC[7].store(false, Ordering::Relaxed);
    host.expect_faults(1);
}

/// A plugin with an identity whose processor sends a note in every block,
/// though the plugin declares no MIDI out.
#[cfg(not(debug_assertions))]
struct Noisy;

#[cfg(not(debug_assertions))]
impl Plugin for Noisy {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.noisy",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Sends;

    fn new(_: (), _: Parts) -> Self {
        Noisy
    }

    fn activate(&mut self, _: &ProcessSetup) -> Sends {
        Sends
    }
}

#[cfg(not(debug_assertions))]
struct Sends;

#[cfg(not(debug_assertions))]
impl Processor for Sends {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let mut out = block.midi_out;
        out.send_packet(Event::new(0, [0x2090_3C7F, 0, 0, 0]));
        Status::Continue
    }
}

/// In a debug build, a processor that sends MIDI without room for it fails
/// an assertion instead.
#[cfg(not(debug_assertions))]
#[test]
fn what_the_processor_of_a_plugin_that_declares_no_midi_out_sends_is_dropped() {
    let host = TestHost::<Noisy>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    assert!(play(&host, &packets(&discovery())).is_empty());
    host.idle();
    let out = play(&host, &[]);
    let sent = joined(&out);
    let messages: Vec<Message<'_>> = sent
        .iter()
        .map(|bytes| Message::read(0, bytes).expect("a message"))
        .collect();
    let [reply, announced] = messages.as_slice() else {
        panic!("the reply, then the plugin's Discovery: {messages:?}");
    };
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{messages:?}"
    );
    assert!(matches!(announced.body, Body::Discovery(_)), "{messages:?}");
    assert!(
        out.iter().all(|packet| packet.words[0] >> 28 == 0x3),
        "the reply and the Discovery alone, in SysEx7 packets"
    );
}

/// A plugin with an identity whose processor sends 3,000 notes in every
/// block, more than the room that its plugin declares.
struct Flood;

impl Plugin for Flood {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.flood",
        midi_output: true,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Floods;

    fn new(_: (), _: Parts) -> Self {
        Flood
    }

    fn activate(&mut self, _: &ProcessSetup) -> Floods {
        Floods
    }
}

struct Floods;

impl Processor for Floods {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let mut out = block.midi_out;
        for _ in 0..3000 {
            out.send_packet(Event::new(0, [0x2090_3C7F, 0, 0, 0]));
        }
        Status::Continue
    }
}

#[test]
fn a_processor_sends_no_more_than_its_own_room_beside_the_replies() {
    let host = TestHost::<Flood>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let notes = |out: &[HaptoPacket]| {
        out.iter()
            .filter(|packet| packet.words[0] >> 28 == 0x2)
            .count()
    };
    let out = play(&host, &[]);
    assert_eq!(notes(&out), hapto_host::MAX_EVENTS, "no replies wait");
    host.idle();
    let out = play(&host, &[]);
    assert_eq!(joined(&out).len(), 1, "the plugin's Discovery");
    assert_eq!(notes(&out), hapto_host::MAX_EVENTS, "beside its own room");
    play(&host, &packets(&discovery()));
    host.idle();
    let out = play(&host, &[]);
    assert_eq!(joined(&out).len(), 1, "the reply goes out");
    assert_eq!(notes(&out), hapto_host::MAX_EVENTS, "beside its own room");
}

/// A plugin with an identity whose processor sends two notes fewer than its
/// own room in every block, and then a SysEx of five packets.
struct Dump;

impl Plugin for Dump {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.dump",
        midi_output: true,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Dumps;

    fn new(_: (), _: Parts) -> Self {
        Dump
    }

    fn activate(&mut self, _: &ProcessSetup) -> Dumps {
        Dumps
    }
}

struct Dumps;

impl Processor for Dumps {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let mut out = block.midi_out;
        for _ in 0..hapto_host::MAX_EVENTS - 2 {
            out.send_packet(Event::new(0, [0x2090_3C7F, 0, 0, 0]));
        }
        // It fits the list, whose room holds the replies' too, and not the
        // processor's own room.
        let group = hapto_host::midi::Group::FIRST;
        let data = &[0x7D; 30];
        out.send(0, hapto_host::midi::Message::SysEx { group, data });
        Status::Continue
    }
}

#[test]
fn a_sysex_that_passes_the_processor_s_own_room_goes_out_whole_or_not_at_all() {
    let host = TestHost::<Dump>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let sysex = |out: &[HaptoPacket]| {
        out.iter()
            .filter(|packet| packet.words[0] >> 28 == 0x3)
            .count()
    };
    let out = play(&host, &[]);
    assert_eq!(out.len(), hapto_host::MAX_EVENTS - 2, "the notes alone");
    assert_eq!(sysex(&out), 0, "none of the SysEx, as its end has no room");
    // The plugin's Discovery, which goes out beside the notes, and no part
    // of the processor's SysEx.
    host.idle();
    let out = play(&host, &[]);
    let whole = joined(&out);
    assert_eq!(whole.len(), 1, "the plugin's Discovery");
    assert_eq!(sysex(&out), SysEx7::count(whole[0].len()));
    play(&host, &packets(&discovery()));
    host.idle();
    let out = play(&host, &[]);
    let whole = joined(&out);
    assert_eq!(whole.len(), 1, "the reply goes out");
    let reply = SysEx7::count(whole.first().map_or(0, Vec::len));
    assert_eq!(sysex(&out), reply, "and no part of the processor's SysEx");
}

const SUSTAIN: Remap = Remap::new("sustain", 64);

thread_local! {
    /// The driver and the level of the [`Mapped`] plugin that this thread
    /// made, through which a test changes the mappings between two ticks, as a
    /// page does.
    static MAPPED: RefCell<Option<(Driver, ParamId)>> = const { RefCell::new(None) };
    /// Whether that plugin shares the sustain pedal's controller while the
    /// profile is on.
    static SHARES: Cell<bool> = const { Cell::new(false) };
}

struct Level(Float);

impl Params for Level {
    fn declare(p: &mut Declarer) -> Self {
        Level(p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)))
    }
}

/// A synth that offers the Default Control Change Mapping Profile on channel
/// 1, off while the user has reassigned one of its controllers there. Learn
/// isn't exclusive, so its processor reads a learned controller too, and sends
/// it on.
struct Mapped {
    parts: Parts,
    cc_map: bool,
}

impl Plugin for Mapped {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.mapped",
        midi_output: true,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const REMAPS: &'static [Remap] = &[SUSTAIN];
    type Params = Level;
    type Processor = Echo;

    fn new(level: Level, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        MAPPED.set(Some((Driver::of(&parts), level.0.id())));
        Mapped {
            parts,
            cc_map: true,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        let learn = self.parts.learn();
        let mut reassigned = learn.reassigned_controllers(Group::FIRST, Channel::FIRST);
        let kept = !reassigned.any(|(_, controller)| cc_map::is_defined(controller));
        offers.push(Offer::channel(cc_map::ID, 0, 0, self.cc_map && kept));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.cc_map = change.on;
        let mut shared = SharedControllers::new();
        self.shared_controllers(&mut shared);
        self.parts.learn().set_shared(&shared);
    }

    fn shared_controllers(&self, shared: &mut SharedControllers) {
        if SHARES.get() && self.cc_map {
            shared.share(Group::FIRST, Channel::FIRST, [64]);
        }
    }
}

/// Runs `f` on the learn of this thread's [`Mapped`] plugin, with its level.
fn with_learn<R>(f: impl FnOnce(&mut Learn, ParamId) -> R) -> R {
    MAPPED.with_borrow(|mapped| {
        let (driver, level) = mapped.as_ref().expect("a plugin made on this thread");
        let ran = driver.with_learn(|learn| f(learn, *level));
        ran.expect("learn is on, and nothing holds it")
    })
}

/// Maps the level to controller `number` on `channel`, from 0.
fn map_level(number: u8, channel: u8) {
    let source = Source {
        channel: Some(channel),
        ..Source::any(Control::Cc(number))
    };
    with_learn(|learn, level| learn.map(level, Mapping::new(source))).expect("legal");
}

/// Ticks, and returns the MIDI-CI that the next block sends.
fn tick<P: Plugin>(host: &TestHost<P>) -> Vec<Vec<u8>> {
    host.idle();
    joined(&play(host, &[]))
}

/// Returns a running host of a [`Mapped`] plugin that has sent its Discovery,
/// its MUID, and the bytes of the reports that its profile is off and on.
fn mapped() -> (TestHost<Mapped>, Muid, [Vec<u8>; 2]) {
    let host = TestHost::<Mapped>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let synth = start(&host);
    assert_eq!(tick(&host), NOTHING);
    let (profile, channels) = (cc_map::ID, 1);
    let reports = [
        Body::ProfileDisabled { profile, channels },
        Body::ProfileEnabled { profile, channels },
    ];
    let reports = reports.map(|body| {
        let report = Message::new(0, Address::Channel(0), synth, Muid::BROADCAST, body);
        let mut bytes = Vec::new();
        report.write(&mut bytes).expect("a report");
        bytes
    });
    (host, synth, reports)
}

/// No MIDI-CI.
const NOTHING: [Vec<u8>; 0] = [];

#[test]
fn a_learned_controller_turns_the_default_map_off_until_the_user_forgets_it() {
    let (host, synth, [off, on]) = mapped();
    // The user teaches the level the volume (7).
    with_learn(|learn, level| learn.arm(level, Takes::CONTROLLER)).expect("a parameter");
    let volume = HaptoPacket {
        frame: 0,
        words: [0x40B0_0700, u32::MAX, 0, 0],
    };
    let out = play(&host, &[volume]);
    assert_eq!(words(&out), [volume.words], "the plugin reads it too");
    // The tick that maps the controller reports the profile off, once.
    assert_eq!(tick(&host), [off.as_slice()]);
    assert_eq!(tick(&host), NOTHING);

    // The plugin refuses a Set Profile On with the same report, and the
    // mapping stays.
    let set_on = Body::SetProfileOn {
        profile: cc_map::ID,
        channels: 1,
    };
    let replies = request(&host, synth, Address::Channel(0), set_on);
    assert_eq!(replies, [off.as_slice()]);
    assert!(with_learn(|learn, level| learn.mapping(level).is_some()));
    assert_eq!(tick(&host), NOTHING);

    // The user forgets the controller, and the profile comes back on.
    let project = host.save().expect("a project");
    with_learn(Learn::unmap);
    assert_eq!(tick(&host), [on.as_slice()]);
    assert_eq!(tick(&host), NOTHING);

    // A project that holds the mapping turns it off again.
    host.load(&project).expect("the project");
    assert_eq!(tick(&host), [off.as_slice()]);
    assert_eq!(host.faults(), 0);
}

#[test]
fn only_a_controller_of_the_default_map_on_its_channel_turns_it_off() {
    let (host, _, [off, on]) = mapped();
    // Controller 20 is undefined, and the profile isn't on channel 2.
    map_level(20, 0);
    assert_eq!(tick(&host), NOTHING);
    map_level(7, 1);
    assert_eq!(tick(&host), NOTHING);
    map_level(7, 0);
    assert_eq!(tick(&host), [off.as_slice()]);
    // A change from one of its controllers to another reports nothing.
    map_level(11, 0);
    assert_eq!(tick(&host), NOTHING);
    map_level(20, 0);
    assert_eq!(tick(&host), [on.as_slice()]);

    // The sustain pedal on controller 20 leaves 64 without its function.
    let pedal = Mapping::new(Source::any(Control::Cc(20)));
    with_learn(|learn, _| learn.map(SUSTAIN, pedal)).expect("legal");
    assert_eq!(tick(&host), [off.as_slice()]);
    with_learn(|learn, _| learn.reset(SUSTAIN));
    assert_eq!(tick(&host), [on.as_slice()]);
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_plugin_that_shares_a_controller_while_the_profile_is_on_grants_the_request() {
    SHARES.set(true);
    let (host, synth, [off, on]) = mapped();
    // Controller 20 is undefined, and the shared 64 still plays the pedal.
    let pedal = Mapping::new(Source::any(Control::Cc(20)));
    with_learn(|learn, _| learn.map(SUSTAIN, pedal)).expect("legal");
    assert_eq!(tick(&host), NOTHING);

    let profile = cc_map::ID;
    let set_off = Body::SetProfileOff { profile };
    let replies = request(&host, synth, Address::Channel(0), set_off);
    assert_eq!(replies, [off.as_slice()]);
    // The new list reaches learn before the engine reads the offer again, so
    // the reply is an Enabled Report.
    let set_on = Body::SetProfileOn {
        profile,
        channels: 1,
    };
    let replies = request(&host, synth, Address::Channel(0), set_on);
    assert_eq!(replies, [on.as_slice()]);
    assert_eq!(tick(&host), NOTHING);
    assert_eq!(host.faults(), 0);
}
