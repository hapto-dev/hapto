use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use hapto_testkit::sync::wait_until;

use super::*;

/// Returns a tick that counts its calls, and the count.
fn counting() -> (Tick, Arc<AtomicU32>) {
    let ticks = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&ticks);
    let tick = Box::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    (tick, ticks)
}

#[test]
#[cfg_attr(
    any(miri, not(any(windows, target_os = "macos"))),
    ignore = "no thread timer under Miri or on this system"
)]
fn a_thread_timer_ticks_through_the_threads_loop_until_dropped() {
    let (tick, ticks) = counting();
    let timer = Timer::start(tick, Source::Thread).expect("a timer");
    // About 60 ticks a second are due, but a loaded CI machine ticks late, so
    // the test waits for its ticks and fails only when they don't come.
    wait_until("5 ticks through the thread's loop", || {
        pump(Duration::from_millis(10));
        ticks.load(Ordering::Relaxed) >= 5
    });
    drop(timer);
    let stopped = ticks.load(Ordering::Relaxed);
    pump(Duration::from_millis(100));
    assert_eq!(
        ticks.load(Ordering::Relaxed),
        stopped,
        "no tick after the drop"
    );
}

/// A host's menu or modal window runs the run loop in a mode of its own,
/// which AppKit makes one of the common modes before any timer starts, so the
/// timer ticks there too.
#[cfg(all(target_os = "macos", not(miri)))]
#[test]
fn a_thread_timer_ticks_in_another_common_mode_as_in_a_host_s_menu() {
    let mode = macos::CommonMode::new();
    let (tick, ticks) = counting();
    let _timer = Timer::start(tick, Source::Thread).expect("a timer");
    wait_until("5 ticks in another common mode", || {
        mode.pump(Duration::from_millis(10));
        ticks.load(Ordering::Relaxed) >= 5
    });
}

#[test]
#[cfg_attr(
    any(miri, not(any(windows, target_os = "macos"))),
    ignore = "no thread timer under Miri or on this system"
)]
fn a_detached_thread_timer_never_ticks_again() {
    let (tick, ticks) = counting();
    let timer = Timer::start(tick, Source::Thread).expect("a timer");
    let handle = timer.handle();
    std::thread::spawn(move || handle.detach())
        .join()
        .expect("detached from another thread");
    pump(Duration::from_millis(100));
    assert_eq!(ticks.load(Ordering::Relaxed), 0);
    drop(timer);
}

#[cfg(all(windows, not(miri)))]
#[test]
fn a_detached_timer_s_window_stops_it_at_its_next_message() {
    let timer = Timer::start(Box::new(|| {}), Source::Thread).expect("a timer");
    let Handle::Thread(handle) = timer.handle() else {
        panic!("a thread timer");
    };
    assert!(!handle.is_stopped(), "a running timer's message is due");
    std::thread::spawn(move || handle.detach())
        .join()
        .expect("detached from another thread");
    pump(Duration::from_millis(100));
    assert!(handle.is_stopped(), "none after the one that found no tick");
    drop(timer);
}

/// The timers that a VST3 host's run loop ticks.
#[cfg(feature = "vst3")]
mod run_loop_timers {
    use std::sync::Barrier;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::vst3::TestRunLoop;

    thread_local! {
        /// The timer that a test's tick drops.
        static DROPPED_IN_TICK: std::cell::RefCell<Option<Timer>> =
            const { std::cell::RefCell::new(None) };
    }

    #[test]
    fn a_run_loop_timer_dropped_inside_its_own_tick_stops_once_the_tick_returns() {
        let (counted, ticks) = counting();
        let tick: Tick = Box::new(move || {
            counted();
            DROPPED_IN_TICK.with(|timer| drop(timer.borrow_mut().take()));
        });
        let run_loop = TestRunLoop::new();
        let timer = Timer::start(tick, TestRunLoop::source(&run_loop)).expect("a timer");
        let handle = timer.handle();
        DROPPED_IN_TICK.with(|slot| *slot.borrow_mut() = Some(timer));
        run_loop.fire();
        assert_eq!(ticks.load(Ordering::Relaxed), 1);
        assert!(run_loop.intervals().is_empty(), "unregistered");
        assert!(handle.is_detached());
        run_loop.fire();
        assert_eq!(ticks.load(Ordering::Relaxed), 1, "no tick after the drop");
    }

    /// Returns a run loop, and the source that offers it, as a host hands it
    /// over.
    fn offered() -> (::vst3::ComWrapper<TestRunLoop>, Source) {
        let run_loop = TestRunLoop::new();
        let source = TestRunLoop::source(&run_loop);
        (run_loop, source)
    }

    #[test]
    fn a_run_loop_timer_ticks_each_time_the_loop_calls_it_until_dropped() {
        let (run_loop, source) = offered();
        let (tick, ticks) = counting();
        let timer = Timer::start(tick, source).expect("a timer");
        assert_eq!(run_loop.intervals(), [run_loop::PERIOD_MS]);
        for _ in 0..3 {
            run_loop.fire();
        }
        assert_eq!(ticks.load(Ordering::Relaxed), 3);
        drop(timer);
        assert!(run_loop.intervals().is_empty(), "unregistered");
        run_loop.fire();
        assert_eq!(ticks.load(Ordering::Relaxed), 3, "no tick after the drop");
    }

    #[test]
    fn a_detached_run_loop_timer_never_ticks_again_but_stays_registered_until_dropped() {
        let (run_loop, source) = offered();
        let (tick, ticks) = counting();
        let timer = Timer::start(tick, source).expect("a timer");
        let handle = timer.handle();
        std::thread::spawn(move || handle.detach())
            .join()
            .expect("detached from another thread");
        run_loop.fire();
        assert_eq!(ticks.load(Ordering::Relaxed), 0);
        assert!(timer.handle().is_detached());
        assert_eq!(run_loop.intervals().len(), 1, "the host still holds it");
        drop(timer);
        assert!(run_loop.intervals().is_empty());
    }

    #[test]
    fn a_tick_that_the_run_loop_nests_inside_another_does_nothing() {
        let (run_loop, source) = offered();
        let ticks = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&ticks);
        let nested = run_loop.clone();
        let timer = Timer::start(
            Box::new(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                // A host's nested loop, run from inside the tick.
                nested.fire();
            }),
            source,
        )
        .expect("a timer");
        run_loop.fire();
        run_loop.fire();
        assert_eq!(
            ticks.load(Ordering::Relaxed),
            2,
            "one tick for each outer call"
        );
        drop(timer);
    }

    /// A faulty host may call the timer on another thread while the main
    /// thread drops it. The drop waits for that tick, so no tick runs once the
    /// instance that it reaches may be freed.
    #[test]
    fn a_run_loop_timer_s_drop_waits_for_a_tick_on_another_thread() {
        let (run_loop, source) = offered();
        let started = Arc::new(Barrier::new(2));
        let finished = Arc::new(AtomicBool::new(false));
        let (gate, done) = (Arc::clone(&started), Arc::clone(&finished));
        let timer = Timer::start(
            Box::new(move || {
                gate.wait();
                std::thread::sleep(Duration::from_millis(50));
                done.store(true, Ordering::Release);
            }),
            source,
        )
        .expect("a timer");
        std::thread::scope(|scope| {
            scope.spawn(|| run_loop.fire());
            started.wait();
            drop(timer);
            assert!(finished.load(Ordering::Acquire), "the tick ended first");
        });
    }
}
