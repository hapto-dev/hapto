//! MIDI-CI through the C interface, for a plugin that names an identity and
//! one that doesn't:
//! - The processor hears each change of a profile before the block after it,
//!   whether an initiator asked for it or the plugin made it itself.
//! - The replies leave a plugin that sends no MIDI of its own, at frame 0,
//!   and the JUCE adapter's settings say that it sends MIDI.
//! - A plugin without an identity hears MIDI-CI as any SysEx, and nothing
//!   replies for it, and one with an identity hears every other SysEx.
//! - A change of channels and a profile that the plugin removes reach the
//!   processor, and a new processor hears none of the old one's changes.
//! - MIDI-CI past the room between two ticks is dropped whole, and the next
//!   message is read.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
};
use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost, juce_settings};
use hapto_host::layout::Width;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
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
};

/// What the processor last heard of the Piano Profile: 0 before anything,
/// then 1 for off and 2 for on.
static HEARD: AtomicU32 = AtomicU32::new(0);
/// Set to have the plugin turn its profile on in its next idle.
static TURN_ON: AtomicBool = AtomicBool::new(false);

/// A piano that offers the Piano Profile and sends no MIDI of its own.
struct Profiled {
    on: bool,
}

impl Plugin for Profiled {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    type Params = ();
    type Processor = Hears;

    fn new(_: (), _: Parts) -> Self {
        Profiled { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Hears {
        Hears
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

/// Keeps what it hears of the profile in [`HEARD`].
struct Hears;

impl Processor for Hears {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, _: Block<'_, Self::Layout>) -> Status {
        Status::Continue
    }

    fn profile(&mut self, offer: &Offer) {
        if offer.profile == PIANO {
            HEARD.store(1 + u32::from(offer.on), Ordering::Relaxed);
        }
    }
}

/// A plugin without an identity, which sends back what it hears.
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

/// Plays one block with `midi_in` and returns what came out.
fn play<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<HaptoPacket> {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let mut out = [HaptoPacket::NONE; 256];
    let midi = MidiBlock {
        midi_in,
        midi_out: &mut out,
        midi_1_out: false,
        midi_in_dropped: 0,
    };
    let (_, sent) = host.process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
    out[..sent].to_vec()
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
    let asking = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(asking),
    )
}

#[test]
fn the_processor_hears_each_change_and_the_replies_leave_a_plugin_that_sends_no_midi() {
    let host = TestHost::<Profiled>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    assert!(play(&host, &packets(&discovery())).is_empty());
    host.idle();
    let out = play(&host, &[]);
    assert!(out.iter().all(|packet| packet.frame == 0));
    let replies = joined(&out);
    let reply = Message::read(0, &replies[0]).expect("a reply");
    assert!(matches!(reply.body, Body::DiscoveryReply { .. }));
    let piano = reply.source;
    // An activation's processor reads the profile's state from the plugin.
    assert_eq!(HEARD.load(Ordering::Relaxed), 0);

    let off = Message::new(
        0,
        Address::Channel(0),
        daw(),
        piano,
        Body::SetProfileOff { profile: PIANO },
    );
    play(&host, &packets(&off));
    host.idle();
    let out = play(&host, &[]);
    assert_eq!(HEARD.load(Ordering::Relaxed), 1, "off, before that block");
    let reports = joined(&out);
    let report = Message::read(0, &reports[0]).expect("a report");
    assert_eq!(
        report.body,
        Body::ProfileDisabled {
            profile: PIANO,
            channels: 1,
        }
    );

    // The plugin turns it on itself, as a change of program might.
    TURN_ON.store(true, Ordering::Relaxed);
    host.idle();
    let out = play(&host, &[]);
    assert_eq!(HEARD.load(Ordering::Relaxed), 2, "on, before that block");
    let reports = joined(&out);
    let report = Message::read(0, &reports[0]).expect("a report");
    assert!(matches!(
        report.body,
        Body::ProfileEnabled { profile: PIANO, .. }
    ));
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_plugin_without_an_identity_hears_midi_ci_as_any_sysex() {
    let host = TestHost::<Plain>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let sent = packets(&discovery());
    let echoed = play(&host, &sent);
    assert_eq!(
        echoed.len(),
        sent.len(),
        "the processor hears it and sends it back"
    );
    host.idle();
    assert!(play(&host, &[]).is_empty(), "nothing replies");
}

#[test]
fn the_juce_adapter_says_that_a_plugin_with_an_identity_sends_midi() {
    let settings = juce_settings::<Profiled>("tests/midi_ci.rs");
    assert!(settings.contains("set(HAPTO_PLUGIN_MIDI_OUTPUT TRUE)"));
    let plain = juce_settings::<Plain>("tests/midi_ci.rs");
    assert!(plain.contains("set(HAPTO_PLUGIN_MIDI_OUTPUT TRUE)"));
}

/// What each [`Flexible`] processor heard last of the Piano Profile and of
/// MPE, one slot for each test: 0 before anything, else 1, then the channels
/// times 2, plus 1 when on.
static PIANO_HEARD: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static MPE_HEARD: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// Set to have a [`Flexible`] plugin remove its Piano Profile in its next
/// idle.
static REMOVE: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];

/// Returns what a processor writes for `offer`.
fn heard(offer: &Offer) -> u32 {
    1 + u32::from(offer.channels) * 2 + u32::from(offer.on)
}

/// A plugin with an identity that offers the Piano Profile on channel 1 and
/// MPE on channel 2 for up to 16 channels, sends back what it hears, and
/// keeps what its processor hears in slot `N`.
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
    const MIDI_CI: Option<Identity> = Profiled::MIDI_CI;
    type Params = ();
    type Processor = FlexibleHears<N>;

    fn new(_: (), _: Parts) -> Self {
        Flexible {
            piano: Some(true),
            mpe: Offer {
                max_channels: 16,
                ..Offer::channel(MPE, 0, 1, false)
            },
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> FlexibleHears<N> {
        FlexibleHears
    }

    fn idle(&mut self) {
        if REMOVE[N].swap(false, Ordering::Relaxed) {
            self.piano = None;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        if let Some(on) = self.piano {
            offers.push(Offer::channel(PIANO, 0, 0, on));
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
}

struct FlexibleHears<const N: usize>;

impl<const N: usize> Processor for FlexibleHears<N> {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let mut out = block.midi_out;
        out.thru(block.midi);
        Status::Continue
    }

    fn profile(&mut self, offer: &Offer) {
        let slot = if offer.profile == PIANO {
            &PIANO_HEARD[N]
        } else {
            &MPE_HEARD[N]
        };
        slot.store(heard(offer), Ordering::Relaxed);
    }
}

/// Returns a running host of `Flexible<N>` and the MUID of its responder.
fn flexible<const N: usize>() -> (TestHost<Flexible<N>>, Muid) {
    let host = TestHost::<Flexible<N>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    play(&host, &packets(&discovery()));
    host.idle();
    let replies = joined(&play(&host, &[]));
    let reply = Message::read(0, &replies[0]).expect("a reply");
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

#[test]
fn a_plugin_with_an_identity_hears_every_sysex_but_midi_ci() {
    let (host, _) = flexible::<0>();
    // An Identity Request is a universal SysEx that isn't MIDI-CI.
    let mut identity = Vec::new();
    SysEx7::packets(0, &[0x7E, 0x7F, 0x06, 0x01], |words| {
        identity.push(HaptoPacket { frame: 0, words });
    });
    let echoed = play(&host, &identity);
    assert_eq!(
        echoed.iter().map(|packet| packet.words).collect::<Vec<_>>(),
        identity
            .iter()
            .map(|packet| packet.words)
            .collect::<Vec<_>>()
    );
    assert!(play(&host, &packets(&discovery())).is_empty());
}

#[test]
fn a_new_processor_hears_none_of_the_old_one_s_changes() {
    let (host, piano) = flexible::<1>();
    let off = Message::new(
        0,
        Address::Channel(0),
        daw(),
        piano,
        Body::SetProfileOff { profile: PIANO },
    );
    play(&host, &packets(&off));
    host.idle();
    // The change waits for a block, and an activation comes first.
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    play(&host, &[]);
    assert_eq!(PIANO_HEARD[1].load(Ordering::Relaxed), 0);
}

#[test]
fn a_change_of_channels_and_a_removed_profile_reach_the_processor() {
    let (host, piano) = flexible::<2>();
    let on = |channels| Body::SetProfileOn {
        profile: MPE,
        channels,
    };
    request(&host, piano, Address::Channel(1), on(4));
    play(&host, &[]);
    assert_eq!(
        MPE_HEARD[2].load(Ordering::Relaxed),
        heard(&Offer {
            channels: 4,
            max_channels: 16,
            ..Offer::channel(MPE, 0, 1, true)
        })
    );
    request(&host, piano, Address::Channel(1), on(8));
    play(&host, &[]);
    assert_eq!(
        MPE_HEARD[2].load(Ordering::Relaxed),
        heard(&Offer {
            channels: 8,
            max_channels: 16,
            ..Offer::channel(MPE, 0, 1, true)
        })
    );

    REMOVE[2].store(true, Ordering::Relaxed);
    host.idle();
    play(&host, &[]);
    assert_eq!(
        PIANO_HEARD[2].load(Ordering::Relaxed),
        heard(&Offer::channel(PIANO, 0, 0, false))
    );
}

#[test]
fn midi_ci_past_the_room_between_two_ticks_is_dropped_whole() {
    let (host, _) = flexible::<3>();
    // Three hundred Discoveries, past the inbox's room for 1024 packets.
    let flood: Vec<HaptoPacket> = (0..300).flat_map(|_| packets(&discovery())).collect();
    assert!(flood.len() > 1024);
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let mut out = vec![HaptoPacket::NONE; 2048];
    let midi = MidiBlock {
        midi_in: &flood,
        midi_out: &mut out,
        midi_1_out: false,
        midi_in_dropped: 0,
    };
    host.process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
    host.idle();
    assert!(
        joined(&play(&host, &[])).is_empty(),
        "none of the drain is read"
    );
    play(&host, &packets(&discovery()));
    host.idle();
    assert_eq!(joined(&play(&host, &[])).len(), 1, "the next Discovery is");
}
