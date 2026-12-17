//! Tests of the offers as the processor was told of them:
//! - A Set Profile On or Off for the responder's MUID, for a profile that
//!   the processor knows of, reaches it at its frame, in order, at any level
//!   of a standard profile. A Set Profile On at a channel gives the channels
//!   that it asks for, from 1 to the offer's most, and the offer's own for
//!   one that asks for none. A Set Profile On for a profile that is on
//!   reaches it too, and a Set Profile Off for one that is off doesn't.
//! - None reaches it for another MUID, every device, the broadcast MUID or
//!   the responder's own as the sender, another address or group, a profile
//!   that it doesn't know of, another message, or a block that has no MUID.
//! - Each request that reaches it is numbered for the tick, which reads each
//!   place once and the last number.
//! - A change from the tick reaches it only where it differs from what it
//!   was told, so one that it took at its frame doesn't reach it again, and
//!   one that the plugin refused is undone. A listed offer changes nothing
//!   that it was told, and a gone one turns off what was on. A change that
//!   a tick sent before it read a request that the processor took since is
//!   dropped, and a request that a tick has read is forgotten, so a number
//!   that wraps past it doesn't pass for it. An offer that it hears of first
//!   as on reaches it, and so does its later off. Once the list overflows,
//!   a change to an offer that it doesn't know of reaches it as it came.
//! - A Set Profile On at a group keeps the offer's channels, and one at the
//!   function block names its offer on any group.
//! - A block passes at most its room's Set Profile messages at their frames,
//!   and none once the tick's queue is full.
//! - Request numbers compare across the wrap past `u32::MAX`.

use hapto_ci::Body;

use super::*;
use crate::layout::AnyLayout;
use crate::{Block, Status};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);

/// Keeps each offer that it receives.
#[derive(Debug, Default)]
struct Seen {
    offers: Vec<Offer>,
}

impl Processor for Seen {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        self.offers.push(*offer);
    }
}

fn responder() -> Muid {
    Muid::new(0x0123_4567).expect("28 bits")
}

fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// The Piano Profile on channel 1, on, and MPE on channel 2, off, for up to
/// 16 channels.
fn offers() -> Vec<Offer> {
    vec![Offer::channel(PIANO, 0, 0, true), mpe(false, 0)]
}

/// MPE on channel 2, on or off with `channels`, for up to 16.
fn mpe(on: bool, channels: u16) -> Offer {
    Offer {
        channels,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, on)
    }
}

/// Returns `body` at `address` on group 1 from the DAW to `to` as a block
/// found it at `frame`.
fn found_at(frame: u32, address: Address, to: Muid, body: Body<'_>) -> Found {
    found_from(frame, 0, address, daw(), to, body)
}

fn found_from(
    frame: u32,
    group: u8,
    address: Address,
    from: Muid,
    to: Muid,
    body: Body<'_>,
) -> Found {
    let mut bytes = Vec::new();
    Message::new(group, address, from, to, body)
        .write(&mut bytes)
        .expect("a message");
    Found::of(frame, group, &bytes)
}

fn on(profile: ProfileId, channels: u16) -> Body<'static> {
    Body::SetProfileOn { profile, channels }
}

fn off(profile: ProfileId) -> Body<'static> {
    Body::SetProfileOff { profile }
}

/// Reads `found` as one block does, and returns what reached the processor
/// at each frame from 0 to 63.
fn play(told: &mut Told, passed: &Passed, found: &[Found]) -> Vec<(u32, Offer)> {
    told.found().clear();
    told.found().extend_from_slice(found);
    told.read(Some(responder()), passed);
    let mut seen = Seen::default();
    let mut at = Vec::new();
    for frame in 0..64 {
        told.pass_until(frame, &mut seen);
        at.extend(seen.offers.drain(..).map(|offer| (frame, offer)));
    }
    at
}

/// Returns the places that the tick reads from `passed`, and the last
/// number.
fn drained(passed: &Passed) -> (Vec<Offer>, u32) {
    let (mut places, mut seen) = (Vec::new(), 0);
    passed.drain(&mut places, &mut seen);
    (places, seen)
}

#[test]
fn a_set_profile_reaches_the_processor_at_its_frame_in_order() {
    let passed = Passed::new();
    let found = [
        found_at(10, Address::Channel(0), responder(), off(PIANO)),
        found_at(20, Address::Channel(1), responder(), on(MPE, 4)),
        found_at(
            30,
            Address::Channel(0),
            responder(),
            on(PIANO.with_level(0x7F), 0),
        ),
    ];
    let mut told = Told::new(offers());
    assert_eq!(told.next_frame(), None);
    told.found().extend_from_slice(&found);
    told.read(Some(responder()), &passed);
    assert_eq!(told.next_frame(), Some(10));
    assert_eq!(
        play(&mut Told::new(offers()), &passed, &found),
        [
            (10, Offer::channel(PIANO, 0, 0, false)),
            (20, mpe(true, 4)),
            (30, Offer::channel(PIANO, 0, 0, true)),
        ]
    );
}

#[test]
fn a_set_profile_on_gives_the_channels_that_it_asks_for_within_the_offer_s_most() {
    let passed = Passed::new();
    let asks = |channels: u16, address: Address, profile: ProfileId| {
        let found = [found_at(0, address, responder(), on(profile, channels))];
        play(&mut Told::new(offers()), &passed, &found)
            .first()
            .map(|&(_, offer)| offer.channels)
    };
    assert_eq!(asks(4, Address::Channel(1), MPE), Some(4));
    assert_eq!(asks(300, Address::Channel(1), MPE), Some(16), "at most 16");
    assert_eq!(asks(0, Address::Channel(1), MPE), Some(1), "at least 1");
    assert_eq!(asks(5, Address::Channel(0), PIANO), Some(1), "one channel");
    // One that asks for none keeps the offer's own number, which a listed
    // offer that is off sets.
    let mut told = Told::new(vec![mpe(true, 6)]);
    let found = [found_at(0, Address::Channel(1), responder(), on(MPE, 0))];
    assert_eq!(play(&mut told, &passed, &found), [(0, mpe(true, 6))]);
    let mut told = Told::new(offers());
    assert_eq!(told.pass(mpe(false, 8), Kind::Listed, 0), None);
    assert_eq!(play(&mut told, &passed, &found), [(0, mpe(true, 8))]);
}

#[test]
fn a_set_profile_on_for_a_profile_that_is_on_reaches_it_and_an_off_for_one_that_is_off_doesn_t() {
    let passed = Passed::new();
    let found = [
        found_at(5, Address::Channel(0), responder(), on(PIANO, 1)),
        found_at(6, Address::Channel(1), responder(), off(MPE)),
    ];
    assert_eq!(
        play(&mut Told::new(offers()), &passed, &found),
        [(5, Offer::channel(PIANO, 0, 0, true))]
    );
}

#[test]
fn no_request_that_the_responder_ignores_or_refuses_reaches_it() {
    let passed = Passed::new();
    let other = Muid::new(0x0765_4321).expect("28 bits");
    let channel = Address::Channel(0);
    let found = [
        found_at(1, channel, other, off(PIANO)),
        found_at(2, channel, Muid::BROADCAST, off(PIANO)),
        found_from(3, 0, channel, Muid::BROADCAST, responder(), off(PIANO)),
        found_from(4, 0, channel, responder(), responder(), off(PIANO)),
        found_at(5, Address::Channel(1), responder(), off(PIANO)),
        found_at(6, Address::Group, responder(), off(PIANO)),
        // The piano's channel 1 on group 2.
        found_from(7, 1, channel, daw(), responder(), off(PIANO)),
        found_at(
            8,
            channel,
            responder(),
            off(ProfileId::standard(0x21, 0x00, 0x01, 0x01)),
        ),
        found_at(9, channel, responder(), Body::ProfileInquiry),
    ];
    assert_eq!(play(&mut Told::new(offers()), &passed, &found), []);
    let mut told = Told::new(offers());
    told.found()
        .push(found_at(1, channel, responder(), off(PIANO)));
    told.read(None, &passed);
    assert_eq!(told.next_frame(), None, "no MUID yet");
    assert_eq!(drained(&passed), (Vec::new(), 0), "nothing numbered");
}

#[test]
fn each_request_that_reaches_it_is_numbered_and_the_tick_reads_each_place_once() {
    let passed = Passed::new();
    let mut told = Told::new(offers());
    let found = [
        found_at(1, Address::Channel(0), responder(), off(PIANO)),
        found_at(2, Address::Channel(0), responder(), on(PIANO, 1)),
        found_at(3, Address::Channel(1), responder(), on(MPE, 2)),
    ];
    play(&mut told, &passed, &found);
    assert_eq!(
        drained(&passed),
        (vec![Offer::channel(PIANO, 0, 0, false), mpe(true, 2)], 3)
    );
    play(
        &mut told,
        &passed,
        &[found_at(0, Address::Channel(1), responder(), off(MPE))],
    );
    assert_eq!(drained(&passed), (vec![mpe(false, 2)], 4));
}

#[test]
fn a_change_from_the_tick_reaches_it_only_where_it_differs_from_what_it_was_told() {
    let passed = Passed::new();
    let mut told = Told::new(offers());
    let piano_off = Offer::channel(PIANO, 0, 0, false);
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    // Taken at its frame, so the tick's report of it is no change.
    let set_off = [found_at(0, Address::Channel(0), responder(), off(PIANO))];
    play(&mut told, &passed, &set_off);
    assert_eq!(told.pass(piano_off, Kind::State, 1), None);
    // A Set Profile On that the plugin refused is undone.
    let set_on = [found_at(0, Address::Channel(0), responder(), on(PIANO, 1))];
    play(&mut told, &passed, &set_on);
    assert_eq!(told.pass(piano_off, Kind::State, 2), Some(piano_off));
    // The plugin's own change.
    assert_eq!(told.pass(piano_on, Kind::State, 2), Some(piano_on));
    assert_eq!(told.pass(piano_on, Kind::State, 2), None);
}

#[test]
fn a_change_that_a_tick_sent_before_it_read_a_later_request_is_dropped() {
    let passed = Passed::new();
    let mut told = Told::new(offers());
    let piano_off = Offer::channel(PIANO, 0, 0, false);
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    let set_off = [found_at(0, Address::Channel(0), responder(), off(PIANO))];
    let set_on = [found_at(0, Address::Channel(0), responder(), on(PIANO, 1))];
    play(&mut told, &passed, &set_off);
    play(&mut told, &passed, &set_on);
    // A tick that had read only the first request sends the piano off.
    assert_eq!(told.pass(piano_off, Kind::State, 1), None);
    assert_eq!(told.pass(piano_off, Kind::Gone, 1), None);
    assert_eq!(told.pass(piano_off, Kind::Listed, 1), None);
    // The tick that read the second sends it as it stands, which undoes
    // the second when the plugin refused it.
    assert_eq!(told.pass(piano_off, Kind::State, 2), Some(piano_off));
    // A later change of the plugin's own reaches it.
    assert_eq!(told.pass(piano_on, Kind::State, 2), Some(piano_on));
    // So does another offer's change, from a tick that read neither.
    assert_eq!(told.pass(mpe(true, 3), Kind::State, 0), Some(mpe(true, 3)));
}

#[test]
fn a_listed_offer_changes_nothing_that_it_was_told_and_a_gone_one_turns_off() {
    let passed = Passed::new();
    let mut told = Told::new(Vec::new());
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    let set_on = [found_at(3, Address::Channel(0), responder(), on(PIANO, 1))];
    // A profile that it hears of first as listed can be named.
    assert_eq!(
        told.pass(Offer::channel(PIANO, 0, 0, false), Kind::Listed, 0),
        None
    );
    assert_eq!(play(&mut told, &passed, &set_on), [(3, piano_on)]);
    // A listed offer keeps what the processor was told of its state.
    let wider = Offer {
        max_channels: 4,
        ..Offer::channel(PIANO, 0, 0, false)
    };
    assert_eq!(told.pass(wider, Kind::Listed, 1), None);
    assert_eq!(
        told.pass(Offer { on: true, ..wider }, Kind::State, 1),
        None,
        "still on, as it was told"
    );
    let gone = Offer { on: false, ..wider };
    assert_eq!(told.pass(gone, Kind::Gone, 1), Some(gone));
    assert_eq!(told.pass(gone, Kind::Gone, 1), None);
    // A gone profile can't be named.
    assert_eq!(play(&mut told, &passed, &set_on), []);
}

#[test]
fn a_block_passes_at_most_its_room_at_their_frames_and_none_once_the_tick_s_queue_is_full() {
    let found: Vec<Found> = (0..20)
        .map(|frame| found_at(frame, Address::Channel(0), responder(), on(PIANO, 1)))
        .collect();
    let passed = Passed::new();
    let at = play(&mut Told::new(offers()), &passed, &found);
    assert_eq!(at.len(), AT_FRAMES);
    assert_eq!(at.last().map(|&(frame, _)| frame), Some(15));
    // The tick hasn't read the queue for many blocks.
    let full = Passed::new();
    let mut count = 0;
    while count < CHANGES * 2 && !play(&mut Told::new(offers()), &full, &found[..1]).is_empty() {
        count += 1;
    }
    assert_eq!(count, CHANGES);
}

#[test]
fn request_numbers_compare_across_the_wrap() {
    assert!(is_after(2, 1));
    assert!(!is_after(1, 2));
    assert!(!is_after(7, 7));
    assert!(is_after(0, u32::MAX), "0 follows the last number");
    assert!(!is_after(u32::MAX, 0));
}

#[test]
fn a_kind_goes_through_a_packet_s_word() {
    for kind in [Kind::State, Kind::Listed, Kind::Gone] {
        assert_eq!(Kind::of(kind.word()), kind);
    }
}

/// Returns `CHANGES` offers, each off, which fill a new list's room.
fn full() -> Vec<Offer> {
    (0..CHANGES)
        .map(|index| {
            let byte = u8::try_from(index % 128).unwrap_or(0);
            let group = u8::try_from(index / 128).unwrap_or(0);
            Offer::channel(ProfileId::standard(0x40, byte, 1, 1), group, 0, false)
        })
        .collect()
}

#[test]
fn an_offer_heard_of_first_as_on_reaches_it_and_so_does_its_off() {
    let mut told = Told::new(Vec::new());
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    assert_eq!(told.pass(piano_on, Kind::State, 0), Some(piano_on));
    assert_eq!(told.pass(mpe(false, 0), Kind::State, 0), None, "off");
    let piano_off = Offer::channel(PIANO, 0, 0, false);
    assert_eq!(told.pass(piano_off, Kind::State, 0), Some(piano_off));
    let mut told = Told::new(Vec::new());
    assert_eq!(told.pass(piano_off, Kind::Gone, 0), None, "never on");
}

#[test]
fn once_the_list_overflows_a_change_to_an_offer_that_it_doesn_t_know_of_reaches_it() {
    let full = full();
    let first = full[0];
    let mut told = Told::new(full);
    let (on, off) = (mpe(true, 2), mpe(false, 2));
    assert_eq!(told.pass(on, Kind::State, 0), Some(on));
    assert_eq!(told.pass(off, Kind::State, 0), Some(off));
    assert_eq!(told.pass(on, Kind::State, 0), Some(on));
    // Another offer leaves first and frees a slot.
    assert_eq!(told.pass(first, Kind::Gone, 0), None, "it was off");
    assert_eq!(told.pass(off, Kind::Gone, 0), Some(off));
}

#[test]
fn a_request_that_a_tick_has_read_is_forgotten_so_a_wrapped_number_doesn_t_pass_for_it() {
    let passed = Passed::new();
    let mut told = Told::new(offers());
    let set_off = [found_at(0, Address::Channel(0), responder(), off(PIANO))];
    play(&mut told, &passed, &set_off);
    assert_eq!(drained(&passed).1, 1, "request 1");
    let piano_off = Offer::channel(PIANO, 0, 0, false);
    assert_eq!(told.pass(piano_off, Kind::State, 1), None, "as taken");
    // More than half the numbers later, the plugin turns the piano on.
    let seen = 2_u32.wrapping_add(1 << 31);
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    assert_eq!(told.pass(piano_on, Kind::State, seen), Some(piano_on));
}

#[test]
fn a_set_profile_on_at_a_group_keeps_the_offer_s_channels() {
    let passed = Passed::new();
    let group = Offer::group(MPE, 0, false);
    let found = [found_at(0, Address::Group, responder(), on(MPE, 0))];
    assert_eq!(
        play(&mut Told::new(vec![group]), &passed, &found),
        [(0, Offer { on: true, ..group })]
    );
}

#[test]
fn a_set_profile_at_the_function_block_names_its_offer_on_any_group() {
    let passed = Passed::new();
    let block = Offer {
        group: 1,
        ..Offer::function_block(MPE, false)
    };
    let found = [found_at(0, Address::FunctionBlock, responder(), on(MPE, 0))];
    assert_eq!(
        play(&mut Told::new(vec![block]), &passed, &found),
        [(0, Offer { on: true, ..block })]
    );
}

impl Passed {
    /// Sets the number of the last request pushed, as if that many had
    /// come, for the tests of numbers that wrap.
    pub(in crate::engine::midi_ci) fn set_last(&self, last: u32) {
        self.last.store(last, Ordering::Relaxed);
    }
}
