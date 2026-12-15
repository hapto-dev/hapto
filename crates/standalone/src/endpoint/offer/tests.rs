//! Tests the offer of the app's own endpoint with a maker of the test's own,
//! so no system is needed: the waits between tries, which double up to a
//! minute, the lines, each said once, the stop after three refusals in a
//! row, an endpoint that the system removed made again a second later, with
//! the ids of the one before still the app's own, and the product instance
//! ids of the app's copies.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use hapto_midi_devices::{Device, Direction, EndpointError, EndpointInfo, Identity};

use super::{Made, Maker, Offer};

/// An endpoint that no system holds, whose devices are named after its
/// product instance id, and which is gone once `gone` says so.
struct Fake {
    info: EndpointInfo,
    devices: [Device; 2],
    gone: Rc<Cell<bool>>,
}

impl Made for Fake {
    fn info(&self) -> &EndpointInfo {
        &self.info
    }

    fn devices(&self) -> [&Device; 2] {
        [&self.devices[0], &self.devices[1]]
    }

    fn is_gone(&self) -> bool {
        self.gone.get()
    }
}

/// The ids that a maker was called with, in order, and whether the
/// endpoint that it made last is gone.
#[derive(Default)]
struct Calls {
    ids: RefCell<Vec<String>>,
    gone: Rc<Cell<bool>>,
}

/// Returns a maker that records each call in `calls` and returns what
/// `result` gives for the id that it is called with: an endpoint for
/// `Ok`, or the error.
fn maker(
    calls: &Rc<Calls>,
    result: impl Fn(&str) -> Result<(), EndpointError> + 'static,
) -> Maker<Fake> {
    let calls = Rc::clone(calls);
    Box::new(move |info: EndpointInfo| {
        calls
            .ids
            .borrow_mut()
            .push(info.product_instance_id.clone());
        result(&info.product_instance_id)?;
        calls.gone.set(false);
        let device = |direction| Device::for_tests(&info.product_instance_id, direction);
        Ok(Fake {
            devices: [device(Direction::Input), device(Direction::Output)],
            info,
            gone: Rc::clone(&calls.gone),
        })
    })
}

fn info() -> EndpointInfo {
    EndpointInfo::new("Test Endpoint", "test", Identity::default())
}

/// Ticks `offer` at each of `seconds` after `start`, and returns the
/// seconds at which `calls` grew.
fn tries_at(offer: &mut Offer<Fake>, calls: &Calls, start: Instant, seconds: &[f64]) -> Vec<f64> {
    let mut tried = Vec::new();
    for &second in seconds {
        let before = calls.ids.borrow().len();
        offer.tick(start + Duration::from_secs_f64(second));
        if calls.ids.borrow().len() > before {
            tried.push(second);
        }
    }
    tried
}

#[test]
fn a_failure_that_may_pass_is_tried_again_after_waits_that_double_up_to_a_minute() {
    let calls = Rc::new(Calls::default());
    let start = Instant::now();
    let taken = maker(&calls, |_| Err(EndpointError::Taken));
    let (mut offer, _) = Offer::with_maker("Test", info(), true, taken, start);
    let seconds: Vec<f64> = (0..=4000).map(|tenth| f64::from(tenth) / 10.0).collect();
    let tried = tries_at(&mut offer, &calls, start, &seconds);
    // 2 s after the first try, then 4, 8, 16, 32 and a minute at most.
    assert_eq!(
        tried,
        [
            2.0, 6.0, 14.0, 30.0, 62.0, 122.0, 182.0, 242.0, 302.0, 362.0
        ]
    );
}

#[test]
fn each_line_is_said_once_until_it_changes() {
    let calls = Rc::new(Calls::default());
    let start = Instant::now();
    let taken = maker(&calls, |_| Err(EndpointError::Taken));
    let (mut offer, line) = Offer::with_maker("Test", info(), true, taken, start);
    assert!(
        line.starts_with("Test: offers no MIDI 2.0 endpoint, because another"),
        "{line}"
    );
    let (again, came) = offer.tick(start + Duration::from_secs(2));
    assert_eq!((again, came), (None, false), "the same line, said once");
    assert_eq!(calls.ids.borrow().len(), 2);
}

#[test]
fn a_refusal_stops_the_tries_after_three_in_a_row() {
    let calls = Rc::new(Calls::default());
    let start = Instant::now();
    let refused = maker(&calls, |_| {
        Err(EndpointError::Refused("for a test".to_owned()))
    });
    let (mut offer, _) = Offer::with_maker("Test", info(), true, refused, start);
    let mut lines = Vec::new();
    for second in [2, 6, 14, 30, 62] {
        let (line, _) = offer.tick(start + Duration::from_secs(second));
        lines.extend(line);
    }
    assert_eq!(calls.ids.borrow().len(), 3, "three tries, then none");
    assert_eq!(
        lines,
        [
            "Test: offers no MIDI 2.0 endpoint, because the system refused the MIDI endpoint: for a \
          test, and tries no more after 3 refusals"
        ]
    );
}

#[test]
fn an_endpoint_that_the_system_removed_is_made_again_a_second_later_keeping_its_old_ids() {
    let calls = Rc::new(Calls::default());
    let start = Instant::now();
    // The first copy's id is free at first, and then another copy's, so the
    // endpoint comes back with the second copy's id.
    let first = Rc::new(Cell::new(true));
    let free = Rc::clone(&first);
    let make = maker(&calls, move |id| {
        if id == "test" && !free.replace(false) {
            Err(EndpointError::Taken)
        } else {
            Ok(())
        }
    });
    let (mut offer, line) = Offer::with_maker("Test", info(), false, make, start);
    assert_eq!(
        line,
        "Test: offers the MIDI 2.0 endpoint Test Endpoint, product instance id test"
    );
    let old: Vec<Device> = offer.devices().to_vec();
    assert_eq!(old.len(), 2);
    calls.gone.set(true);
    let gone = start + Duration::from_secs(5);
    let (line, went) = offer.tick(gone);
    assert!(went && offer.devices().is_empty(), "{line:?}");
    assert!(
        line.is_some_and(|line| line.contains("went, because Windows MIDI Services removed it"))
    );
    let soon = offer.tick(gone + Duration::from_millis(900));
    assert_eq!(soon, (None, false), "not yet");
    let (line, came) = offer.tick(gone + Duration::from_secs(1));
    assert!(came, "{line:?}");
    assert_eq!(
        line.as_deref(),
        Some("Test: offers the MIDI 2.0 endpoint Test Endpoint, product instance id test-2")
    );
    let new: Vec<Device> = offer.devices().to_vec();
    assert!(old.iter().chain(&new).all(|device| offer.is_own(device)));
    assert_ne!(old, new);
}

#[test]
fn the_copies_ids_are_the_first_copys_and_with_2_to_9_unless_the_author_fixed_it() {
    let calls = Rc::new(Calls::default());
    let start = Instant::now();
    let (offer, _) = Offer::with_maker("Test", info(), false, maker(&calls, |_| Ok(())), start);
    let mut ids = vec!["test".to_owned()];
    ids.extend((2..=9).map(|copy| format!("test-{copy}")));
    assert_eq!(offer.copies(), ids);
    let (fixed, _) = Offer::with_maker("Test", info(), true, maker(&calls, |_| Ok(())), start);
    assert_eq!(fixed.copies(), ["test"]);
}
