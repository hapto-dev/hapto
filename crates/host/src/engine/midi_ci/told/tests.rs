//! Tests of the offers as the processor was told of them:
//! - A Set Profile On or Off for the responder's MUID, for a profile that
//!   the processor knows of, reaches it at its frame, in order, at any level
//!   of a standard profile, with the channels that a Set Profile On asks
//!   for at a channel. A Set Profile On for a profile that is on reaches it
//!   too, and a Set Profile Off for one that is off doesn't.
//! - None reaches it for another MUID, every device, the broadcast MUID or
//!   the responder's own as the sender, another address or group, a profile
//!   that it doesn't know of, another message, or a block that has no MUID.
//! - A change from the tick reaches it only when it differs from what it was
//!   told, so one that it took at its frame doesn't reach it again, and one
//!   that the plugin refused is undone. A listed offer changes nothing that
//!   it was told, and a gone one turns off what was on.
//! - A block passes at most its room's Set Profile messages at their frames,
//!   and the tick passes the rest.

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

/// The Piano Profile on channel 1 and MPE on channel 2 for up to 16
/// channels, the piano on.
fn offers() -> Vec<Offer> {
    vec![
        Offer::channel(PIANO, 0, 0, true),
        Offer {
            max_channels: 16,
            ..Offer::channel(MPE, 0, 1, false)
        },
    ]
}

/// Returns `body` at `address` from the DAW to `to` as a block found it at
/// `frame`.
fn found_at(frame: u32, address: Address, to: Muid, body: Body<'_>) -> Found {
    found_from(frame, address, daw(), to, body)
}

fn found_from(frame: u32, address: Address, from: Muid, to: Muid, body: Body<'_>) -> Found {
    let mut bytes = Vec::new();
    Message::new(0, address, from, to, body)
        .write(&mut bytes)
        .expect("a message");
    Found::of(frame, 0, &bytes)
}

fn on(profile: ProfileId, channels: u16) -> Body<'static> {
    Body::SetProfileOn { profile, channels }
}

fn off(profile: ProfileId) -> Body<'static> {
    Body::SetProfileOff { profile }
}

/// Reads `found` as one block does, and returns what reached the processor
/// at each frame from 0 to 63.
fn play(told: &mut Told, found: &[Found]) -> Vec<(u32, Offer)> {
    told.found().extend_from_slice(found);
    told.read(Some(responder()));
    let mut seen = Seen::default();
    let mut at = Vec::new();
    for frame in 0..64 {
        told.pass_until(frame, &mut seen);
        at.extend(seen.offers.drain(..).map(|offer| (frame, offer)));
    }
    at
}

#[test]
fn a_set_profile_reaches_the_processor_at_its_frame_in_order() {
    let mut told = Told::new(offers());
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
    assert_eq!(told.next_frame(), None);
    told.found().extend_from_slice(&found);
    told.read(Some(responder()));
    assert_eq!(told.next_frame(), Some(10));
    told.found().clear();
    let mpe = Offer {
        channels: 4,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, true)
    };
    assert_eq!(
        play(&mut Told::new(offers()), &found),
        [
            (10, Offer::channel(PIANO, 0, 0, false)),
            (20, mpe),
            (30, Offer::channel(PIANO, 0, 0, true)),
        ]
    );
}

#[test]
fn a_set_profile_on_for_a_profile_that_is_on_reaches_it_and_an_off_for_one_that_is_off_doesn_t() {
    let mut told = Told::new(offers());
    let found = [
        found_at(5, Address::Channel(0), responder(), on(PIANO, 1)),
        found_at(6, Address::Channel(1), responder(), off(MPE)),
    ];
    assert_eq!(
        play(&mut told, &found),
        [(5, Offer::channel(PIANO, 0, 0, true))]
    );
}

#[test]
fn no_request_that_the_responder_ignores_or_refuses_reaches_it() {
    let other = Muid::new(0x0765_4321).expect("28 bits");
    let found = [
        found_at(1, Address::Channel(0), other, off(PIANO)),
        found_at(2, Address::Channel(0), Muid::BROADCAST, off(PIANO)),
        found_from(
            3,
            Address::Channel(0),
            Muid::BROADCAST,
            responder(),
            off(PIANO),
        ),
        found_from(4, Address::Channel(0), responder(), responder(), off(PIANO)),
        found_at(5, Address::Channel(1), responder(), off(PIANO)),
        found_at(6, Address::Group, responder(), off(PIANO)),
        found_at(
            7,
            Address::Channel(0),
            responder(),
            off(ProfileId::standard(0x21, 0x00, 0x01, 0x01)),
        ),
        found_at(8, Address::Channel(0), responder(), Body::ProfileInquiry),
    ];
    assert_eq!(play(&mut Told::new(offers()), &found), []);
    let mut told = Told::new(offers());
    told.found()
        .push(found_at(1, Address::Channel(0), responder(), off(PIANO)));
    told.read(None);
    assert_eq!(told.next_frame(), None, "no MUID yet");
}

#[test]
fn a_change_from_the_tick_reaches_it_only_when_it_differs_from_what_it_was_told() {
    let mut told = Told::new(offers());
    let piano_off = Offer::channel(PIANO, 0, 0, false);
    // Taken at its frame, so the tick's report of it is no change.
    play(
        &mut told,
        &[found_at(0, Address::Channel(0), responder(), off(PIANO))],
    );
    assert_eq!(told.pass(piano_off, Kind::State), None);
    // A Set Profile On that the plugin refused is undone.
    play(
        &mut told,
        &[found_at(0, Address::Channel(0), responder(), on(PIANO, 1))],
    );
    assert_eq!(told.pass(piano_off, Kind::State), Some(piano_off));
    // The plugin's own change.
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    assert_eq!(told.pass(piano_on, Kind::State), Some(piano_on));
    assert_eq!(told.pass(piano_on, Kind::State), None);
}

#[test]
fn a_listed_offer_changes_nothing_that_it_was_told_and_a_gone_one_turns_off() {
    let mut told = Told::new(Vec::new());
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    // A profile that it hears of first as listed can be named.
    assert_eq!(
        told.pass(Offer::channel(PIANO, 0, 0, false), Kind::Listed),
        None
    );
    assert_eq!(
        play(
            &mut told,
            &[found_at(3, Address::Channel(0), responder(), on(PIANO, 1))]
        ),
        [(3, piano_on)]
    );
    // A listed offer keeps what the processor was told of its state.
    let wider = Offer {
        max_channels: 4,
        ..Offer::channel(PIANO, 0, 0, false)
    };
    assert_eq!(told.pass(wider, Kind::Listed), None);
    assert_eq!(
        told.pass(Offer { on: true, ..wider }, Kind::State),
        None,
        "still on, as it was told"
    );
    assert_eq!(
        told.pass(Offer { on: false, ..wider }, Kind::Gone),
        Some(Offer { on: false, ..wider })
    );
    assert_eq!(told.pass(Offer { on: false, ..wider }, Kind::Gone), None);
    // A gone profile can't be named.
    assert_eq!(
        play(
            &mut told,
            &[found_at(3, Address::Channel(0), responder(), on(PIANO, 1))]
        ),
        []
    );
}

#[test]
fn a_block_passes_at_most_its_room_at_their_frames() {
    let found: Vec<Found> = (0..20)
        .map(|frame| found_at(frame, Address::Channel(0), responder(), on(PIANO, 1)))
        .collect();
    let mut told = Told::new(offers());
    let passed = play(&mut told, &found);
    assert_eq!(passed.len(), AT_FRAMES);
    assert_eq!(passed.last().map(|&(frame, _)| frame), Some(15));
}

#[test]
fn a_kind_goes_through_a_packet_s_word() {
    for kind in [Kind::State, Kind::Listed, Kind::Gone] {
        assert_eq!(Kind::of(kind.word()), kind);
    }
}
