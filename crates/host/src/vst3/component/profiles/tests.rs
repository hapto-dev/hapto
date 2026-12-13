//! Tests of which profile claims each item of VST3's interfaces, which
//! offers claim any, and where an offer lets an item list: on every channel
//! while no offer claims it, and otherwise only where an offer that is on
//! reaches, by its channel, its group or the function block, at any level
//! of its profile but at its version alone. Also of the articulations that
//! the host read, kept by group and channel.

use hapto_ci::{Address, Offer, ProfileId};
use hapto_midi::{Articulations, Channel, Classification, Group};

use super::{DRAWBAR_ORGAN, Item, ORCHESTRAL, PIANO, ROTARY_SPEAKER, Told, claims};

/// The Piano Profile's lid position, a registered controller of bank 0x41.
const LID: Item = Item::Registered(0x41, 0x07);

/// Returns channel `channel` of group `group`, each from 0.
fn at(group: u8, channel: u8) -> (Group, Channel) {
    (Group::from_wire(group), Channel::from_wire(channel))
}

/// Returns whether `told` lists `item` on `channel` of `group`.
fn lists(told: Told<'_>, item: Item, group: u8, channel: u8) -> bool {
    let (group, channel) = at(group, channel);
    told.lists(item, group, channel)
}

#[test]
fn each_profile_claims_the_items_that_its_specification_defines() {
    let claims = [
        (Item::Articulations, Some(ORCHESTRAL)),
        (Item::NoteController(12), Some(ORCHESTRAL)),
        (Item::Registered(0x20, 0x22), Some(ORCHESTRAL)),
        (Item::Registered(0x20, 0x23), Some(ORCHESTRAL)),
        (Item::NoteController(13), Some(PIANO)),
        (Item::NoteController(15), Some(PIANO)),
        (Item::Registered(0x41, 0x00), Some(PIANO)),
        (Item::Registered(0x41, 0x2D), Some(PIANO)),
        (Item::Registered(0x40, 0x30), Some(DRAWBAR_ORGAN)),
        (Item::Registered(0x40, 0x41), Some(DRAWBAR_ORGAN)),
        (Item::Registered(0x60, 0x20), Some(ROTARY_SPEAKER)),
        (Item::Registered(0x60, 0x2D), Some(ROTARY_SPEAKER)),
        // MPE's bipolar pressure shares bank 0x20, the drum map's per-note
        // controllers are MIDI 2.0's own, and bank 0 is MIDI's.
        (Item::Registered(0x20, 0x20), None),
        (Item::NoteController(7), None),
        (Item::NoteController(11), None),
        (Item::NoteController(16), None),
        (Item::Registered(0, 0), None),
        (Item::Registered(0x3D, 0), None),
    ];
    for (item, profile) in claims {
        assert_eq!(item.profile(), profile, "{item:?}");
    }
}

#[test]
fn an_item_that_no_offer_claims_lists_on_every_channel() {
    let offers = [Offer::channel(DRAWBAR_ORGAN, 0, 3, true)];
    for told in [Told::NOTHING, Told::new(&offers, &[])] {
        for (group, channel) in [(0, 0), (0, 15), (3, 9)] {
            assert!(lists(told, LID, group, channel));
            assert!(lists(told, Item::NoteController(1), group, channel));
        }
    }
}

#[test]
fn an_offer_that_is_on_reaches_its_channel_its_group_or_every_bus() {
    let channel = [Offer::channel(PIANO, 1, 4, true)];
    let group = [Offer::group(PIANO, 1, true)];
    let block = [Offer::function_block(PIANO, true)];
    for (offers, reached) in [
        (&channel, [false, true, false, false]),
        (&group, [false, true, true, false]),
        (&block, [true, true, true, true]),
    ] {
        let told = Told::new(offers, &[]);
        let places = [(0, 4), (1, 4), (1, 15), (2, 0)];
        let found = places.map(|(group, channel)| lists(told, LID, group, channel));
        assert_eq!(found, reached, "{offers:?}");
    }
}

#[test]
fn a_profile_that_is_off_claims_its_items_and_lists_them_nowhere() {
    let offers = [Offer::channel(PIANO, 0, 0, false)];
    let told = Told::new(&offers, &[]);
    assert!(!lists(told, LID, 0, 0));
    assert!(!lists(told, LID, 0, 1));
    // Another profile's items list as the plugin declares them.
    assert!(lists(told, Item::Registered(0x40, 0x30), 0, 1));
}

#[test]
fn an_item_lists_where_any_offer_of_its_profile_is_on() {
    let offers = [
        Offer::channel(PIANO, 0, 0, false),
        Offer::channel(PIANO, 0, 5, true),
        Offer::channel(DRAWBAR_ORGAN, 0, 0, true),
    ];
    let told = Told::new(&offers, &[]);
    let found: Vec<u8> = (0..16).filter(|&c| lists(told, LID, 0, c)).collect();
    assert_eq!(found, [5]);
}

#[test]
fn a_match_ignores_the_level_but_not_the_version() {
    let partial = [Offer::channel(PIANO.with_level(0x00), 0, 2, true)];
    let told = Told::new(&partial, &[]);
    assert!(lists(told, LID, 0, 2));
    assert!(!lists(told, LID, 0, 3));
    let later = ProfileId::standard(0x20, 0x00, 0x02, 0x01);
    let unknown = [Offer::channel(later, 0, 2, true)];
    assert!(lists(Told::new(&unknown, &[]), LID, 0, 3));
}

#[test]
fn an_offer_reaches_nothing_for_an_item_that_no_profile_claims() {
    let offers = [Offer::function_block(PIANO, true)];
    let (group, channel) = at(0, 0);
    let told = Told::new(&offers, &[]);
    assert!(!told.reaches(Item::NoteController(1), group, channel));
    assert!(told.reaches(Item::NoteController(14), group, channel));
}

#[test]
fn the_articulations_played_are_kept_by_group_and_channel() {
    let strings = Articulations::NONE.with(Classification::CORE, 0, 2);
    let mut played = [[Articulations::NONE; 16]; 2];
    played[1][3] = strings;
    let told = Told::new(&[], &played);
    let (group, channel) = at(1, 3);
    assert_eq!(told.played(group, channel), Some(strings));
    let (past, channel) = at(2, 3);
    assert_eq!(told.played(past, channel), None);
}

#[test]
fn an_offer_at_the_function_block_reaches_every_bus_whatever_group_it_names() {
    let offers = [Offer {
        group: 9,
        ..Offer::function_block(ORCHESTRAL, true)
    }];
    let told = Told::new(&offers, &[]);
    assert!(lists(told, Item::NoteController(12), 0, 7));
    assert_eq!(offers[0].address, Address::FunctionBlock);
}

#[test]
fn only_an_offer_of_a_profile_that_claims_items_claims_any() {
    let mpe = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
    assert!(!claims(&[]));
    assert!(!claims(&[Offer::channel(mpe, 0, 0, true)]));
    for profile in [ORCHESTRAL, PIANO, DRAWBAR_ORGAN, ROTARY_SPEAKER] {
        // Off, and at another level, it claims them still.
        let off = Offer::channel(profile.with_level(0x00), 0, 0, false);
        assert!(
            claims(&[Offer::channel(mpe, 0, 0, true), off]),
            "{profile:?}"
        );
    }
}
