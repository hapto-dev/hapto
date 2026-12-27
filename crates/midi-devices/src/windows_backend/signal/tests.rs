//! Tests that a signal from another thread ends an output thread's wait at
//! once, that the timer never ends one early, and that an open leaves the app
//! in its priority class.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use super::*;

#[test]
fn a_signal_from_another_thread_ends_a_wait_for_it() {
    let signal = Arc::new(Signal::new());
    let setter = Arc::clone(&signal);
    let set = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&set);
    let waiting = thread::spawn(move || {
        // A wait with no timeout ends only when the signal is set. An
        // auto-reset event stays set until a wait takes it, so either order
        // ends the wait, never before the set.
        Timer::new().wait(&signal, None);
        seen.load(Ordering::Acquire)
    });
    set.store(true, Ordering::Release);
    setter.set();
    let after = waiting.join().expect("the waiting thread");
    assert!(after, "the wait ended before the signal was set");
}

#[test]
fn the_timer_ends_a_wait_no_earlier_than_asked() {
    let (signal, timer) = (Signal::new(), Timer::new());
    let mut late = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        timer.wait(&signal, Some(Duration::from_millis(3)));
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(3), "{waited:?}");
        late.push(waited - Duration::from_millis(3));
    }
    late.sort();
    println!(
        "late by {:?} at the median, {:?} at worst",
        late[10], late[19]
    );
}

#[test]
fn an_open_that_raises_the_apps_priority_class_leaves_it_as_it_was() {
    use windows::Win32::System::Threading::ABOVE_NORMAL_PRIORITY_CLASS;

    // SAFETY: the calling process's pseudo handle, which needs no closing.
    let class = || unsafe { GetPriorityClass(GetCurrentProcess()) };
    let before = class();
    let raised = in_its_priority_class(|| {
        // SAFETY: as above, and a class that the call defines.
        unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) }
            .expect("any app may raise itself this far");
        class()
    });
    assert_eq!(raised, ABOVE_NORMAL_PRIORITY_CLASS.0);
    assert_eq!(class(), before);
}
