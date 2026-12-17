//! After a Set Profile On or Off reaches the processor at its frame, the
//! processor ends with the plugin's offers, whatever comes between the block
//! and the tick, through the C interface:
//! - A request to a MUID that the tick then renews is undone, and one to
//!   the new MUID reaches the processor at its frame.
//! - A request that the tick reads while the host doesn't pass MIDI-CI, or
//!   while the plugin panics, is undone at a later tick.
//! - A request is undone even when the plugin lists 300 new offers in the
//!   same tick, and a request for a profile that left the list in such a
//!   tick doesn't reach the processor.
//! - Several requests in a block, requests on both sides of a tick, the
//!   plugin's own change in the tick of a request, a new processor between a
//!   request and its tick, and many blocks of requests without a tick each
//!   reach the processor once, in order, and end with the plugin's offers.
//! - A request in a block that isn't in-band reaches neither the processor
//!   nor the plugin, and a block that isn't in-band doesn't pass the last
//!   in-band block's request again.
//! - A request at a frame past the block's end reaches the processor after
//!   the block's last piece.
//! - A block passes its first 16 requests at their frames, and the tick
//!   passes the change that the rest make.
//! - A profile past the room of the offers that the processor was told of
//!   reaches it on and then off.
//! - The plugin's own change reaches the processor after a tick whose copy
//!   of a granted request's change found no room behind 300 offers listed
//!   ahead of the piano.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
const SLOTS: usize = 16;
/// No change of the Piano Profile.
const NONE: [bool; 0] = [];

/// The changes of the Piano Profile that a processor in slot `N` received,
/// in order.
static SEEN: [Mutex<Vec<bool>>; SLOTS] = [const { Mutex::new(Vec::new()) }; SLOTS];
/// The piano's state in the plugin in slot `N`.
static ON: [AtomicBool; SLOTS] = [const { AtomicBool::new(true) }; SLOTS];
/// Set to have the plugin in slot `N` leave its profile as it is.
static REFUSE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have the plugin in slot `N` panic in `set_profile`.
static PANIC: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// How many more offers, off, the plugin in slot `N` lists after the piano.
static EXTRA: [AtomicUsize; SLOTS] = [const { AtomicUsize::new(0) }; SLOTS];
/// Set to have the plugin in slot `N` turn its piano off itself at its next
/// idle.
static OWN_OFF: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have the plugin in slot `N` stop listing its piano.
static HIDE: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have the plugin in slot `N` list its extra offers ahead of the
/// piano.
static AHEAD: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have the plugin in slot `N` turn its last extra offer on.
static LAST_ON: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// Set to have the plugin in slot `N` turn its piano on itself at its next
/// idle.
static OWN_ON: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
/// The changes of the other profiles that a processor in slot `N` received.
static OTHERS: [Mutex<Vec<bool>>; SLOTS] = [const { Mutex::new(Vec::new()) }; SLOTS];

/// A piano that offers the Piano Profile on channel 1, on, in slot `N`.
struct Piano<const N: usize>;

impl<const N: usize> Plugin for Piano<N> {
    const INFO: PluginInfo = PluginInfo {
        name: "Settles",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.settles",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Stls",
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
        Logs
    }

    fn idle(&mut self) {
        if OWN_OFF[N].swap(false, Ordering::Relaxed) {
            ON[N].store(false, Ordering::Relaxed);
        }
        if OWN_ON[N].swap(false, Ordering::Relaxed) {
            ON[N].store(true, Ordering::Relaxed);
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        let ahead = AHEAD[N].load(Ordering::Relaxed);
        let piano = Offer::channel(PIANO, 0, 0, ON[N].load(Ordering::Relaxed));
        let listed = !HIDE[N].load(Ordering::Relaxed);
        if listed && !ahead {
            offers.push(piano);
        }
        // Each a profile of its own.
        let extra = EXTRA[N].load(Ordering::Relaxed);
        for index in 0..extra {
            let high = u8::try_from(index / 128).unwrap_or(0);
            let low = u8::try_from(index % 128).unwrap_or(0);
            let profile = ProfileId::standard(0x30 + high, low, 1, 1);
            let on = LAST_ON[N].load(Ordering::Relaxed) && index + 1 == extra;
            offers.push(Offer::channel(profile, 0, 0, on));
        }
        if listed && ahead {
            offers.push(piano);
        }
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        assert!(!PANIC[N].load(Ordering::Relaxed), "the plugin's own panic");
        if !REFUSE[N].load(Ordering::Relaxed) && change.offer.profile == PIANO {
            ON[N].store(change.on, Ordering::Relaxed);
        }
    }
}

/// Logs each change of the Piano Profile in slot `N`.
struct Logs<const N: usize>;

impl<const N: usize> Processor for Logs<N> {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, _: Block<'_, Self::Layout>) -> Status {
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        let log = if offer.profile == PIANO {
            &SEEN[N]
        } else {
            &OTHERS[N]
        };
        log.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(offer.on);
    }
}

/// Returns the changes that slot `N`'s processors received since the last
/// call.
fn seen<const N: usize>() -> Vec<bool> {
    std::mem::take(
        &mut *SEEN[N]
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// Returns whether the plugin in slot `N` has its piano on.
fn plugin_on<const N: usize>() -> bool {
    ON[N].load(Ordering::Relaxed)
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

/// Discovers the plugin of `host`, and returns its responder's MUID.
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

/// Returns a running host of slot `N` and its responder's MUID.
fn found<const N: usize>() -> (TestHost<Piano<N>>, Muid) {
    let host = TestHost::<Piano<N>>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let muid = discover(&host);
    seen::<N>();
    (host, muid)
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

/// Runs two quiet ticks, each followed by a block, and returns what the
/// processor received.
fn settle<const N: usize>(host: &TestHost<Piano<N>>) -> Vec<bool> {
    host.idle();
    play(host, &[]);
    host.idle();
    play(host, &[]);
    seen::<N>()
}

/// Returns the piano's state as a processor that started at `start` was
/// last told of it through `seen`.
fn last(start: bool, seen: &[bool]) -> bool {
    seen.last().copied().unwrap_or(start)
}

#[test]
fn a_request_to_a_muid_that_the_tick_renews_is_undone_and_one_to_the_new_muid_is_taken() {
    let (host, piano) = found::<0>();
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target: piano },
    );
    let mut block = packets(&invalidate, 0);
    block.extend(set(piano, false, 10));
    play(&host, &block);
    assert_eq!(seen::<0>(), [false], "the block still held the old MUID");
    assert_eq!(settle(&host), [true], "undone");
    assert!(plugin_on::<0>());
    let renewed = discover(&host);
    assert_ne!(renewed, piano);
    play(&host, &set(renewed, false, 5));
    assert_eq!(seen::<0>(), [false], "at its frame");
    assert_eq!(settle(&host), NONE);
    assert!(!plugin_on::<0>());
}

#[test]
fn a_request_that_the_tick_reads_while_the_host_passes_no_midi_ci_is_undone() {
    let (host, piano) = found::<1>();
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<1>(), [false]);
    host.set_midi_ci(false);
    play(&host, &[]);
    assert_eq!(seen::<1>(), NONE, "not passed again");
    host.idle();
    host.set_midi_ci(true);
    assert_eq!(settle(&host), [true]);
    assert!(plugin_on::<1>(), "the plugin never read it");
}

#[test]
fn a_request_that_the_tick_reads_while_the_plugin_panics_is_undone_later() {
    let (host, piano) = found::<2>();
    host.expect_faults(1);
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<2>(), [false]);
    PANIC[2].store(true, Ordering::Relaxed);
    host.idle();
    PANIC[2].store(false, Ordering::Relaxed);
    play(&host, &[]);
    let all = settle(&host);
    assert_eq!(host.faults(), 1);
    assert_eq!(last(false, &all), plugin_on::<2>(), "{all:?}");
}

#[test]
fn a_request_is_undone_when_the_plugin_lists_300_new_offers_in_the_same_tick() {
    let (host, piano) = found::<3>();
    REFUSE[3].store(true, Ordering::Relaxed);
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<3>(), [false]);
    EXTRA[3].store(300, Ordering::Relaxed);
    host.idle();
    play(&host, &[]);
    assert_eq!(seen::<3>(), [true], "in the block after that tick");
    assert_eq!(settle(&host), NONE);
}

#[test]
fn a_request_for_a_profile_that_left_the_list_with_300_new_offers_doesn_t_reach_it() {
    let (host, piano) = found::<4>();
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<4>(), [false]);
    assert_eq!(settle(&host), NONE);
    HIDE[4].store(true, Ordering::Relaxed);
    EXTRA[4].store(300, Ordering::Relaxed);
    assert_eq!(settle(&host), NONE);
    play(&host, &set(piano, true, 4));
    let all = seen::<4>();
    assert_eq!(all, NONE, "the block no longer knows of the piano");
    assert!(!last(false, &settle(&host)));
}

#[test]
fn several_requests_in_a_block_that_the_plugin_refuses_are_undone_once() {
    let (host, piano) = found::<5>();
    REFUSE[5].store(true, Ordering::Relaxed);
    let mut block = set(piano, false, 4);
    block.extend(set(piano, true, 8));
    block.extend(set(piano, false, 12));
    play(&host, &block);
    assert_eq!(seen::<5>(), [false, true, false]);
    assert_eq!(settle(&host), [true]);
}

#[test]
fn an_undo_reaches_the_processor_before_a_request_in_the_block_after_the_tick() {
    let (host, piano) = found::<6>();
    REFUSE[6].store(true, Ordering::Relaxed);
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<6>(), [false]);
    host.idle();
    REFUSE[6].store(false, Ordering::Relaxed);
    play(&host, &set(piano, false, 6));
    assert_eq!(
        seen::<6>(),
        [true, false],
        "the undo before process, then the new request at its frame"
    );
    assert_eq!(settle(&host), NONE);
    assert!(!plugin_on::<6>());
}

#[test]
fn the_plugin_s_own_change_in_the_tick_of_a_request_reaches_it_once() {
    let (host, piano) = found::<7>();
    play(&host, &set(piano, true, 4));
    assert_eq!(seen::<7>(), [true]);
    OWN_OFF[7].store(true, Ordering::Relaxed);
    assert_eq!(settle(&host), NONE);
    assert!(
        plugin_on::<7>(),
        "the request came after the plugin's change"
    );
}

#[test]
fn a_new_processor_between_a_request_and_its_tick_starts_from_the_plugin() {
    let (host, piano) = found::<8>();
    REFUSE[8].store(true, Ordering::Relaxed);
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<8>(), [false]);
    host.deactivate();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    assert_eq!(settle(&host), NONE, "the new processor read the piano on");
    assert!(plugin_on::<8>());
}

#[test]
fn many_blocks_of_requests_without_a_tick_end_with_the_plugin_s_offers() {
    let (host, piano) = found::<9>();
    let mut all = Vec::new();
    for round in 0..40_u32 {
        play(&host, &set(piano, round % 2 == 1, round % 30));
        all.extend(seen::<9>());
    }
    assert_eq!(all.len(), 40);
    all.extend(settle(&host));
    assert_eq!(last(true, &all), plugin_on::<9>());
}

#[test]
fn a_request_in_a_block_that_isn_t_in_band_reaches_neither_the_processor_nor_the_plugin() {
    let (host, piano) = found::<10>();
    host.set_midi_ci(false);
    play(&host, &set(piano, false, 4));
    host.set_midi_ci(true);
    assert_eq!(seen::<10>(), NONE);
    assert_eq!(settle(&host), NONE);
    assert!(plugin_on::<10>());
}

#[test]
fn a_request_past_the_block_s_end_reaches_the_processor_after_its_last_piece() {
    let (host, piano) = found::<11>();
    play(&host, &set(piano, false, 40));
    assert_eq!(seen::<11>(), [false]);
    assert_eq!(settle(&host), NONE);
    assert!(!plugin_on::<11>());
}

#[test]
fn a_block_passes_its_first_16_requests_at_their_frames_and_the_tick_the_rest() {
    let (host, piano) = found::<12>();
    let mut block: Vec<HaptoPacket> = (0..16).flat_map(|frame| set(piano, true, frame)).collect();
    block.extend(set(piano, false, 20));
    play(&host, &block);
    assert_eq!(seen::<12>(), [true; 16]);
    assert_eq!(settle(&host), [false]);
    assert!(!plugin_on::<12>());
}

#[test]
fn a_profile_past_the_room_of_the_offers_told_reaches_the_processor_on_and_off() {
    let (host, _) = found::<13>();
    // The processor was built with the piano alone, so its list has room for
    // 256 offers.
    EXTRA[13].store(300, Ordering::Relaxed);
    assert_eq!(settle(&host), NONE);
    let others = || {
        std::mem::take(
            &mut *OTHERS[13]
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    };
    assert_eq!(others(), NONE, "all off");
    LAST_ON[13].store(true, Ordering::Relaxed);
    settle(&host);
    assert_eq!(others(), [true]);
    LAST_ON[13].store(false, Ordering::Relaxed);
    settle(&host);
    assert_eq!(others(), [false]);
}

#[test]
fn the_plugin_s_own_change_reaches_it_after_a_granted_request_s_copy_found_no_room() {
    let (host, piano) = found::<14>();
    play(&host, &set(piano, false, 4));
    assert_eq!(seen::<14>(), [false]);
    // The tick that grants it lists 300 offers ahead of the piano, which
    // fill the queue before the tick's own copy of the piano's change.
    AHEAD[14].store(true, Ordering::Relaxed);
    EXTRA[14].store(300, Ordering::Relaxed);
    host.idle();
    play(&host, &[]);
    assert_eq!(seen::<14>(), NONE);
    assert!(!plugin_on::<14>(), "granted");
    // At the next tick, the plugin turns the piano on itself.
    OWN_ON[14].store(true, Ordering::Relaxed);
    assert_eq!(settle(&host), [true]);
}
