//! A Set Profile On or Off reaches the processor at its frame, through the C
//! interface:
//! - Between the notes before it and those at its frame and after, and the
//!   tick that reads it doesn't pass it again.
//! - One that the plugin refuses is undone before `process` in the first
//!   block after the tick.
//! - A Set Profile On for a profile that is on reaches it, once.
//! - One for another MUID doesn't reach it at all.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
};
use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
use hapto_host::layout::Width;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_ump::{SysEx7, SysExJoin};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;
const SLOTS: usize = 4;

/// What a processor in slot `N` received, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// A note-on of this key.
    Note(u8),
    /// The Piano Profile, on or off.
    Piano(bool),
}

static SEEN: [Mutex<Vec<Seen>>; SLOTS] = [const { Mutex::new(Vec::new()) }; SLOTS];
/// Set to have a plugin in slot `N` leave its profile as it is whatever an
/// initiator asks.
static REFUSE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];

/// A piano that offers the Piano Profile on channel 1, on, in slot `N`.
struct Framed<const N: usize> {
    on: bool,
}

impl<const N: usize> Plugin for Framed<N> {
    const INFO: PluginInfo = PluginInfo {
        name: "Framed",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.framed",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Frmd",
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
    type Params = ();
    type Processor = Logs<N>;

    fn new(_: (), _: Parts) -> Self {
        Framed { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Logs<N> {
        Logs
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if !REFUSE[N].load(Ordering::Relaxed) {
            self.on = change.on;
        }
    }
}

/// Logs each note-on and each change of the Piano Profile in slot `N`.
struct Logs<const N: usize>;

impl<const N: usize> Logs<N> {
    fn log(seen: Seen) {
        SEEN[N]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(seen);
    }
}

impl<const N: usize> Processor for Logs<N> {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        for event in block.midi.packets() {
            let [word, ..] = event.words;
            if word & 0xFFF0_0000 == 0x4090_0000 {
                Self::log(Seen::Note(((word >> 8) & 0x7F) as u8));
            }
        }
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        if offer.profile == PIANO {
            Self::log(Seen::Piano(offer.on));
        }
    }
}

/// Returns what slot `N`'s processors received since the last call.
fn seen<const N: usize>() -> Vec<Seen> {
    std::mem::take(
        &mut *SEEN[N]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// A MIDI 2.0 note-on of `key` on channel 1 at `frame`.
fn note(frame: u32, key: u8) -> HaptoPacket {
    HaptoPacket {
        frame,
        words: [0x4090_0000 | u32::from(key) << 8, 0xFFFF_0000, 0, 0],
    }
}

/// Returns `message` as packets at `frame`.
fn packets(message: &Message<'_>, frame: u32) -> Vec<HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| {
        packets.push(HaptoPacket { frame, words })
    });
    packets
}

/// Plays one block with `midi_in`, and returns the whole SysEx that came out.
fn play<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<Vec<u8>> {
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
            let event = hapto_ump::Event::new(packet.frame, packet.words);
            join.push(&event)
                .whole
                .map(|message| message.data().to_vec())
        })
        .collect()
}

fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// Returns a running host of slot `N` and its responder's MUID.
fn found<const N: usize>() -> (TestHost<Framed<N>>, Muid) {
    let host = TestHost::<Framed<N>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let discovery = Message::new(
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
    play(&host, &packets(&discovery, 0));
    host.idle();
    let replies = play(&host, &[]);
    let reply = Message::read(0, &replies[0]).expect("a reply");
    seen::<N>();
    (host, reply.source)
}

/// Returns a Set Profile On or Off of the Piano Profile on channel 1 from the
/// DAW to `to`, at `frame`.
fn set(to: Muid, on: bool, frame: u32) -> Vec<HaptoPacket> {
    let body = if on {
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        }
    } else {
        Body::SetProfileOff { profile: PIANO }
    };
    packets(
        &Message::new(0, Address::Channel(0), daw(), to, body),
        frame,
    )
}

#[test]
fn a_set_profile_reaches_the_processor_between_the_notes_around_it_and_once() {
    let (host, piano) = found::<0>();
    let mut block = vec![note(5, 60)];
    block.extend(set(piano, false, 10));
    block.extend([note(10, 62), note(20, 64)]);
    play(&host, &block);
    assert_eq!(
        seen::<0>(),
        [
            Seen::Note(60),
            Seen::Piano(false),
            Seen::Note(62),
            Seen::Note(64)
        ]
    );
    // The tick reads it, reports it, and passes nothing to the processor.
    host.idle();
    let replies = play(&host, &[]);
    let report = Message::read(0, &replies[0]).expect("a report");
    assert_eq!(
        report.body,
        Body::ProfileDisabled {
            profile: PIANO,
            channels: 1
        }
    );
    play(&host, &[]);
    assert_eq!(seen::<0>(), []);
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_set_profile_that_the_plugin_refuses_is_undone_at_the_next_tick() {
    let (host, piano) = found::<1>();
    REFUSE[1].store(true, Ordering::Relaxed);
    play(&host, &set(piano, false, 3));
    assert_eq!(seen::<1>(), [Seen::Piano(false)]);
    host.idle();
    let replies = play(&host, &[note(0, 60)]);
    assert_eq!(
        seen::<1>(),
        [Seen::Piano(true), Seen::Note(60)],
        "undone before the block's first note"
    );
    let report = Message::read(0, &replies[0]).expect("a report");
    assert!(
        matches!(report.body, Body::ProfileEnabled { profile: PIANO, .. }),
        "{report:?}"
    );
}

#[test]
fn a_set_profile_on_for_a_profile_that_is_on_reaches_the_processor_once() {
    let (host, piano) = found::<2>();
    play(
        &host,
        &[note(0, 60)]
            .into_iter()
            .chain(set(piano, true, 7))
            .collect::<Vec<_>>(),
    );
    assert_eq!(seen::<2>(), [Seen::Note(60), Seen::Piano(true)]);
    host.idle();
    play(&host, &[]);
    play(&host, &[]);
    assert_eq!(seen::<2>(), []);
}

#[test]
fn a_set_profile_for_another_muid_reaches_no_processor() {
    let (host, piano) = found::<3>();
    let other = Muid::new(piano.value() ^ 1).expect("28 bits");
    play(&host, &set(other, false, 0));
    host.idle();
    assert_eq!(play(&host, &[]), Vec::<Vec<u8>>::new(), "no reply either");
    play(&host, &[]);
    assert_eq!(seen::<3>(), []);
}
