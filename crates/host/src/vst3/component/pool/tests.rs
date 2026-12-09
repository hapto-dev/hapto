//! The pool's slots: what it binds, keeps, lets go and frees as learn's
//! mappings and the host's reports change, and its proxies' ids.

use ::vst3::Steinberg::Vst::Midi2Controller;
use hapto_params::RESERVED_HOST_IDS;
use hapto_ump::ChannelMessage;

use super::{Assignable, Changed, GRID, POOL, Pool, PoolProxy, Reported, Slot, Sources};

fn controller(channel: u8, number: u16) -> Assignable {
    Assignable { channel, number }
}

fn bound(pool: &Pool) -> Vec<Assignable> {
    pool.bound().map(|(_, controller)| controller).collect()
}

fn slot(pool: &Pool, index: usize) -> Slot {
    pool.slot(&pool.slots[index])
}

/// A pass that bound or let go of a slot, and found room.
const MOVED: Changed = Changed {
    slots: true,
    newly_full: false,
};
/// A pass that changed nothing.
const STILL: Changed = Changed {
    slots: false,
    newly_full: false,
};

#[test]
fn the_host_names_an_assignable_controller_by_its_bank_and_index() {
    let named = Assignable::of(3, Midi2Controller { byte1: 2, byte2: 5 });
    assert_eq!(named, Some(controller(3, 2 * 128 + 5)));
    let back = named.map(Midi2Controller::from);
    assert_eq!(back.map(|c| (c.byte1, c.byte2)), Some((2, 5)));
    assert_eq!(
        controller(3, 2 * 128 + 5).message(7),
        ChannelMessage::AssignableController {
            bank: 2,
            index: 5,
            value: 7
        }
    );
}

#[test]
fn a_registered_controller_or_a_channel_past_15_names_none() {
    let registered = Midi2Controller {
        byte1: 0x80,
        byte2: 7,
    };
    assert_eq!(Assignable::of(0, registered), None);
    let assignable = Midi2Controller { byte1: 0, byte2: 7 };
    assert_eq!(Assignable::of(16, assignable), None);
}

#[test]
fn a_slot_s_word_holds_its_state_and_its_controller() {
    let knob = controller(15, 0x3FFF);
    for held in [
        Slot::Free,
        Slot::Released,
        Slot::Mapped(knob),
        Slot::Pending(knob),
    ] {
        assert_eq!(Slot::from_word(held.word()), held);
    }
}

#[test]
fn a_mapping_s_controller_is_bound_and_let_go_when_the_mapping_goes() {
    let pool = Pool::new();
    let knob = controller(1, 300);
    let mapped = Sources::with(&[knob], &[], false);
    assert_eq!(pool.reconcile(&mapped), MOVED);
    assert_eq!(bound(&pool), [knob]);
    assert_eq!(
        pool.reconcile(&mapped),
        STILL,
        "nothing moves while it stays"
    );
    assert_eq!(pool.reconcile(&Sources::default()), MOVED);
    assert_eq!(bound(&pool), []);
    assert_eq!(slot(&pool, 0), Slot::Released);
}

#[test]
fn a_slot_let_go_is_bound_again_only_after_the_host_reads_the_list() {
    let pool = Pool::new();
    let knob = controller(1, 300);
    assert_eq!(pool.reconcile(&Sources::with(&[knob], &[], false)), MOVED);
    assert_eq!(pool.reconcile(&Sources::default()), MOVED);
    // The host may still send the knob to slot 0, so a new mapping takes
    // slot 1.
    let fader = controller(2, 7);
    assert_eq!(pool.reconcile(&Sources::with(&[fader], &[], false)), MOVED);
    assert_eq!(slot(&pool, 1), Slot::Mapped(fader));
    assert_eq!(slot(&pool, 0), Slot::Released);
    pool.read();
    assert_eq!(slot(&pool, 0), Slot::Free);
}

#[test]
fn a_controller_reported_while_armed_waits_until_learn_captures_it_or_is_disarmed() {
    let pool = Pool::new();
    let knob = controller(2, 9);
    let armed = Sources::with(&[], &[], true);
    assert_eq!(pool.report(knob, &armed), Reported::Bound);
    assert_eq!(pool.report(knob, &armed), Reported::Carried);
    assert_eq!(slot(&pool, 0), Slot::Pending(knob));
    assert_eq!(pool.reconcile(&armed), STILL);
    // Once learn captures it, its mapping keeps it after learn is disarmed.
    let captured = Sources::with(&[knob], &[], false);
    assert_eq!(pool.reconcile(&captured), STILL);
    assert_eq!(slot(&pool, 0), Slot::Mapped(knob));
    // One reported while armed is let go when learn is disarmed without it.
    let other = controller(2, 10);
    let armed = Sources::with(&[knob], &[], true);
    assert_eq!(pool.report(other, &armed), Reported::Bound);
    assert_eq!(pool.reconcile(&captured), MOVED);
    assert_eq!(bound(&pool), [knob]);
}

#[test]
fn a_captured_controller_is_let_go_with_its_mapping_even_while_learn_is_armed() {
    let pool = Pool::new();
    let knob = controller(2, 9);
    assert_eq!(
        pool.report(knob, &Sources::with(&[], &[], true)),
        Reported::Bound
    );
    assert_eq!(pool.reconcile(&Sources::with(&[knob], &[], true)), STILL);
    // Learn is armed for another target, and the knob's mapping goes.
    assert_eq!(pool.reconcile(&Sources::with(&[], &[], true)), MOVED);
    assert_eq!(bound(&pool), []);
}

#[test]
fn a_controller_that_no_mapping_takes_and_no_armed_learn_captures_is_ignored() {
    let pool = Pool::new();
    let nothing = Sources::default();
    assert_eq!(pool.report(controller(0, 1), &nothing), Reported::Ignored);
    assert_eq!(bound(&pool), []);
}

#[test]
fn a_mapping_on_any_channel_binds_each_channel_as_the_host_reports_it() {
    let pool = Pool::new();
    let any = Sources::with(&[], &[77], false);
    // A load binds no channel for it, because no channel is named.
    assert_eq!(pool.reconcile(&any), STILL);
    assert_eq!(pool.report(controller(4, 77), &any), Reported::Bound);
    assert_eq!(pool.report(controller(9, 77), &any), Reported::Bound);
    assert_eq!(pool.report(controller(9, 78), &any), Reported::Ignored);
    assert_eq!(slot(&pool, 0), Slot::Mapped(controller(4, 77)));
    assert_eq!(pool.reconcile(&any), STILL, "kept with learn disarmed");
    assert_eq!(bound(&pool), [controller(4, 77), controller(9, 77)]);
}

#[test]
fn a_controller_reported_while_armed_is_kept_by_a_mapping_on_any_channel() {
    let pool = Pool::new();
    let knob = controller(5, 77);
    assert_eq!(
        pool.report(knob, &Sources::with(&[], &[], true)),
        Reported::Bound
    );
    // Learn captured it on any channel, and a later arm doesn't count.
    assert_eq!(pool.reconcile(&Sources::with(&[], &[77], false)), STILL);
    assert_eq!(slot(&pool, 0), Slot::Mapped(knob));
}

#[test]
fn a_full_pool_counts_once_until_it_has_room() {
    let pool = Pool::new();
    let mapped: Vec<_> = (0..POOL as u16)
        .map(|number| controller(0, number))
        .collect();
    assert_eq!(pool.reconcile(&Sources::with(&mapped, &[], false)), MOVED);
    let more: Vec<_> = (0..=POOL as u16)
        .map(|number| controller(0, number))
        .collect();
    let too_many = Sources::with(&more, &[], true);
    let full = Changed {
        slots: false,
        newly_full: true,
    };
    assert_eq!(pool.reconcile(&too_many), full);
    assert_eq!(pool.reconcile(&too_many), STILL, "counted once");
    // Every slot carries a mapped controller, so a report finds no room.
    let reported = pool.report(controller(1, 5), &too_many);
    assert_eq!(reported, Reported::Full { newly: false });
    assert_eq!(pool.reconcile(&Sources::with(&mapped, &[], false)), STILL);
    let reported = pool.report(controller(1, 5), &Sources::with(&mapped, &[], true));
    assert_eq!(reported, Reported::Full { newly: true }, "full again");
}

#[test]
fn a_full_pool_gives_a_controller_kept_for_armed_learn_to_the_one_reported_next() {
    let pool = Pool::new();
    let armed = Sources::with(&[], &[], true);
    for number in 0..POOL as u16 {
        assert_eq!(pool.report(controller(0, number), &armed), Reported::Bound);
    }
    assert_eq!(pool.report(controller(1, 0), &armed), Reported::Bound);
    assert_eq!(bound(&pool).len(), POOL as usize);
    assert!(bound(&pool).contains(&controller(1, 0)));
    assert!(!bound(&pool).contains(&controller(0, 0)));
}

#[test]
fn a_full_pool_takes_a_slot_that_no_mapping_keeps_before_one_kept_for_armed_learn() {
    let pool = Pool::new();
    let mapped: Vec<_> = (0..POOL as u16)
        .map(|number| controller(0, number))
        .collect();
    assert_eq!(pool.reconcile(&Sources::with(&mapped, &[], false)), MOVED);
    // A mapping went, and no tick has let its slot go yet.
    let fewer = Sources::with(&mapped[1..], &[], true);
    assert_eq!(pool.report(controller(1, 5), &fewer), Reported::Bound);
    assert_eq!(slot(&pool, 0), Slot::Pending(controller(1, 5)));
}

#[test]
fn the_pool_s_proxies_follow_the_grid_s_in_the_reserved_range() {
    let first = PoolProxy::at(0).expect("the first slot");
    assert_eq!(first.id(), *RESERVED_HOST_IDS.start() + GRID);
    assert_eq!(PoolProxy::named(first.id()), Some(first));
    assert_eq!(PoolProxy::named(first.id() - 1), None, "the grid's last");
    let last = PoolProxy::at(POOL - 1).expect("the last slot");
    assert_eq!(PoolProxy::named(last.id() + 1), None);
    assert_eq!(PoolProxy::at(POOL), None);
    assert_eq!(last.title(), "MIDI 2.0 controller slot 128");
}
