//! The bound counts what real gestures keep alive. Each test records real
//! edits and compares the entries kept with a count worked out here from the
//! documented numbers: the bytes that each step books, plus 32 units per step.

use std::sync::Arc;

use hapto_params::{Kind, List, Origin, ParamDecl, ParamSet, ParamSetBuilder, UiParams, Value};
use hapto_undo::{Bound, History};

/// What every step books on top of its values, as `Bound` documents it.
const OVERHEAD: usize = 32;

const EDITS: usize = 800;

fn setup(bound: Bound) -> (Arc<ParamSet>, UiParams, History) {
    let mut builder = ParamSetBuilder::new();
    builder
        .add(ParamDecl::new(
            "gain",
            "Gain",
            Kind::continuous(0.0, 10.0, 1.0, None),
            5.0,
        ))
        .expect("valid");
    let set = builder.build();
    let ui = set.take_ui().expect("the first UI handle");
    let history = History::new(&ui, bound).expect("the first history");
    (set, ui, history)
}

/// How many entries of `units` each fit under `bound`, which prunes the
/// oldest while the total is over the cap.
fn fit(bound: Bound, units: usize) -> usize {
    (bound.max_units / units).max(bound.min_entries)
}

/// How many of the entries that book `units`, oldest first, `bound` keeps.
/// It prunes the oldest while the total is over the cap, so it keeps the
/// longest run of the newest that fits.
fn kept(bound: Bound, units: &[usize]) -> usize {
    let mut total = 0;
    let fitting = units
        .iter()
        .rev()
        .take_while(|&&booked| {
            total += booked;
            total <= bound.max_units
        })
        .count();
    fitting.max(bound.min_entries)
}

/// What a vector of `len` bytes books.
fn vector(len: usize) -> usize {
    size_of::<Vec<u8>>() + len
}

#[test]
fn eight_hundred_parameter_drags_keep_what_the_default_bound_implies() {
    let bound = Bound::default();
    let (set, ui, history) = setup(bound);
    let gain = set.id("gain").expect("declared");
    history.enroll_param(gain).expect("first");
    for edit in 0..EDITS {
        // Consecutive values differ, so every drag changes the value.
        assert!(ui.write(gain, (edit % 9 + 1) as f32));
        history.tick();
    }
    // A step stores the value before and after the drag.
    let units = 2 * size_of::<f32>() + OVERHEAD;
    assert_eq!(units, 40);
    assert_eq!(history.len(), fit(bound, units));
    assert_eq!(history.len(), 750);
}

#[test]
fn eight_hundred_edits_of_a_small_value_keep_what_the_default_bound_implies() {
    let bound = Bound::default();
    let (set, _ui, history) = setup(bound);
    let value = Value::new(0_u64, &set);
    history.enroll(&value, "count").expect("first");
    for edit in 1..=EDITS {
        value.set(edit as u64);
        history.tick();
    }
    // Each step but the first shares its value before with the step ahead
    // of it, which books it, so it books one value. A step of a `u64` books
    // what a parameter's step does, so the bound still trims some of the
    // 800 edits.
    let units = size_of::<u64>() + OVERHEAD;
    assert_eq!(units, 40);
    assert_eq!(history.len(), fit(bound, units));
    assert_eq!(history.len(), 750);
}

#[test]
fn eight_hundred_edits_of_a_64_kib_value_stay_under_the_bound() {
    let bound = Bound::default()
        .with_max_units(1_000_000)
        .with_min_entries(1);
    let (set, _ui, history) = setup(bound);
    let value = Value::new(vec![0_u8; 64 * 1024], &set);
    history.enroll(&value, "wave").expect("first");
    for edit in 1..=EDITS {
        value.set(vec![(edit % 256) as u8; 64 * 1024]);
        history.tick();
    }
    // Each step books its vector after, its handle and its 64 KiB, because
    // the step ahead of it books its vector before. So 15 steps keep 16
    // vectors alive, the oldest of which a pruned step booked, and the value
    // holds the newest of them.
    let units = vector(64 * 1024) + OVERHEAD;
    assert_eq!(history.len(), fit(bound, units));
    assert!(
        history.len() <= 15,
        "the bound holds about a megabyte of steps"
    );
}

#[test]
fn edits_with_a_derived_write_between_them_book_both_of_each_step_s_values() {
    let bound = Bound::default()
        .with_max_units(1_000_000)
        .with_min_entries(1);
    let (set, _ui, history) = setup(bound);
    let value = Value::new(vec![0_u8; 64 * 1024], &set);
    history.enroll(&value, "wave").expect("first");
    for edit in 1..=EDITS {
        value.set(vec![(edit % 128) as u8; 64 * 1024]);
        history.tick();
        // A write derived from the edit, which undo doesn't record, moves the
        // value to a vector that no step holds yet.
        value.set_from(vec![(edit % 128) as u8 + 128; 64 * 1024], Origin::Program);
        history.tick();
    }
    // So each step holds two vectors that no other step holds, and books
    // both.
    let units = 2 * vector(64 * 1024) + OVERHEAD;
    assert_eq!(history.len(), fit(bound, units));
    assert_eq!(
        history.len(),
        7,
        "the bound holds about a megabyte of steps"
    );
}

#[test]
fn edits_with_an_equal_write_between_them_book_both_of_each_step_s_values() {
    let bound = Bound::default()
        .with_max_units(1_000_000)
        .with_min_entries(1);
    let (set, _ui, history) = setup(bound);
    let value = Value::new(vec![0_u8; 64 * 1024], &set);
    history.enroll(&value, "wave").expect("first");
    for edit in 1..=EDITS {
        value.set(vec![(edit % 256) as u8; 64 * 1024]);
        history.tick();
        // A write of an equal vector records no step, but moves the value to
        // a vector that no step holds yet.
        value.set(vec![(edit % 256) as u8; 64 * 1024]);
        history.tick();
    }
    // So each step holds two vectors that no other step holds, and books
    // both.
    let units = 2 * vector(64 * 1024) + OVERHEAD;
    assert_eq!(history.len(), fit(bound, units));
    assert_eq!(
        history.len(),
        7,
        "the bound holds about a megabyte of steps"
    );
}

#[test]
fn gestures_with_a_host_write_in_every_other_book_what_they_hold_and_more() {
    let bound = Bound::default()
        .with_max_units(1_000_000)
        .with_min_entries(1);
    let (set, _ui, history) = setup(bound);
    let value = Value::new(vec![0_u8; 64 * 1024], &set);
    history.enroll(&value, "wave").expect("first");
    for edit in 1..=EDITS {
        let drag = value.begin();
        drag.set(vec![(edit % 128) as u8; 64 * 1024]);
        if edit % 2 == 0 {
            // The host's write after the drag's leaves the gesture alone, but
            // the value holds the host's vector when the gesture closes.
            value.set_from(vec![(edit % 128) as u8 + 128; 64 * 1024], Origin::Host);
        }
        drop(drag);
        history.tick();
    }
    // A gesture after one with a host write starts from the host's vector,
    // which no other step holds, so it books both of its vectors. A gesture
    // with a host write books its value before again, though the step before
    // it books that vector already, because the host's write moved the value
    // with no step. So every step books two vectors, and each pair of steps
    // holds three.
    let units = 2 * vector(64 * 1024) + OVERHEAD;
    assert_eq!(history.len(), fit(bound, units));
    assert_eq!(history.len(), 7);
}

#[test]
fn a_clear_and_one_edit_of_each_value_book_what_they_keep() {
    // Room for three steps that each book two vectors, and for four that
    // each book one.
    let units = 2 * vector(64 * 1024) + OVERHEAD;
    let bound = Bound::default()
        .with_max_units(3 * units)
        .with_min_entries(1);
    let (set, _ui, history) = setup(bound);
    let values: Vec<Value<Vec<u8>>> = (0..4)
        .map(|_| Value::new(vec![0_u8; 64 * 1024], &set))
        .collect();
    for (index, value) in values.iter().enumerate() {
        history
            .enroll(value, &format!("wave {index}"))
            .expect("first");
    }
    for edit in 1..=3 {
        for value in &values {
            value.set(vec![edit; 64 * 1024]);
        }
        history.tick();
    }
    history.clear().expect("idle");
    for value in &values {
        value.set(vec![4; 64 * 1024]);
    }
    history.tick();
    // No step holds the vector that each edit starts from after the clear,
    // so each of the four steps books both of its vectors.
    assert_eq!(history.len(), kept(bound, &[units; 4]));
    assert_eq!(history.len(), 3);
}

#[test]
fn edits_of_a_value_that_grows_or_shrinks_book_each_new_value_once() {
    // The cap is one that a step booking the larger, the smaller, the before
    // or the after of its two values alone, or both, would each fill with a
    // different number of steps.
    let bound = Bound::default().with_max_units(130_000).with_min_entries(1);
    let growing = [1, 2, 4, 8, 16, 32, 64].map(|kib| kib << 10);
    let mut shrinking = growing;
    shrinking.reverse();
    for lens in [growing, shrinking] {
        let (set, _ui, history) = setup(bound);
        let value = Value::new(vec![0_u8; lens[0]], &set);
        history.enroll(&value, "wave").expect("first");
        for &len in &lens[1..] {
            value.set(vec![1_u8; len]);
            history.tick();
        }
        // The first step books both of its vectors, because the value that
        // it starts from is the one enrolled, which no step books. Each later
        // step books its vector after.
        let units: Vec<usize> = (1..lens.len())
            .map(|step| {
                let before = if step == 1 { vector(lens[0]) } else { 0 };
                before + vector(lens[step]) + OVERHEAD
            })
            .collect();
        assert_eq!(history.len(), kept(bound, &units), "{lens:?}");
        assert_eq!(history.len(), 5, "{lens:?}");
    }
}

#[test]
fn eight_hundred_removals_of_64_kib_elements_stay_under_the_bound() {
    let bound = Bound::default()
        .with_max_units(1_000_000)
        .with_min_entries(1);
    let (set, _ui, history) = setup(bound);
    let list = List::new(vec![vec![0_u8; 64 * 1024]; EDITS], &set);
    history.enroll_list(&list, "waves").expect("first");
    for _ in 0..EDITS {
        assert!(list.remove(0));
        history.tick();
    }
    // A removal's step owns the element it took out.
    let units = size_of::<Vec<u8>>() + 64 * 1024 + OVERHEAD;
    assert_eq!(history.len(), fit(bound, units));
}

#[test]
fn a_clear_books_every_element_it_took() {
    // The step owns 100 vectors of 1 KiB; the cap is exactly what they book.
    let units = 100 * (size_of::<Vec<u8>>() + 1024) + OVERHEAD;
    for (max_units, kept) in [(units, 1), (units - 1, 0)] {
        let bound = Bound::default()
            .with_max_units(max_units)
            .with_min_entries(0);
        let (set, _ui, history) = setup(bound);
        let list = List::new(vec![vec![0_u8; 1024]; 100], &set);
        history.enroll_list(&list, "waves").expect("first");
        assert!(list.clear());
        history.tick();
        assert_eq!(history.len(), kept, "cap {max_units}");
    }
}
