//! Tests the app's own endpoint on CoreMIDI where no endpoint is made, so
//! they run on libtest's threads. The tests that make one run on the main
//! thread, as Apple asks, in `tests/own_endpoint.rs`. These check that:
//! - an endpoint isn't made off the main thread, with a reason that says so;
//! - a second input on an endpoint is refused while one is attached;
//! - a dropped endpoint is never found by its devices' ids, and a send on it
//!   finds it gone without calling CoreMIDI;
//! - the list leaves out what an own endpoint's source or destination is,
//!   and the id of another app's port of the same name never finds it;
//! - what another app sends reaches the attached input, but no UMP Stream
//!   message does;
//! - a registration of the blocks that fails without an error counts as done
//!   only when the endpoint holds exactly the registered blocks, as many, in
//!   their order, each registered to it, with its name and groups, no two
//!   with one id, and static;
//! - a call that CoreMIDI refuses for now with `kMIDINotPermitted` is tried
//!   again, after waits that double from 10 ms up to 200 ms, for 2 s at
//!   most in all for one endpoint's two calls, and no other refusal is.

use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hapto_testkit::sync::wait_until;

use super::{
    Held, HeldBlock, OFF_MAIN_THREAD, Shared, find, holds, is_not_permitted, others_id, own,
    retried, retry_waits,
};
use crate::coremidi::endpoint::{Endpoint as Side, Protocol};
use crate::coremidi::events::Outgoing;
use crate::coremidi::tests::Keys;
use crate::endpoint::stream::Replies;
use crate::error::OpenError;
use crate::id::{DeviceId, Direction};
use crate::ring::ring;
use crate::{
    BlockDirection, EndpointError, EndpointInfo, FunctionBlock, Identity, VirtualEndpoint,
};

/// Returns an endpoint named `name` whose product instance id is `id`, with
/// one block on group 1.
fn info(name: &str, id: &str) -> EndpointInfo {
    EndpointInfo::new(name, id, Identity::default()).with_block(FunctionBlock::new(
        "Synth",
        0,
        1,
        BlockDirection::Bidirectional,
    ))
}

/// Returns what an endpoint keyed `key` shares, with `source` and
/// `destination` as its refs, dropped if `dropped`, made by no system.
fn shared(key: &str, source: u32, destination: u32, dropped: bool) -> Arc<Shared> {
    Arc::new(Shared {
        key: key.to_owned(),
        source: AtomicU32::new(source),
        destination: AtomicU32::new(destination),
        dropped: AtomicBool::new(dropped),
        reading: Mutex::new(None),
        outputs: Mutex::default(),
        replies: Replies::new(&info("Test", key)),
        answer: Mutex::new(Outgoing::new(Protocol::Midi2)),
    })
}

/// Returns the id of the app's own endpoint's input keyed `key`.
fn own_input(key: &str) -> DeviceId {
    DeviceId::new(Direction::Input, &format!("app:{key}"), 0)
}

#[test]
fn an_endpoint_is_refused_off_the_main_thread_with_a_reason_that_says_so() {
    // libtest runs each test on a thread of its own. A macOS before 15 has no
    // UMP endpoint to refuse.
    let made = VirtualEndpoint::new(info("Hapto Own Off Main", "hapto-own-off-main")).err();
    if made != Some(EndpointError::OldMacOs) {
        assert_eq!(
            made,
            Some(EndpointError::Refused(OFF_MAIN_THREAD.to_owned()))
        );
    }
}

#[test]
fn a_second_input_is_refused_while_one_is_attached() {
    let shared = shared("hapto-own-attach", 0, 0, false);
    let (first, _) = ring(16);
    let (second, _) = ring(16);
    assert!(shared.attach(first).is_ok());
    assert!(shared.attach(second).is_err(), "a second input is refused");
    assert!(shared.detach().is_some());
    let (third, _) = ring(16);
    assert!(shared.attach(third).is_ok(), "another opens once it closed");
}

#[test]
fn a_dropped_endpoint_is_never_found_and_a_send_on_it_finds_it_gone() {
    let live = shared("hapto-own-live", 0, 0, false);
    // A source ref that no endpoint has, which CoreMIDI would refuse.
    let dropped = shared("hapto-own-gone", 0x7FFF_FFF0, 0x7FFF_FFF1, true);
    own().extend([Arc::clone(&live), Arc::clone(&dropped)]);
    assert!(find(&own_input("hapto-own-live")).is_some());
    assert!(find(&own_input("hapto-own-gone")).is_none());
    let mut list = Outgoing::new(Protocol::Midi2);
    list.push(0, &[0x4090_3C00, 0xC800_0000]);
    assert_eq!(dropped.send(&list), Err(OpenError::Gone));
    own().retain(|kept| !Arc::ptr_eq(kept, &live) && !Arc::ptr_eq(kept, &dropped));
}

#[test]
fn the_list_leaves_out_an_own_endpoints_source_and_its_destination() {
    let kept = shared("hapto-own-holds", 0x7FFF_FFE0, 0x7FFF_FFE1, false);
    own().push(Arc::clone(&kept));
    assert!(holds(Side(0x7FFF_FFE0)), "its source");
    assert!(holds(Side(0x7FFF_FFE1)), "its destination");
    assert!(!holds(Side(0x7FFF_FFE2)), "another app's");
    own().retain(|other| !Arc::ptr_eq(other, &kept));
}

#[test]
fn an_own_endpoints_side_is_found_only_by_the_id_made_for_it() {
    let keys = Keys::new("own twin", Protocol::Midi2);
    let kept = shared("hapto-own-twin", keys.source, 0, false);
    assert!(kept.is_listed(), "its source is there");
    let find = |id: &DeviceId| crate::coremidi::find(Direction::Input, id);
    // The id of a port with this name that another app has just closed.
    let gone = DeviceId::new(Direction::Input, "virtual:own twin", 0);
    assert_eq!(find(&gone), Some(Side(keys.source)), "another app's");
    own().push(Arc::clone(&kept));
    assert_eq!(find(&gone), None, "the app's own");
    let others = others_id(Side(keys.source), Direction::Input);
    assert_eq!(find(&others), Some(Side(keys.source)));
    drop(keys);
    wait_until("the source to leave", || !kept.is_listed());
    own().retain(|other| !Arc::ptr_eq(other, &kept));
}

#[test]
fn what_another_app_sends_reaches_the_input_but_no_stream_message_does() {
    let shared = shared("hapto-own-receive", 0, 0, false);
    let (producer, mut consumer) = ring(16);
    assert!(shared.attach(producer).is_ok());
    // A note, a Stream Configuration Request and another note in one packet.
    let [note, other] = [[0x4290_3C00, 0xC800_0000], [0x4290_3E00, 0xC800_0000]];
    shared.receive(
        0,
        &[note[0], note[1], 0xF005_0200, 0, 0, 0, other[0], other[1]],
    );
    let mut read = Vec::new();
    while let Some(entry) = consumer.pop() {
        read.push(entry.words);
    }
    assert_eq!(read, [[note[0], note[1], 0, 0], [other[0], other[1], 0, 0]]);
}

/// Returns what an endpoint holds after registering the blocks of `info`
/// with ids from 1, as macOS 15 leaves them.
fn held_as_registered(info: &EndpointInfo) -> Held {
    Held {
        blocks: Some(
            (1..)
                .zip(&info.blocks)
                .map(|(id, block)| HeldBlock {
                    name: Some(block.name.clone()),
                    id,
                    own: true,
                    first_group: block.first_group,
                    groups: block.groups,
                })
                .collect(),
        ),
        fixed: true,
    }
}

#[test]
fn a_registration_without_an_error_counts_only_when_the_endpoint_holds_exactly_its_blocks() {
    let declared = info("Test", "hapto-own-held").with_block(FunctionBlock::new(
        "Arpeggiator",
        2,
        1,
        BlockDirection::Output,
    ));
    let held = held_as_registered(&declared);
    assert!(held.is(&declared.blocks), "{held:?}");
    let changed = |change: fn(&mut Held)| {
        let mut changed = held.clone();
        change(&mut changed);
        changed
    };
    let listed = |change: fn(&mut Vec<HeldBlock>)| {
        let mut changed = held.clone();
        change(changed.blocks.as_mut().expect("a list"));
        changed
    };
    let wrong = [
        ("no list", changed(|held| held.blocks = None)),
        ("not static", changed(|held| held.fixed = false)),
        ("a block missing", listed(|list| drop(list.pop()))),
        (
            "an extra block",
            listed(|list| {
                list.push(list[0].clone());
                list[2].id = 3;
            }),
        ),
        ("the blocks swapped", listed(|list| list.swap(0, 1))),
        (
            "another name",
            listed(|list| list[1].name = Some("Arp".to_owned())),
        ),
        ("no name", listed(|list| list[1].name = None)),
        (
            "another endpoint's block",
            listed(|list| list[0].own = false),
        ),
        (
            "another first group",
            listed(|list| list[1].first_group = 3),
        ),
        ("another span", listed(|list| list[0].groups = 2)),
        ("one id twice", listed(|list| list[1].id = list[0].id)),
    ];
    for (what, held) in wrong {
        assert!(!held.is(&declared.blocks), "{what}: {held:?}");
    }
}

#[test]
fn the_waits_between_tries_double_from_10_ms_up_to_200_ms_for_2_s_at_most() {
    let waits: Vec<u128> = retry_waits().map(|wait| wait.as_millis()).collect();
    assert_eq!(
        waits,
        [10, 20, 40, 80, 160, 200, 200, 200, 200, 200, 200, 200, 200]
    );
}

/// Calls `retried` with `results` in turn, the last one for every later
/// call, and returns what it returned and the waits that it slept.
fn retried_through(
    results: &[Result<u8, &'static str>],
) -> (Result<u8, &'static str>, usize, Vec<Duration>) {
    let mut waited = Duration::ZERO;
    retried_after(results, &mut waited)
}

/// Calls `retried` as [`retried_through`] does, after `waited` that the
/// endpoint's calls waited before.
fn retried_after(
    results: &[Result<u8, &'static str>],
    waited: &mut Duration,
) -> (Result<u8, &'static str>, usize, Vec<Duration>) {
    let mut calls = 0;
    let mut slept = Vec::new();
    let (result, again) = retried(
        || {
            let result = results[calls.min(results.len() - 1)];
            calls += 1;
            result
        },
        |error| *error == "not permitted",
        |wait| slept.push(wait),
        waited,
    );
    assert_eq!(calls, again + 1, "one call, then one for each new try");
    (result, again, slept)
}

#[test]
fn a_call_is_tried_again_only_while_coremidi_refuses_it_for_now() {
    let ms = Duration::from_millis;
    let refused = Err("not permitted");
    assert_eq!(retried_through(&[Ok(1)]), (Ok(1), 0, vec![]));
    assert_eq!(
        retried_through(&[refused, refused, Ok(2)]),
        (Ok(2), 2, vec![ms(10), ms(20)])
    );
    assert_eq!(
        retried_through(&[Err("refused")]),
        (Err("refused"), 0, vec![])
    );
    assert_eq!(
        retried_through(&[refused, Err("refused")]),
        (Err("refused"), 1, vec![ms(10)])
    );
    let (result, again, slept) = retried_through(&[refused]);
    assert_eq!((result, again), (refused, 13));
    assert_eq!(slept, retry_waits().collect::<Vec<_>>());
    assert!(slept.iter().sum::<Duration>() <= Duration::from_secs(2));
}

#[test]
fn the_waits_of_one_endpoints_two_calls_add_up_to_2_s_at_most() {
    let refused = Err("not permitted");
    let mut waited = Duration::ZERO;
    let (_, first, _) = retried_after(&[refused], &mut waited);
    let (_, second, slept) = retried_after(&[refused], &mut waited);
    // The first call waits 1.91 s, and the second the 10, 20 and 40 ms that
    // fit in what is left.
    assert_eq!((first, second), (13, 3));
    assert_eq!(slept.iter().sum::<Duration>(), Duration::from_millis(70));
    assert_eq!(waited, Duration::from_millis(1_980));
    // A call that waited part of it leaves the rest to the next.
    let mut waited = Duration::from_millis(1_500);
    let (_, again, slept) = retried_after(&[refused], &mut waited);
    assert_eq!(
        again, 5,
        "10, 20, 40, 80 and 160 ms fit in the half second left"
    );
    assert_eq!(slept.iter().sum::<Duration>(), Duration::from_millis(310));
}

#[test]
fn only_kmidinotpermitted_is_tried_again() {
    assert!(is_not_permitted("NSOSStatusErrorDomain", -10844));
    assert!(!is_not_permitted("NSOSStatusErrorDomain", -10830));
    assert!(!is_not_permitted("__objc2.missingError", -10844));
}
