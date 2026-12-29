//! A list of large elements goes through each verb, and through undo and redo
//! of each, on a stack that has room for the copies of one element that the
//! verbs' own arguments and returns make, and for less than one more. A stack
//! overflow ends the whole process, so this test has a binary of its own.

use hapto_params::{List, ParamSet};
use hapto_undo::{Bound, History, UndoSize};

/// The size of an element, 1 MiB.
const LARGE: usize = 1 << 20;
/// The stack of the thread that the list lives on. An optimised build holds
/// one element there at a time, as a `Vec`'s calls do. A build without
/// optimisation holds about six in `List::insert`, whose element goes
/// through two functions that can each hand it back. So half an element is
/// to spare in both, and one more copy in `insert` overflows it. The other
/// verbs hold at most four without optimisation, so one more copy there shows
/// only in an optimised build.
const STACK: usize = if cfg!(debug_assertions) {
    LARGE * 13 / 2
} else {
    LARGE * 3 / 2
};

struct Large([u8; LARGE]);

impl UndoSize for Large {
    fn undo_size(&self) -> usize {
        LARGE
    }
}

/// Returns an element whose bytes are all `byte`.
#[inline(never)]
fn large(byte: u8) -> Large {
    Large([byte; LARGE])
}

/// The first byte of each element.
fn bytes(list: &List<Large>) -> Vec<u8> {
    list.with(|items| items.iter().map(|item| item.0[0]).collect())
}

/// Makes each verb one step, undoes them all and redoes them all.
fn every_verb_and_its_undo() {
    let set = ParamSet::from_decls([]).expect("valid");
    let ui = set.take_ui().expect("the first UI handle");
    let bound = Bound::default().with_max_units(64 * LARGE);
    let history = History::new(&ui, bound).expect("the first history");
    let list = List::new(Vec::new(), &set);
    history
        .enroll_list(&list, "Large")
        .expect("the first enrolment");

    let mut seen = vec![bytes(&list)];
    let mut step = |verb: &dyn Fn()| {
        // `black_box` keeps each verb in a frame of its own. An optimised build
        // would otherwise put them all in this one, whose elements add up.
        std::hint::black_box(verb)();
        history.tick();
        seen.push(bytes(&list));
    };
    step(&|| list.push(large(1)));
    step(&|| assert!(list.insert(0, large(2)).is_ok()));
    step(&|| assert!(list.move_item(0, 1)));
    step(&|| assert!(list.remove(0)));
    step(&|| assert!(list.clear()));
    assert_eq!(seen, [&[][..], &[1], &[2, 1], &[1, 2], &[2], &[]]);

    for before in seen.iter().rev().skip(1) {
        assert_eq!(history.undo(), Ok(true));
        assert_eq!(bytes(&list), *before);
    }
    for after in &seen[1..] {
        assert_eq!(history.redo(), Ok(true));
        assert_eq!(bytes(&list), *after);
    }
}

#[test]
fn large_elements_go_through_each_verb_and_its_undo_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(every_verb_and_its_undo)
        .expect("a thread")
        .join()
        .expect("every verb");
}
