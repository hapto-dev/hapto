//! The pool's slots: what it binds, keeps, lets go and frees as learn's
//! mappings and the host's reports change, on each of the plugin's groups,
//! and its proxies' ids.

use ::vst3::Steinberg::Vst::Midi2Controller;
use hapto_learn::{Config, Control, Learn, Mapping, Source};
use hapto_midi::{Channel, Group};
use hapto_params::{Kind, ParamDecl, ParamSet, RESERVED_HOST_IDS};
use hapto_ump::ChannelMessage;

use super::{Assignable, Changed, GRID, POOL, Pool, PoolProxy, Reported, Slot, Sources};

/// An assignable controller `number` on `channel` of the first group.
fn controller(channel: u8, number: u16) -> Assignable {
    on_group(0, channel, number)
}

/// An assignable controller `number` on `channel` of `group`.
fn on_group(group: u8, channel: u8, number: u16) -> Assignable {
    Assignable {
        group,
        channel,
        number,
    }
}

/// Reports `controller` as [`Pool::report`] does, by `sources` in place of
/// learn's mappings.
fn report(pool: &Pool, controller: Assignable, sources: &Sources) -> Reported {
    if pool.carries(controller) {
        return Reported::Carried;
    }
    pool.bind_reported(controller, sources)
}

/// Returns learn with a mapping of each of `sources`, each to a parameter of
/// its own.
fn learning(sources: &[Source]) -> Learn {
    let keys = ["a", "b", "c", "d", "e"];
    let set = ParamSet::from_decls(
        keys.map(|key| ParamDecl::new(key, key, Kind::continuous(0.0, 1.0, 0.0, None), 0.0)),
    )
    .expect("valid");
    let (mut learn, _audio) = Learn::new(&set, Config::default());
    for (key, &source) in keys.into_iter().zip(sources) {
        let id = set.id(key).expect("declared");
        learn.map(id, Mapping::new(source)).expect("mapped");
    }
    learn
}

/// Assignable controller `number` on `group` and `channel`, either of them
/// any for `None`, as a mapping's source.
fn nrpn(number: u16, group: Option<u8>, channel: Option<u8>) -> Source {
    Source {
        control: Control::Nrpn(number),
        group,
        channel,
    }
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
    let (group, channel) = (Group::from_wire(2), Channel::from_wire(3));
    let named = Assignable::of(group, channel, Midi2Controller { byte1: 2, byte2: 5 });
    assert_eq!(named, Some(on_group(2, 3, 2 * 128 + 5)));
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
fn a_registered_controller_names_none() {
    let registered = Midi2Controller {
        byte1: 0x80,
        byte2: 7,
    };
    assert_eq!(
        Assignable::of(Group::FIRST, Channel::FIRST, registered),
        None
    );
}

#[test]
fn a_slot_s_word_holds_its_state_and_its_controller() {
    // Each field at its largest, and each at a value of its own.
    for knob in [on_group(15, 15, 0x3FFF), on_group(9, 6, 0x2A55)] {
        for held in [
            Slot::Free,
            Slot::Released,
            Slot::Mapped(knob),
            Slot::Pending(knob),
        ] {
            assert_eq!(Slot::from_word(held.word()), held);
        }
    }
}

#[test]
fn a_mapping_s_controller_is_bound_and_let_go_when_the_mapping_goes() {
    let pool = Pool::new(1);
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
    let pool = Pool::new(1);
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
    let pool = Pool::new(1);
    let knob = controller(2, 9);
    let armed = Sources::with(&[], &[], true);
    assert_eq!(report(&pool, knob, &armed), Reported::Bound);
    assert_eq!(report(&pool, knob, &armed), Reported::Carried);
    assert_eq!(slot(&pool, 0), Slot::Pending(knob));
    assert_eq!(pool.reconcile(&armed), STILL);
    // Once learn captures it, its mapping keeps it after learn is disarmed.
    let captured = Sources::with(&[knob], &[], false);
    assert_eq!(pool.reconcile(&captured), STILL);
    assert_eq!(slot(&pool, 0), Slot::Mapped(knob));
    // One reported while armed is let go when learn is disarmed without it.
    let other = controller(2, 10);
    let armed = Sources::with(&[knob], &[], true);
    assert_eq!(report(&pool, other, &armed), Reported::Bound);
    assert_eq!(pool.reconcile(&captured), MOVED);
    assert_eq!(bound(&pool), [knob]);
}

#[test]
fn a_captured_controller_is_let_go_with_its_mapping_even_while_learn_is_armed() {
    let pool = Pool::new(1);
    let knob = controller(2, 9);
    assert_eq!(
        report(&pool, knob, &Sources::with(&[], &[], true)),
        Reported::Bound
    );
    assert_eq!(pool.reconcile(&Sources::with(&[knob], &[], true)), STILL);
    // Learn is armed for another target, and the knob's mapping goes.
    assert_eq!(pool.reconcile(&Sources::with(&[], &[], true)), MOVED);
    assert_eq!(bound(&pool), []);
}

#[test]
fn a_controller_that_no_mapping_takes_and_no_armed_learn_captures_is_ignored() {
    let pool = Pool::new(1);
    let nothing = Sources::default();
    assert_eq!(report(&pool, controller(0, 1), &nothing), Reported::Ignored);
    assert_eq!(bound(&pool), []);
}

#[test]
fn a_mapping_on_any_channel_binds_each_channel_as_the_host_reports_it() {
    let pool = Pool::new(1);
    let any = Sources::with(&[], &[(0, 77)], false);
    // A load binds no channel for it, because no channel is named.
    assert_eq!(pool.reconcile(&any), STILL);
    assert_eq!(report(&pool, controller(4, 77), &any), Reported::Bound);
    assert_eq!(report(&pool, controller(9, 77), &any), Reported::Bound);
    assert_eq!(report(&pool, controller(9, 78), &any), Reported::Ignored);
    assert_eq!(slot(&pool, 0), Slot::Mapped(controller(4, 77)));
    assert_eq!(pool.reconcile(&any), STILL, "kept with learn disarmed");
    assert_eq!(bound(&pool), [controller(4, 77), controller(9, 77)]);
}

#[test]
fn a_mapping_on_any_channel_of_a_later_group_binds_only_that_group_s() {
    let pool = Pool::new(3);
    let any = Sources::with(&[], &[(2, 77)], false);
    assert_eq!(report(&pool, on_group(1, 4, 77), &any), Reported::Ignored);
    assert_eq!(report(&pool, on_group(2, 4, 77), &any), Reported::Bound);
    assert_eq!(bound(&pool), [on_group(2, 4, 77)]);
}

#[test]
fn each_mapping_takes_the_groups_that_it_names_among_the_plugin_s() {
    let learn = learning(&[
        nrpn(1, Some(1), Some(2)),
        // Any group, on one channel.
        nrpn(2, None, Some(3)),
        // A group past the plugin's.
        nrpn(3, Some(5), Some(0)),
        // Any channel, on one group or on any.
        nrpn(4, Some(2), None),
        nrpn(5, None, None),
    ]);
    let exact = [
        on_group(0, 3, 2),
        on_group(1, 2, 1),
        on_group(1, 3, 2),
        on_group(2, 3, 2),
    ];
    let any = [(0, 5), (1, 5), (2, 4), (2, 5)];
    assert_eq!(Sources::of(&learn, 3), Sources::with(&exact, &any, false));
    assert_eq!(
        Sources::of(&learn, 1),
        Sources::with(&[on_group(0, 3, 2)], &[(0, 5)], false),
        "a plugin with one group"
    );
}

#[test]
fn a_mapping_on_one_group_ignores_its_controller_on_another_and_lets_that_slot_go() {
    let pool = Pool::new(2);
    let first = Sources::with(&[on_group(0, 4, 300)], &[], false);
    assert_eq!(
        report(&pool, on_group(1, 4, 300), &first),
        Reported::Ignored
    );
    let both = Sources::with(&[on_group(0, 4, 300), on_group(1, 4, 300)], &[], false);
    assert_eq!(pool.reconcile(&both), MOVED);
    assert_eq!(
        pool.reconcile(&first),
        MOVED,
        "the second group's is let go"
    );
    assert_eq!(bound(&pool), [on_group(0, 4, 300)]);
}

#[test]
#[cfg_attr(miri, ignore = "fills the pool, which is safe code")]
fn a_full_pool_binds_a_new_mapping_only_once_the_host_has_read_the_list() {
    let pool = Pool::new(1);
    let mapped: Vec<_> = (0..POOL as u16)
        .map(|number| controller(0, number))
        .collect();
    assert_eq!(pool.reconcile(&Sources::with(&mapped, &[], false)), MOVED);
    // One mapping gives way to another, and the host may still send the old
    // controller to the slot that it let go.
    let mut swapped = mapped[1..].to_vec();
    swapped.push(controller(0, 500));
    let swapped = Sources::with(&swapped, &[], false);
    assert_eq!(
        pool.reconcile(&swapped),
        MOVED,
        "waiting, which is no fault"
    );
    assert_eq!(slot(&pool, 0), Slot::Released);
    assert!(!bound(&pool).contains(&controller(0, 500)));
    pool.read();
    assert_eq!(pool.reconcile(&swapped), MOVED);
    assert_eq!(slot(&pool, 0), Slot::Mapped(controller(0, 500)));
}

#[test]
fn a_read_that_frees_a_slot_makes_the_next_sync_bind_what_waited() {
    let pool = Pool::new(1);
    for held in &pool.slots {
        pool.set(held, Slot::Released);
    }
    let learn = learning(&[nrpn(7, Some(0), Some(0))]);
    assert_eq!(pool.sync(&learn), STILL, "no slot yet, and no fault");
    assert_eq!(bound(&pool), []);
    // Learn hasn't changed, but the host's read freed the slots.
    pool.read();
    assert_eq!(pool.sync(&learn), MOVED);
    assert_eq!(bound(&pool), [controller(0, 7)]);
}

#[test]
fn a_controller_reported_while_armed_is_kept_by_a_mapping_on_any_channel() {
    let pool = Pool::new(1);
    let knob = controller(5, 77);
    assert_eq!(
        report(&pool, knob, &Sources::with(&[], &[], true)),
        Reported::Bound
    );
    // Learn captured it on any channel, and a later arm doesn't count.
    assert_eq!(
        pool.reconcile(&Sources::with(&[], &[(0, 77)], false)),
        STILL
    );
    assert_eq!(slot(&pool, 0), Slot::Mapped(knob));
}

#[test]
#[cfg_attr(miri, ignore = "fills the pool, which is safe code")]
fn a_full_pool_counts_once_until_it_has_room() {
    let pool = Pool::new(1);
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
    let reported = report(&pool, controller(1, 5), &too_many);
    assert_eq!(reported, Reported::Full { newly: false });
    assert_eq!(pool.reconcile(&Sources::with(&mapped, &[], false)), STILL);
    let reported = report(&pool, controller(1, 5), &Sources::with(&mapped, &[], true));
    assert_eq!(reported, Reported::Full { newly: true }, "full again");
}

#[test]
#[cfg_attr(miri, ignore = "fills the pool, which is safe code")]
fn a_full_pool_gives_a_controller_kept_for_armed_learn_to_the_one_reported_next() {
    let pool = Pool::new(1);
    let armed = Sources::with(&[], &[], true);
    for number in 0..POOL as u16 {
        assert_eq!(
            report(&pool, controller(0, number), &armed),
            Reported::Bound
        );
    }
    assert_eq!(report(&pool, controller(1, 0), &armed), Reported::Bound);
    assert_eq!(bound(&pool).len(), POOL as usize);
    assert!(bound(&pool).contains(&controller(1, 0)));
    assert!(!bound(&pool).contains(&controller(0, 0)));
}

#[test]
#[cfg_attr(miri, ignore = "fills the pool, which is safe code")]
fn a_full_pool_takes_a_slot_that_no_mapping_keeps_before_one_kept_for_armed_learn() {
    let pool = Pool::new(1);
    let mapped: Vec<_> = (0..POOL as u16)
        .map(|number| controller(0, number))
        .collect();
    assert_eq!(pool.reconcile(&Sources::with(&mapped, &[], false)), MOVED);
    // A mapping went, and no tick has let its slot go yet.
    let fewer = Sources::with(&mapped[1..], &[], true);
    assert_eq!(report(&pool, controller(1, 5), &fewer), Reported::Bound);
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
