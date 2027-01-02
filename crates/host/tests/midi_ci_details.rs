//! A drum map's details through the C interface, for a drum machine whose
//! presets give sounds to other notes:
//! - When a Program Change loads a preset, the tick that loads it sends the
//!   new details once, to each initiator that announced Profile Configuration
//!   and to it alone. An initiator that only replied to the plugin's own
//!   Discovery gets them too.
//! - A later tick, and a preset that gives sounds to the same notes, send
//!   nothing.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use hapto_ci::profiles::drum_map::{self, Details, Features, Sounds};
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange,
};
use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
use hapto_host::layout::{StereoOut, Width};
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, Preset, Presets, ProcessSetup, Processor,
    Status,
};
use hapto_params::{Bool, BoolDecl, Declarer, Params};
use hapto_ump::{Event, SysEx7, SysExJoin};

const FRAMES: usize = 32;
/// The drum map's channel, MIDI's channel 10.
const DRUMS: Address = Address::Channel(9);

/// The kit of every preset.
const KIT: Details = Details {
    features: Features::NONE,
    sounds: Sounds::NONE.with(36).with(38).with(42),
};
/// The kit of a preset with percussion, which adds two congas.
const PERCUSSION: Details = Details {
    sounds: KIT.sounds.with(63).with(64),
    ..KIT
};

/// Programs 1 and 3 play the same notes, and program 2 adds the percussion.
const FACTORY: &[Preset] = &[
    Preset::new(
        "Rock",
        r#"{"haptoStateVersion":1,"parameters":{"percussion":false}}"#,
    ),
    Preset::new(
        "Latin",
        r#"{"haptoStateVersion":1,"parameters":{"percussion":true}}"#,
    ),
    Preset::new(
        "Jazz",
        r#"{"haptoStateVersion":1,"parameters":{"percussion":false}}"#,
    ),
];

struct Kit {
    percussion: Bool,
}

impl Params for Kit {
    fn declare(p: &mut Declarer) -> Self {
        Kit {
            percussion: p.add(BoolDecl::new("percussion", "Percussion", false)),
        }
    }
}

/// A drum machine that offers the drum map on channel 10.
struct DrumMachine {
    kit: Kit,
    on: bool,
}

impl Plugin for DrumMachine {
    const INFO: PluginInfo = PluginInfo {
        name: "Drum Machine",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.drum-machine",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Drms",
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
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    const PRESETS: Presets = Presets::new(FACTORY).with_program_change();
    type Params = Kit;
    type Processor = Silent;

    fn new(kit: Kit, _: Parts) -> Self {
        DrumMachine { kit, on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(drum_map::ID, 0, 9, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.on = change.on;
    }

    fn profile_details(&self, _: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        if target != drum_map::DETAILS {
            return false;
        }
        let details = if self.kit.percussion.get() {
            PERCUSSION
        } else {
            KIT
        };
        reply.extend(details.to_bytes());
        true
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Sleep
    }
}

/// Plays one block with `midi_in`, and returns the whole SysEx that came out.
fn play(host: &TestHost<DrumMachine>, midi_in: &[HaptoPacket]) -> Vec<Vec<u8>> {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let mut out = vec![HaptoPacket::NONE; 4096];
    let midi = MidiBlock {
        midi_in,
        midi_out: &mut out,
        midi_1_out: false,
        midi_in_dropped: 0,
    };
    let (_, sent) = host.process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
    let mut join = SysExJoin::with_room(4096);
    out[..sent]
        .iter()
        .filter_map(|packet| {
            let event = Event::new(packet.frame, packet.words);
            let whole = join.push(&event).whole;
            whole.map(|message| message.data().to_vec())
        })
        .collect()
}

/// Plays a block with `midi_in`, ticks, and returns what the next block
/// sends.
fn tick(host: &TestHost<DrumMachine>, midi_in: &[HaptoPacket]) -> Vec<Vec<u8>> {
    assert!(play(host, midi_in).is_empty(), "nothing before the tick");
    host.idle();
    play(host, &[])
}

/// Returns `message` as packets at frame 0.
fn packets(message: &Message<'_>) -> Vec<HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| {
        packets.push(HaptoPacket { frame: 0, words })
    });
    packets
}

/// Returns a MIDI 1.0 Program Change on channel 10 to `program`, 0 to 127.
fn program_change(program: u8) -> [HaptoPacket; 1] {
    [HaptoPacket {
        frame: 0,
        words: [0x20C9_0000 | u32::from(program) << 8, 0, 0, 0],
    }]
}

/// Returns an initiator's MUID.
fn initiator(number: u32) -> Muid {
    Muid::new(0x0A1_B200 + number).expect("28 bits")
}

/// Returns what an initiator with `categories` announces.
fn announced(categories: Categories) -> Discovery {
    Discovery {
        identity: Identity::default(),
        categories,
        max_sysex: 512,
        output_path: 0,
    }
}

/// Returns a running host whose plugin has sent its Discovery, and the
/// plugin's MUID.
fn started() -> (TestHost<DrumMachine>, Muid) {
    let host = TestHost::<DrumMachine>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let sent = tick(&host, &[]);
    let discovery = Message::read(0, &sent[0]).expect("a Discovery");
    assert!(
        matches!(discovery.body, Body::Discovery(_)),
        "{discovery:?}"
    );
    (host, discovery.source)
}

/// Checks that `sent` is one Reply to Profile Details Inquiry for each of
/// `to`, from the plugin at `from`, with `details`.
fn assert_details(sent: &[Vec<u8>], from: Muid, to: &[Muid], details: Details) {
    let read: Vec<Message<'_>> = sent
        .iter()
        .map(|bytes| Message::read(0, bytes).expect("a message"))
        .collect();
    let data = details.to_bytes();
    let expected: Vec<Message<'_>> = to
        .iter()
        .map(|&to| {
            let body = Body::DetailsReply {
                profile: drum_map::ID,
                target: drum_map::DETAILS,
                data: &data,
            };
            Message::new(0, DRUMS, from, to, body)
        })
        .collect();
    assert_eq!(read, expected);
}

#[test]
fn a_preset_that_program_change_loads_sends_the_drum_map_s_new_details_once() {
    let (host, plugin) = started();
    for (from, categories) in [
        (initiator(1), Categories::PROFILES),
        (initiator(2), Categories::PROPERTY_EXCHANGE),
    ] {
        let body = Body::Discovery(announced(categories));
        let block = Address::FunctionBlock;
        let discovery = Message::new(0, block, from, Muid::BROADCAST, body);
        assert_eq!(tick(&host, &packets(&discovery)).len(), 1, "the reply");
    }
    let inquiry = Body::DetailsInquiry {
        profile: drum_map::ID,
        target: drum_map::DETAILS,
    };
    let inquiry = packets(&Message::new(0, DRUMS, initiator(1), plugin, inquiry));
    let asked = [initiator(1)];
    assert_details(&tick(&host, &inquiry), plugin, &asked, KIT);
    // "Latin" adds the congas.
    let sent = tick(&host, &program_change(1));
    assert_details(&sent, plugin, &asked, PERCUSSION);
    for _ in 0..4 {
        assert!(tick(&host, &[]).is_empty(), "sent once");
    }
    assert!(tick(&host, &program_change(1)).is_empty(), "the same kit");
    // "Jazz" takes them away, and "Rock" plays the same notes as "Jazz".
    let sent = tick(&host, &program_change(2));
    assert_details(&sent, plugin, &asked, KIT);
    assert!(tick(&host, &program_change(0)).is_empty(), "the same notes");
    assert_eq!(host.faults(), 0);
}

#[test]
fn an_initiator_that_only_replied_to_the_plugin_s_discovery_gets_the_new_details() {
    let (host, plugin) = started();
    for number in [1, 2] {
        let body = Body::DiscoveryReply {
            device: announced(Categories::PROFILES),
            function_block: None,
        };
        let block = Address::FunctionBlock;
        let reply = Message::new(0, block, initiator(number), plugin, body);
        assert!(tick(&host, &packets(&reply)).is_empty());
    }
    let sent = tick(&host, &program_change(1));
    let both = [initiator(1), initiator(2)];
    assert_details(&sent, plugin, &both, PERCUSSION);
    assert!(tick(&host, &[]).is_empty(), "sent once");
    assert_eq!(host.faults(), 0);
}
