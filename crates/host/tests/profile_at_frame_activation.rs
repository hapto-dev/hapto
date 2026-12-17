//! How a new processor keeps in step with the plugin's offers, through the
//! C interface:
//! - A block on the old processor that passes a request at its frame while
//!   an activation builds the new one, after the new one read the plugin's
//!   offers, leaves the new processor in step once the tick has read it.
//! - A new processor built while the plugin's offers differ from those of
//!   the last tick hears of the plugin's change back at the next tick.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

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

/// The changes of the Piano Profile that slot `N`'s processors received,
/// each with the number of the activation that built the processor.
static SEEN: [Mutex<Vec<(usize, bool)>>; SLOTS] = [const { Mutex::new(Vec::new()) }; SLOTS];
/// The piano's state in the plugin in slot `N`, which the plugin's
/// `profiles` reads as it would read a parameter that the host sets.
static ON: [AtomicBool; SLOTS] = [const { AtomicBool::new(true) }; SLOTS];
/// Set to have the plugin in slot `N` leave its profile as it is.
static REFUSE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// How many processors slot `N`'s plugin has built.
static BUILT: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
/// The hand-over between the activation's read of the offers and a block:
/// 0 nothing, 1 the next read waits for a block, 2 the block may play, 3
/// it has played.
static GATE: [AtomicU8; SLOTS] = [const { AtomicU8::new(0) }; SLOTS];

struct Piano<const N: usize>;

impl<const N: usize> Plugin for Piano<N> {
    const INFO: PluginInfo = PluginInfo {
        name: "Activated",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.activated",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Adit",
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
        ON[N].store(true, Ordering::Relaxed);
        Piano
    }

    fn activate(&mut self, _: &ProcessSetup) -> Logs<N> {
        Logs(BUILT[N].fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        if GATE[N]
            .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            while GATE[N].load(Ordering::Acquire) != 3 {
                std::thread::yield_now();
            }
        }
        offers.push(Offer::channel(PIANO, 0, 0, ON[N].load(Ordering::Relaxed)));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if !REFUSE[N].load(Ordering::Relaxed) && change.offer.profile == PIANO {
            ON[N].store(change.on, Ordering::Relaxed);
        }
    }
}

/// Logs each change of the Piano Profile in slot `N`, with the number of
/// the activation that built it.
struct Logs<const N: usize>(usize);

impl<const N: usize> Processor for Logs<N> {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, _: Block<'_, Self::Layout>) -> Status {
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        if offer.profile == PIANO {
            SEEN[N]
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((self.0, offer.on));
        }
    }
}

fn seen<const N: usize>() -> Vec<(usize, bool)> {
    std::mem::take(
        &mut *SEEN[N]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

fn packets(message: &Message<'_>, frame: u32) -> Vec<HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| {
        packets.push(HaptoPacket { frame, words })
    });
    packets
}

fn block(midi_in: &[HaptoPacket]) -> (Vec<HaptoPacket>, [f32; FRAMES], [f32; FRAMES]) {
    let _ = midi_in;
    (vec![HaptoPacket::NONE; 4096], [0.0; FRAMES], [0.0; FRAMES])
}

/// Plays one block with `midi_in`, and returns the whole SysEx that came out.
fn play<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<Vec<u8>> {
    let (mut out, mut left, mut right) = block(midi_in);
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

fn discover<P: Plugin>(host: &TestHost<P>) -> Muid {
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
    play(host, &packets(&discovery, 0));
    host.idle();
    let replies = play(host, &[]);
    Message::read(0, &replies[0]).expect("a reply").source
}

fn found<const N: usize>() -> (TestHost<Piano<N>>, Muid) {
    let host = TestHost::<Piano<N>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let muid = discover(&host);
    seen::<N>();
    (host, muid)
}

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

/// Runs two quiet ticks, each followed by a block.
fn settle<P: Plugin>(host: &TestHost<P>) {
    for _ in 0..2 {
        host.idle();
        play(host, &[]);
    }
}

/// Returns the piano's state as processor `id`, built with the piano
/// `start`, was last told of it in `seen`.
fn last(id: usize, start: bool, seen: &[(usize, bool)]) -> bool {
    seen.iter()
        .rev()
        .find(|&&(by, _)| by == id)
        .map_or(start, |&(_, on)| on)
}

/// Activates again while active, and while the activation reads the offers
/// for its new processor, plays a block with a Set Profile Off on the old
/// one. Returns what each processor received and the plugin's state at the
/// end.
fn a_block_inside_an_activation<const N: usize>(refuse: bool) -> (Vec<(usize, bool)>, bool) {
    let (host, piano) = found::<N>();
    REFUSE[N].store(refuse, Ordering::Relaxed);
    let audio = host.audio_side();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            while GATE[N].load(Ordering::Acquire) != 2 {
                std::thread::yield_now();
            }
            let midi_in = set(piano, false, 4);
            let (mut out, mut left, mut right) = block(&midi_in);
            let midi = MidiBlock {
                midi_in: &midi_in,
                midi_out: &mut out,
                midi_1_out: false,
                midi_in_dropped: 0,
            };
            audio.process_midi(&[], &mut [&mut left[..], &mut right[..]], FRAMES, midi);
            GATE[N].store(3, Ordering::Release);
        });
        GATE[N].store(1, Ordering::Release);
        assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    });
    assert_eq!(
        GATE[N].load(Ordering::Acquire),
        3,
        "the block played inside"
    );
    settle(&host);
    (seen::<N>(), ON[N].load(Ordering::Relaxed))
}

#[test]
fn a_block_on_the_old_processor_inside_an_activation_leaves_the_new_one_in_step() {
    // Granted: the old processor took it at its frame, and the new one,
    // which read the piano on, hears it from the tick.
    let (seen, on) = a_block_inside_an_activation::<0>(false);
    assert!(!on);
    assert_eq!(seen, [(1, false), (2, false)]);
    // Refused: the new one read the piano on and hears nothing.
    let (seen, on) = a_block_inside_an_activation::<1>(true);
    assert!(on);
    assert_eq!(seen, [(1, false)]);
}

#[test]
fn a_new_processor_built_while_the_offers_differ_from_the_last_tick_s_hears_the_change_back() {
    let (host, _) = found::<2>();
    // The last tick read the piano on. The plugin turns it off, as a
    // parameter that the host sets might, and a new processor is built.
    ON[2].store(false, Ordering::Relaxed);
    host.deactivate();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let new = BUILT[2].load(Ordering::Relaxed);
    // The plugin turns it back on before the next tick.
    ON[2].store(true, Ordering::Relaxed);
    settle(&host);
    let seen = seen::<2>();
    assert!(
        last(new, false, &seen),
        "the new processor started with the piano off and heard {seen:?}"
    );
}
