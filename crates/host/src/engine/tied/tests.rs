//! Tests of the routing of tied registered controllers: the bins of MIDI 2.0's
//! bit scaling for a stepped parameter, the 32 bits as 0 to 1 for any other,
//! the sync that the host re-reads, and the channels that a profile's claim
//! leaves.

use std::sync::Arc;
use std::sync::atomic::AtomicU16;

use hapto_ci::{Offer, ProfileId};
use hapto_params::{Kind, ParamDecl, ParamSet};
use hapto_ump::{ChannelMessage, ChannelVoice, Event, EventList};

use super::{EVERY_CHANNEL, Route, Tied};
use crate::controllers::listed_steps;

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

/// A lid of three positions, a bool, a level and a count of 0 to 10.
fn set() -> Arc<ParamSet> {
    ParamSet::from_decls([
        ParamDecl::new("lid", "Lid", Kind::Choice(&["Closed", "Half", "Open"]), 1.0),
        ParamDecl::new("soft", "Soft", Kind::Bool, 0.0),
        ParamDecl::new("level", "Level", Kind::continuous(0.0, 1.0, 0.0, None), 0.5),
        ParamDecl::new(
            "count",
            "Count",
            Kind::continuous(0.0, 10.0, 1.0, None),
            0.0,
        ),
    ])
    .expect("valid declarations")
}

/// Returns a route of registered controller `index` of `bank` to the
/// parameter `key` of `set`, on every channel.
fn route(set: &ParamSet, bank: u8, index: u8, key: &str) -> Route {
    let id = set.id(key).expect("declared");
    let kind = set.decl(id).kind;
    Route {
        bank,
        index,
        id,
        kind,
        steps: listed_steps(&kind),
        channels: std::array::from_fn(|_| AtomicU16::new(EVERY_CHANNEL)),
    }
}

/// Returns registered controller `index` of `bank` at `value` on `channel`
/// of group 0.
fn registered(channel: u8, bank: u8, index: u8, value: u32) -> Event {
    let voice = ChannelVoice {
        group: 0,
        channel,
        message: ChannelMessage::RegisteredController { bank, index, value },
    };
    Event::new(0, voice.words())
}

/// Returns `events` as a block's list.
fn block(events: &[Event]) -> EventList {
    let mut list = EventList::with_capacity(events.len());
    for &event in events {
        list.push(event);
    }
    list
}

#[test]
fn a_stepped_parameter_takes_a_share_of_the_32_bits_for_each_step() {
    let set = set();
    let lid = route(&set, 0x41, 7, "lid");
    assert_eq!(lid.steps, Some(3));
    // TRUNC(value * 3 / 2^32): the first third, the second, the last.
    assert_eq!(lid.value(0), 0.0);
    assert_eq!(lid.value(0x5555_5555), 0.0);
    assert_eq!(lid.value(0x5555_5556), 1.0);
    assert_eq!(lid.value(0xAAAA_AAAA), 1.0);
    assert_eq!(lid.value(0xAAAA_AAAB), 2.0);
    assert_eq!(lid.value(u32::MAX), 2.0);
    // Each label's own value, which CtrlMapList lists, selects it.
    for step in 0..3 {
        let bits = hapto_ci::step_value(step, 3).expect("a step");
        assert_eq!(lid.value(bits), step as f32);
    }
    let soft = route(&set, 0x41, 3, "soft");
    assert_eq!(
        (soft.value(0x7FFF_FFFF), soft.value(0x8000_0000)),
        (0.0, 1.0)
    );
    let count = route(&set, 0, 5, "count");
    assert_eq!(count.steps, Some(11));
    assert_eq!(count.value(0), 0.0);
    assert_eq!(count.value(u32::MAX / 2), 5.0);
    assert_eq!(count.value(u32::MAX), 10.0);
}

#[test]
fn any_other_parameter_takes_the_32_bits_as_its_0_to_1() {
    let set = set();
    let level = route(&set, 0, 1, "level");
    assert_eq!(level.steps, None);
    assert_eq!(level.value(0), 0.0);
    assert!((level.value(0x8000_0000) - 0.5).abs() < 1e-6);
    assert_eq!(level.value(u32::MAX), 1.0);
}

#[test]
fn a_tied_controller_moves_its_parameter_as_a_sync_that_the_host_re_reads() {
    let set = set();
    let tied = Tied {
        routes: Box::new([route(&set, 0x41, 7, "lid"), route(&set, 0, 1, "level")]),
    };
    let lid = set.id("lid").expect("declared");
    let level = set.id("level").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    // Two messages to the lid end at the last, and another controller moves
    // nothing.
    let events = block(&[
        registered(0, 0x41, 7, 0),
        registered(0, 0x41, 7, u32::MAX),
        registered(0, 0x41, 8, 0),
        registered(3, 0, 1, 0x4000_0000),
    ]);
    tied.apply(&events, &set.audio());
    assert_eq!(set.value(lid), 2.0);
    assert!((set.value(level) - 0.25).abs() < 1e-6);
    // The host re-reads the values, and hears of no gesture to record.
    assert!(set.take_rescan());
    drain.drain(|event| panic!("no gesture: {event:?}"));
    // A plugin that ties nothing reads no event.
    Tied::default().apply(&events, &set.audio());
}

#[test]
fn a_controller_that_a_profile_claims_moves_its_parameter_where_the_profile_is_on() {
    let set = set();
    let tied = Tied {
        // Bank 0x41 is the Piano Profile's, and bank 0 no profile's.
        routes: Box::new([route(&set, 0x41, 7, "lid"), route(&set, 0, 1, "level")]),
    };
    let lid = set.id("lid").expect("declared");
    let level = set.id("level").expect("declared");
    let both = |channel: u8, bits: u32| {
        block(&[
            registered(channel, 0x41, 7, bits),
            registered(channel, 0, 1, bits),
        ])
    };
    // No offer of the profile: every channel.
    tied.follow(&[]);
    tied.apply(&both(5, u32::MAX), &set.audio());
    assert_eq!((set.value(lid), set.value(level)), (2.0, 1.0));
    // On at channel 3: the lid moves there alone, the level anywhere.
    tied.follow(&[Offer::channel(PIANO, 0, 2, true)]);
    tied.apply(&both(5, 0), &set.audio());
    assert_eq!((set.value(lid), set.value(level)), (2.0, 0.0));
    tied.apply(&both(2, 0), &set.audio());
    assert_eq!(set.value(lid), 0.0);
    // Offered but off: nowhere.
    tied.follow(&[Offer::channel(PIANO, 0, 2, false)]);
    tied.apply(&both(2, u32::MAX), &set.audio());
    assert_eq!((set.value(lid), set.value(level)), (0.0, 1.0));
}

#[test]
fn a_skewed_or_uneven_range_or_one_of_too_many_steps_has_no_steps() {
    let skewed = Kind::continuous(20.0, 20_000.0, 1.0, Some(1_000.0));
    let uneven = Kind::continuous(0.0, 10.0, 3.0, None);
    let many = Kind::continuous(0.0, 10_000.0, 1.0, None);
    let most = Kind::continuous(0.0, 8_191.0, 1.0, None);
    assert_eq!(listed_steps(&skewed), None);
    assert_eq!(listed_steps(&uneven), None);
    assert_eq!(listed_steps(&many), None);
    assert_eq!(listed_steps(&most), Some(8_192));
    assert_eq!(listed_steps(&Kind::continuous(0.0, 1.0, 0.0, None)), None);
}
