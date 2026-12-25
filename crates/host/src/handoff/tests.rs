//! Which value a processor has, and when and on which thread each one is
//! freed. The engine's side of it is in `engine/tests/handoff.rs`.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;

use hapto_params::audio_thread;
#[cfg(debug_assertions)]
use hapto_testkit::contract::expect_contract_panic;
use hapto_testkit::sync::{Latch, PATIENCE};

use super::{Handoff, HandoffReceiver, Handoffs, Sent};

/// What [`Freed::take`] returns once nothing was freed.
const NONE: [u32; 0] = [];

/// Each value freed, in order, and whether the audio thread freed it.
#[derive(Clone, Default)]
struct Freed(Arc<Mutex<Vec<(u32, bool)>>>);

impl Freed {
    /// Returns a value numbered `number`, which notes its drop here.
    fn value(&self, number: u32) -> Value {
        Value {
            number,
            freed: self.clone(),
            faulty: false,
        }
    }

    /// Returns one whose drop then panics.
    fn faulty(&self, number: u32) -> Value {
        let mut value = self.value(number);
        value.faulty = true;
        value
    }

    fn lock(&self) -> MutexGuard<'_, Vec<(u32, bool)>> {
        self.0.lock().expect("nothing panics while it is locked")
    }

    /// Takes the numbers of the values freed since the last call.
    fn take(&self) -> Vec<u32> {
        let freed = std::mem::take(&mut *self.lock());
        assert!(freed.iter().all(|&(_, audio)| !audio), "{freed:?}");
        freed.into_iter().map(|(number, _)| number).collect()
    }
}

struct Value {
    number: u32,
    freed: Freed,
    faulty: bool,
}

impl Drop for Value {
    fn drop(&mut self) {
        self.freed
            .lock()
            .push((self.number, audio_thread::is_here()));
        assert!(!self.faulty, "the plugin's drop panics");
    }
}

/// An instance's handoffs, one of them, and what it freed.
fn handoff() -> (Handoffs, Handoff<Value>, Freed) {
    let handoffs = Handoffs::default();
    let handoff = Handoff::new(&handoffs);
    (handoffs, handoff, Freed::default())
}

/// Takes the newest value as a block does, on the audio thread, and returns
/// whether what the processor holds changed.
fn take<T: Send>(receiver: &mut HandoffReceiver<T>) -> bool {
    let _audio = audio_thread::enter();
    receiver.take_newest()
}

/// The number of the value that the processor holds.
fn held(receiver: &mut HandoffReceiver<Value>) -> Option<u32> {
    let _audio = audio_thread::enter();
    receiver.get_mut().map(|value| value.number)
}

/// Sends `value`, with a block that takes the one before it in the middle of
/// the send, after that has looked for a value to free.
fn send_as_it_takes(handoff: &Handoff<Value>, receiver: &mut HandoffReceiver<Value>, value: Value) {
    handoff.shared.update(|state| {
        assert!(take(receiver));
        let number = state.next_number();
        state.give(Some(Box::new(Sent { number, value })));
    });
}

#[test]
fn a_processor_holds_the_newest_value_that_it_took() {
    let (_handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    assert!(!take(&mut receiver), "none was sent");
    assert_eq!(held(&mut receiver), None);

    handoff.send(freed.value(1));
    assert_eq!(held(&mut receiver), None, "not until it takes one");
    assert!(take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(1));
    assert!(!take(&mut receiver), "it has the newest");
    assert_eq!(held(&mut receiver), Some(1));

    receiver.get_mut().expect("a value").number = 10;
    assert_eq!(held(&mut receiver), Some(10), "as the processor left it");
}

#[test]
fn a_value_that_the_processor_replaced_is_freed_at_the_next_tick() {
    let (handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut receiver);
    handoff.send(freed.value(2));
    assert!(take(&mut receiver));
    assert_eq!(freed.take(), NONE, "not in the block");
    handoffs.tick();
    assert_eq!(freed.take(), [1]);
    handoffs.tick();
    assert_eq!(freed.take(), NONE);
}

#[test]
fn a_send_frees_a_value_that_the_processor_replaced_or_never_took() {
    let (_handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut receiver);
    handoff.send(freed.value(2));
    take(&mut receiver);
    handoff.send(freed.value(3));
    assert_eq!(freed.take(), [1], "replaced by the second");
    handoff.send(freed.value(4));
    assert_eq!(freed.take(), [3], "never taken");
    assert!(take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(4));
}

#[test]
fn a_take_waits_for_the_tick_while_the_value_replaced_before_is_not_freed() {
    let (handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut receiver);
    handoff.send(freed.value(2));
    send_as_it_takes(&handoff, &mut receiver, freed.value(3));
    assert!(!take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(2));
    handoffs.tick();
    assert_eq!(freed.take(), [1]);
    assert!(take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(3));
}

#[test]
fn a_value_waits_for_the_first_processor() {
    let (_handoffs, handoff, freed) = handoff();
    handoff.send(freed.value(1));
    handoff.send(freed.value(2));
    assert_eq!(freed.take(), [1]);
    let mut receiver = handoff.receiver();
    assert!(take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(2));
}

#[test]
fn the_next_processor_gets_the_value_of_the_last_one() {
    let (_handoffs, handoff, freed) = handoff();
    let mut first = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut first);
    drop(first);
    let mut second = handoff.receiver();
    assert!(take(&mut second), "a new value to this processor");
    assert_eq!(held(&mut second), Some(1));
    drop(second);
    let mut third = handoff.receiver();
    assert!(take(&mut third));
    assert_eq!(held(&mut third), Some(1));
    assert_eq!(freed.take(), NONE);
    drop((third, handoff));
    assert_eq!(freed.take(), [1]);
}

#[test]
fn the_next_processor_gets_a_value_that_the_last_one_never_took() {
    let (_handoffs, handoff, freed) = handoff();
    let mut first = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut first);
    handoff.send(freed.value(2));
    drop(first);
    assert_eq!(freed.take(), [1], "the first processor's");
    let mut second = handoff.receiver();
    assert!(take(&mut second));
    assert_eq!(held(&mut second), Some(2));
}

#[test]
fn a_dropped_processor_frees_each_value_that_a_newer_one_replaced() {
    let (_handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut receiver);
    handoff.send(freed.value(2));
    send_as_it_takes(&handoff, &mut receiver, freed.value(3));
    // It has the second, which is out of date, and the first went back.
    drop(receiver);
    assert_eq!(freed.take(), [2, 1], "with no tick");
    handoff.send(freed.value(4));
    assert_eq!(freed.take(), [3], "which waited for the next processor");
}

#[test]
fn a_processor_gets_the_value_of_the_one_it_replaces_while_that_plays() {
    let (_handoffs, handoff, freed) = handoff();
    let mut old = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut old);
    let mut new = handoff.receiver();
    assert!(!take(&mut old));
    assert_eq!(held(&mut old), Some(1), "the old one plays on");
    assert!(!take(&mut new));
    drop(old);
    assert!(take(&mut new));
    assert_eq!(held(&mut new), Some(1));
}

#[test]
fn a_new_processor_gets_a_value_that_the_one_it_replaces_never_took() {
    let (_handoffs, handoff, freed) = handoff();
    let mut old = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut old);
    handoff.send(freed.value(2));
    let mut new = handoff.receiver();
    assert!(!take(&mut old), "the old one takes no more");
    assert!(take(&mut new));
    assert_eq!(held(&mut new), Some(2));
    drop(old);
    assert_eq!(freed.take(), [1]);
    assert!(!take(&mut new));
}

#[test]
fn a_value_sent_after_a_new_processor_is_made_goes_to_that_one() {
    let (_handoffs, handoff, freed) = handoff();
    let mut old = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut old);
    let mut new = handoff.receiver();
    handoff.send(freed.value(2));
    assert!(!take(&mut old));
    drop(old);
    assert_eq!(freed.take(), [1], "older than the new one's");
    assert!(take(&mut new));
    assert_eq!(held(&mut new), Some(2));
}

#[test]
fn a_value_goes_to_the_next_processor_though_the_last_to_drop_had_it() {
    let (_handoffs, handoff, freed) = handoff();
    let mut kept = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut kept);
    // A plugin that keeps the processor of one activation through the next.
    drop(handoff.receiver());
    drop(kept);
    let mut next = handoff.receiver();
    assert!(take(&mut next));
    assert_eq!(held(&mut next), Some(1));
}

#[test]
fn a_clear_takes_the_value_from_the_processor() {
    let (handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut receiver);
    handoff.clear();
    assert_eq!(
        held(&mut receiver),
        Some(1),
        "not before it takes the change"
    );
    assert!(take(&mut receiver), "what it holds changed");
    assert_eq!(held(&mut receiver), None);
    handoffs.tick();
    assert_eq!(freed.take(), [1]);
    handoff.send(freed.value(2));
    assert!(take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(2));
}

#[test]
fn a_clear_frees_a_value_that_no_processor_took() {
    let (_handoffs, handoff, freed) = handoff();
    handoff.send(freed.value(1));
    handoff.clear();
    assert_eq!(freed.take(), [1], "waiting for the first processor");
    let mut receiver = handoff.receiver();
    assert!(!take(&mut receiver));
    handoff.send(freed.value(2));
    handoff.clear();
    assert_eq!(freed.take(), [2], "waiting for the block");
    take(&mut receiver);
    assert_eq!(held(&mut receiver), None);
}

#[test]
fn a_value_cleared_for_an_activation_does_not_reach_its_processor() {
    let (_handoffs, handoff, freed) = handoff();
    let mut first = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut first);
    // Its processor drops first, as a host that deactivates has it.
    drop(first);
    handoff.clear();
    assert_eq!(freed.take(), [1]);
    let mut second = handoff.receiver();
    assert!(!take(&mut second));
    handoff.send(freed.value(2));
    take(&mut second);
    // Its processor drops last, as in a plugin that keeps it for a while.
    handoff.clear();
    let mut third = handoff.receiver();
    drop(second);
    assert_eq!(freed.take(), [2]);
    assert!(!take(&mut third));
    handoff.send(freed.value(3));
    take(&mut third);
    // The same, but cleared after the receiver is made.
    let mut fourth = handoff.receiver();
    handoff.clear();
    drop(third);
    assert_eq!(freed.take(), [3]);
    take(&mut fourth);
    assert_eq!(held(&mut fourth), None);
}

#[test]
fn the_last_value_is_freed_with_the_last_handle() {
    let (handoffs, handoff, freed) = handoff();
    let clone = handoff.clone();
    let mut receiver = handoff.receiver();
    handoff.send(freed.value(1));
    take(&mut receiver);
    drop(handoff);
    clone.send(freed.value(2));
    take(&mut receiver);
    drop(clone);
    assert_eq!(held(&mut receiver), Some(2), "the processor plays on");
    handoffs.tick();
    assert_eq!(freed.take(), [1], "and the tick still frees");
    drop(receiver);
    assert_eq!(freed.take(), [2]);
}

#[test]
fn a_tick_forgets_a_handoff_that_has_dropped() {
    let (handoffs, first, _) = handoff();
    let _second = Handoff::<u32>::new(&handoffs);
    drop(first);
    handoffs.tick();
    assert_eq!(handoffs.lock().len(), 1);
}

#[test]
fn a_value_whose_drop_panics_leaves_the_others_to_the_next_tick() {
    let (handoffs, handoff, freed) = handoff();
    let mut receiver = handoff.receiver();
    handoff.send(freed.faulty(1));
    take(&mut receiver);
    handoff.send(freed.faulty(2));
    send_as_it_takes(&handoff, &mut receiver, freed.value(3));
    // It has the second, which is out of date, and the first went back.
    let dropped = panic::catch_unwind(AssertUnwindSafe(|| drop(receiver)));
    assert!(dropped.is_err());
    assert_eq!(freed.take(), [2], "one, since a second panic would abort");
    let ticked = panic::catch_unwind(AssertUnwindSafe(|| handoffs.tick()));
    assert!(ticked.is_err());
    assert_eq!(freed.take(), [1]);
    handoffs.tick();
    assert_eq!(freed.take(), NONE, "each once");

    let mut next = handoff.receiver();
    assert!(take(&mut next), "and the handoff goes on");
    assert_eq!(held(&mut next), Some(3));
}

#[test]
fn a_drop_that_panics_in_a_tick_leaves_the_other_handoffs_to_the_next_one() {
    let (handoffs, first, freed) = handoff();
    let second = Handoff::new(&handoffs);
    let mut receivers = [first.receiver(), second.receiver()];
    for (handoff, receiver) in [&first, &second].into_iter().zip(&mut receivers) {
        handoff.send(freed.faulty(1));
        take(receiver);
        handoff.send(freed.value(2));
        take(receiver);
    }
    for _ in 0..2 {
        let ticked = panic::catch_unwind(AssertUnwindSafe(|| handoffs.tick()));
        assert!(ticked.is_err());
        assert_eq!(freed.take(), [1]);
    }
    handoffs.tick();
    assert_eq!(freed.take(), NONE);
}

/// A value whose drop runs a call, if it has one.
struct Calling(Option<Box<dyn FnOnce() + Send>>);

impl Drop for Calling {
    fn drop(&mut self) {
        if let Some(call) = self.0.take() {
            call();
        }
    }
}

/// Runs `steps`, which free a value whose drop calls its handoff and makes
/// another of the same instance, and fails unless they finish and free it. A
/// value freed under a lock deadlocks its thread, which is then left behind.
fn frees(what: &str, steps: impl FnOnce(&Handoffs, &Handoff<Calling>, Calling) + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let worker = thread::spawn(move || {
        let handoffs = Arc::new(Handoffs::default());
        let handoff = Handoff::new(&handoffs);
        let freed = Arc::new(AtomicBool::new(false));
        let call = {
            let (handoffs, handoff) = (Arc::clone(&handoffs), handoff.clone());
            let freed = Arc::clone(&freed);
            move || {
                handoff.send(Calling(None));
                let _another = Handoff::<u32>::new(&handoffs);
                freed.store(true, Ordering::Relaxed);
            }
        };
        steps(&handoffs, &handoff, Calling(Some(Box::new(call))));
        assert!(freed.load(Ordering::Relaxed), "the value wasn't freed");
        let _ = done.send(());
    });
    match finished.recv_timeout(PATIENCE) {
        Ok(()) | Err(RecvTimeoutError::Disconnected) => {
            if let Err(panic) = worker.join() {
                panic::resume_unwind(panic);
            }
        }
        Err(RecvTimeoutError::Timeout) => panic!("{what} freed a value under a lock"),
    }
}

#[test]
fn a_value_s_drop_may_call_its_handoff_whatever_frees_it() {
    frees("a send", |_, handoff, value| {
        handoff.send(value);
        handoff.send(Calling(None));
    });
    frees("a clear", |_, handoff, value| {
        handoff.send(value);
        handoff.clear();
    });
    frees("a receiver's drop", |_, handoff, value| {
        let mut receiver = handoff.receiver();
        handoff.send(value);
        take(&mut receiver);
        handoff.send(Calling(None));
        drop(receiver);
    });
    // The processor replaces the value before each of these.
    let replace = |handoff: &Handoff<Calling>, value| {
        let mut receiver = handoff.receiver();
        for value in [value, Calling(None)] {
            handoff.send(value);
            take(&mut receiver);
        }
        receiver
    };
    frees("a tick", move |handoffs, handoff, value| {
        let _receiver = replace(handoff, value);
        handoffs.tick();
    });
    frees("a new receiver", move |_, handoff, value| {
        let _receiver = replace(handoff, value);
        handoff.receiver();
    });
}

#[test]
fn a_value_may_be_one_that_only_one_thread_at_a_time_may_use() {
    fn any_thread_shares<T: Send + Sync>(_: &T) {}
    fn goes_to_the_audio_thread<T: Send>(_: &T) {}
    let handoff = Handoff::<Cell<u32>>::new(&Handoffs::default());
    any_thread_shares(&handoff);
    goes_to_the_audio_thread(&handoff.receiver());
}

#[cfg(debug_assertions)]
#[test]
fn a_handoff_is_refused_on_the_audio_thread() {
    let handoff = Handoff::new(&Handoffs::default());
    let receiver = handoff.receiver();
    let refused = "a Handoff call must not run on the audio thread";
    let dropped = "dropping a HandoffReceiver must not run on the audio thread";
    let _audio = audio_thread::enter();
    expect_contract_panic(refused, || handoff.send(1));
    expect_contract_panic(refused, || handoff.clear());
    expect_contract_panic(refused, || drop(handoff.receiver()));
    expect_contract_panic(dropped, || drop(receiver));
}

/// An audio thread takes values as fast as it can while the main thread sends
/// them and ticks, through many activations. Miri finds a data race here if
/// the hand-off's orderings are too weak.
#[test]
fn every_value_is_freed_once_while_two_threads_hand_them_over() {
    // Miri runs each far more slowly.
    const ACTIVATIONS: u32 = if cfg!(miri) { 20 } else { 50 };
    const SENDS: u32 = if cfg!(miri) { 4 } else { 2_000 };
    let (handoffs, handoff, freed) = handoff();
    let mut number = 0;
    for _ in 0..ACTIVATIONS {
        let mut receiver = handoff.receiver();
        let (started, playing) = (Latch::new(1), AtomicBool::new(true));
        let receiver = thread::scope(|scope| {
            let audio = scope.spawn(|| {
                let mut last = None;
                started.count_down();
                while playing.load(Ordering::Acquire) {
                    let took = take(&mut receiver);
                    let now = held(&mut receiver);
                    assert!(if took { now > last } else { now == last });
                    last = now;
                }
                receiver
            });
            started.wait();
            for _ in 0..SENDS {
                number += 1;
                handoff.send(freed.value(number));
                handoffs.tick();
            }
            playing.store(false, Ordering::Release);
            audio.join().expect("the audio thread")
        });
        drop(receiver);
    }
    let mut receiver = handoff.receiver();
    assert!(take(&mut receiver));
    assert_eq!(held(&mut receiver), Some(number), "the newest");
    drop((receiver, handoff));
    let mut all = freed.take();
    all.sort_unstable();
    assert_eq!(all, (1..=number).collect::<Vec<_>>(), "each once");
}
