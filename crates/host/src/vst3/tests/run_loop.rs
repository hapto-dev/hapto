//! Tests the engine's timer on a host's run loop, through a component: a timer
//! that runs until release, a second start, a tick on the wrong thread, a
//! release inside a tick or on another thread, a release past panics as
//! waiting closures drop, a release from inside one of the closures, a release
//! under the audio thread's mark, and a run loop that refuses the timer. Then
//! where a
//! Linux host passes its run loop: in the factory's context, in
//! `initialize`'s, only in views' frames, or nowhere.

use std::cell::{Cell, RefCell};

use ::vst3::Steinberg::Vst::{
    IComponent, IComponentHandler, IComponentTrait, IEditController, IEditControllerTrait,
};
use ::vst3::Steinberg::{FUnknown, IPluginFactory3Trait, kResultOk};
use ::vst3::{ComPtr, ComWrapper};

use super::super::component::{Clock, Component};
use super::super::factory::Factory;
use super::super::{RunLoopIn, TestHost, TestRunLoop};
use super::{Blank, Probe, Releaser, ShapedProcessor, initialized, probe};
use crate::faults::{thread_faults, written};
use crate::{Editor, EditorParts, Ended, Parts, Plugin, PluginInfo, ProcessSetup};

/// Returns a component, initialized on this thread, whose timer runs on a
/// run loop that the test fires, and the run loop.
fn on_a_run_loop() -> (ComWrapper<Component<Probe>>, ComWrapper<TestRunLoop>) {
    let component = initialized();
    let run_loop = TestRunLoop::new();
    component.start_timer(TestRunLoop::source(&run_loop));
    (component, run_loop)
}

#[test]
fn a_run_loop_timer_ticks_the_plugin_until_the_instance_is_released() {
    let (component, run_loop) = on_a_run_loop();
    let idles = probe(|state| state.idles);
    run_loop.fire();
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles + 2);
    drop(component);
    assert!(
        run_loop.intervals().is_empty(),
        "the release unregistered it"
    );
}

#[test]
fn a_timer_start_while_one_runs_starts_none() {
    let (component, run_loop) = on_a_run_loop();
    let other = TestRunLoop::new();
    component.start_timer(TestRunLoop::source(&other));
    assert!(other.intervals().is_empty(), "the second run loop has none");
    assert_eq!(run_loop.intervals().len(), 1, "the first timer runs on");
}

#[test]
fn a_tick_on_the_wrong_thread_counts_one_fault_and_detaches_the_timer() {
    let (component, run_loop) = on_a_run_loop();
    let faults = component.faults();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..3 {
                run_loop.fire();
            }
        });
    });
    assert_eq!(component.faults(), faults + 1, "counted once");
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(
        probe(|state| state.idles),
        idles,
        "detached on this thread too"
    );
    drop(component);
    assert!(
        run_loop.intervals().is_empty(),
        "the release still unregistered it"
    );
}

/// A release from a host callback inside a tick leaks the engine, timer
/// included, and must detach the timer from its tick.
#[test]
fn a_release_inside_a_run_loop_tick_detaches_the_timer() {
    let (component, run_loop) = on_a_run_loop();
    let handle = component.timer_handle().expect("a timer");
    let plugin = component.to_com_ptr::<IComponent>().expect("a component");
    let controller = component
        .to_com_ptr::<IEditController>()
        .expect("its own controller");
    drop(component);
    let releaser = ComWrapper::new(Releaser::default());
    let handler = releaser
        .as_com_ref::<IComponentHandler>()
        .expect("a handler")
        .as_ptr();
    // SAFETY: the component is alive while `plugin` and `controller` hold
    // their references, `handler` is a live `IComponentHandler` that the
    // component takes a reference to, and this is the component's main
    // thread.
    unsafe {
        assert_eq!(controller.setComponentHandler(handler), kResultOk);
        assert_eq!(plugin.setActive(1), kResultOk);
    }
    drop(controller);
    *releaser.instance.borrow_mut() = Some(plugin);
    probe(|state| state.edit = Some(("gain", 6.0)));
    run_loop.fire();
    assert!(
        releaser.instance.borrow().is_none(),
        "released inside the tick"
    );
    assert!(handle.is_detached(), "the leaked timer never ticks again");
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles);
    assert_eq!(probe(|state| state.drops), 0, "the plugin leaked");
}

/// A release on another thread leaks the engine, timer included, and must
/// detach the timer from its tick from there.
#[test]
fn a_release_on_another_thread_detaches_the_run_loop_timer() {
    let (component, run_loop) = on_a_run_loop();
    let handle = component.timer_handle().expect("a timer");
    let plugin = component.to_com_ptr::<IComponent>().expect("a component");
    drop(component);
    let faults = std::thread::spawn(move || {
        let faults = thread_faults();
        drop(plugin);
        thread_faults() - faults
    })
    .join()
    .expect("released there");
    assert_eq!(faults, 1);
    assert!(handle.is_detached(), "the leaked timer never ticks again");
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles);
    assert_eq!(probe(|state| state.drops), 0, "the plugin leaked");
}

/// Panics as it drops, as a value with a debug assertion of the plugin's own
/// may.
struct PanicsOnDrop;

impl Drop for PanicsOnDrop {
    fn drop(&mut self) {
        panic!("a captured value's drop's bug");
    }
}

/// A release drops the closures that still wait for the tick. A panic in the
/// drop of what one captured is caught on its own, so the rest of the release
/// still runs: the timer stops and the plugin drops.
#[test]
fn a_panic_as_a_waiting_closure_drops_leaves_the_rest_of_the_release_to_run() {
    let (component, run_loop) = on_a_run_loop();
    let handle = probe(|state| state.handle.take()).expect("the plugin's handle");
    let captured = PanicsOnDrop;
    let posted = handle.post(move |_| {
        let _ = &captured;
    });
    assert_eq!(posted, Ok(()));
    let faults = thread_faults();
    drop(component);
    assert_eq!(thread_faults(), faults + 1, "the drop's panic, caught");
    assert_eq!(probe(|state| state.drops), 1, "the plugin dropped");
    assert_eq!(handle.post(|_| ()), Err(Ended), "the mailbox closed");
    assert!(
        run_loop.intervals().is_empty(),
        "the release unregistered the timer"
    );
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles, "and nothing ticks it");
}

/// A second panic while the first unwinds would abort the host's process, so
/// each waiting closure drops in a guard of its own.
#[test]
fn panics_as_two_waiting_closures_drop_each_count_and_the_release_still_runs() {
    let (component, run_loop) = on_a_run_loop();
    let handle = probe(|state| state.handle.take()).expect("the plugin's handle");
    for _ in 0..2 {
        let captured = PanicsOnDrop;
        let posted = handle.post(move |_| {
            let _ = &captured;
        });
        assert_eq!(posted, Ok(()));
    }
    let faults = thread_faults();
    drop(component);
    assert_eq!(thread_faults(), faults + 2, "each drop's panic, caught");
    assert_eq!(probe(|state| state.drops), 1, "the plugin dropped");
    assert_eq!(handle.post(|_| ()), Err(Ended), "the mailbox closed");
    assert!(
        run_loop.intervals().is_empty(),
        "the release unregistered the timer"
    );
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles, "and nothing ticks it");
}

thread_local! {
    /// The instance's last reference, which a closure drops.
    static LAST: Cell<Option<ComPtr<IComponent>>> = const { Cell::new(None) };
}

/// A closure's dialog runs the host's messages, so the host can release the
/// instance while the closure runs. The closures behind it, which the tick
/// took before the release, each drop in a guard of their own too.
#[test]
fn a_release_inside_a_closure_catches_each_panic_as_those_behind_it_drop() {
    let (component, run_loop) = on_a_run_loop();
    let handle = probe(|state| state.handle.take()).expect("the plugin's handle");
    LAST.set(component.to_com_ptr::<IComponent>());
    drop(component);
    assert_eq!(handle.post(|_| drop(LAST.take())), Ok(()));
    for _ in 0..2 {
        let captured = PanicsOnDrop;
        let posted = handle.post(move |_| {
            let _ = &captured;
        });
        assert_eq!(posted, Ok(()));
    }
    let faults = thread_faults();
    run_loop.fire();
    assert_eq!(thread_faults(), faults + 2, "each drop's panic, caught");
    assert_eq!(handle.post(|_| ()), Err(Ended), "the instance has ended");
    assert_eq!(probe(|state| state.drops), 0, "the plugin leaked");
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles, "and nothing ticks it");
}

/// A host that releases an inactive instance under the audio thread's mark
/// still ends it whole: the mailbox closes, the timer stops and the plugin
/// drops. The engine's free runs under the mark too, so in a debug build
/// `AudioParams`' own check panics there, and the plugin drops as that panic
/// unwinds. An active instance leaks at its deactivation, with its mailbox
/// closed and its timer stopped.
#[cfg(debug_assertions)]
#[test]
fn a_release_under_the_audio_thread_s_mark_closes_the_mailbox_and_runs_on() {
    let (component, run_loop) = on_a_run_loop();
    let handle = probe(|state| state.handle.take()).expect("the plugin's handle");
    let faults = thread_faults();
    {
        let _audio = hapto_params::audio_thread::enter();
        drop(component);
    }
    assert_eq!(thread_faults(), faults + 1, "the free's panic, caught");
    assert_eq!(probe(|state| state.drops), 1, "the plugin dropped");
    assert_eq!(handle.post(|_| ()), Err(Ended), "the mailbox closed");
    assert!(
        run_loop.intervals().is_empty(),
        "the release unregistered the timer"
    );
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(probe(|state| state.idles), idles, "and nothing ticks it");
}

/// A faulty host may refuse the timer but keep its handler and call it later.
#[test]
fn a_run_loop_that_refuses_the_timer_counts_a_fault_and_never_ticks_it() {
    let component = initialized();
    let run_loop = TestRunLoop::refusing();
    let faults = component.faults();
    component.start_timer(TestRunLoop::source(&run_loop));
    assert_eq!(component.faults(), faults + 1, "the refusal counted");
    assert!(component.timer_handle().is_none());
    let idles = probe(|state| state.idles);
    run_loop.fire();
    assert_eq!(
        probe(|state| state.idles),
        idles,
        "the kept handler reaches no tick"
    );
}

/// A plugin with an editor that does nothing, whose idles this thread counts,
/// and whose idle runs, once, the closure that a test puts in `IN_IDLE`.
struct Framed;

thread_local! {
    static FRAMED_IDLES: Cell<u32> = const { Cell::new(0) };
    static IN_IDLE: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}

/// How many times this thread's `Framed` instances idled.
fn framed_idles() -> u32 {
    FRAMED_IDLES.with(Cell::get)
}

impl Plugin for Framed {
    const INFO: PluginInfo = Probe::INFO;
    type Params = ();
    type Processor = ShapedProcessor;

    fn new((): (), _: Parts) -> Self {
        FRAMED_IDLES.with(|idles| idles.set(0));
        Framed
    }

    fn activate(&mut self, _: &ProcessSetup) -> ShapedProcessor {
        unreachable!("never activated")
    }

    fn idle(&mut self) {
        FRAMED_IDLES.with(|idles| idles.set(idles.get() + 1));
        if let Some(run) = IN_IDLE.with(|run| run.borrow_mut().take()) {
            run();
        }
    }

    fn editor(&mut self, _parts: &EditorParts) -> Option<Box<dyn Editor>> {
        Some(Box::new(Blank))
    }
}

/// The line that says the host passed the plugin no run loop.
const NO_RUN_LOOP: &str = "hapto: Probe: the host passed the plugin no run loop, so the plugin \
                           ticks only while its editor is open.";

#[test]
fn a_run_loop_in_either_context_ticks_the_plugin_with_no_editor_open() {
    for place in [RunLoopIn::Factory, RunLoopIn::Initialize] {
        written();
        let host = TestHost::<Framed>::on_run_loop(place);
        assert_eq!(host.run_loop().intervals(), [16], "{place:?}");
        host.fire_run_loop_timers();
        host.fire_run_loop_timers();
        assert_eq!(framed_idles(), 2, "{place:?}");
        assert!(written().is_empty(), "no line about a missing run loop");
    }
}

/// A host may set the factory's context again. The instances made after take
/// the last one's run loop, or look for one at `initialize` when it offers
/// none.
#[test]
fn the_factory_keeps_the_run_loop_of_the_last_context_it_was_given() {
    let factory = Factory::<Framed>::new();
    let run_loop = TestRunLoop::new();
    let with_run_loop = run_loop.to_com_ptr::<FUnknown>().expect("a context");
    let without = ComWrapper::new(Releaser::default())
        .to_com_ptr::<FUnknown>()
        .expect("a context");
    let clock_after = |context: &ComPtr<FUnknown>| {
        // SAFETY: a live context, which the factory keeps a reference to if
        // it takes its run loop.
        unsafe { factory.setHostContext(context.as_ptr()) };
        factory.instance_clock(Clock::of_run_loop)
    };
    assert!(matches!(clock_after(&with_run_loop), Clock::Timer(_)));
    assert!(matches!(clock_after(&without), Clock::AtInitialize));
    assert!(matches!(clock_after(&with_run_loop), Clock::Timer(_)));
}

/// A view, where the exporter offers one, starts no timer either.
#[test]
fn with_no_run_loop_anywhere_the_plugin_never_ticks() {
    written();
    let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Nowhere);
    let _view = host.view();
    assert!(host.run_loop().intervals().is_empty());
    assert_eq!(written(), [NO_RUN_LOOP]);
}

/// The tests that give views frames, on the systems where the exporter
/// offers a view.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod frames {
    use ::vst3::Steinberg::{IPlugViewTrait, kResultOk};

    use super::{Framed, IN_IDLE, NO_RUN_LOOP, framed_idles};
    use crate::faults::written;
    use crate::vst3::{RunLoopIn, TestHost, TestRunLoop};

    /// Has the next `Framed` idle on this thread run `run`.
    fn in_idle(run: impl FnOnce() + 'static) {
        IN_IDLE.with(|slot| *slot.borrow_mut() = Some(Box::new(run)));
    }

    #[test]
    fn with_the_run_loop_only_in_frames_the_plugin_ticks_while_a_view_has_a_frame() {
        written();
        let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        assert_eq!(written(), [NO_RUN_LOOP]);
        assert!(
            host.run_loop().intervals().is_empty(),
            "no timer before a view"
        );
        let view = host.view().expect("a view");
        assert_eq!(host.run_loop().intervals(), [16]);
        host.fire_run_loop_timers();
        assert_eq!(framed_idles(), 1);
        drop(view);
        assert!(
            host.run_loop().intervals().is_empty(),
            "the timer went with the frame"
        );
        host.fire_run_loop_timers();
        assert_eq!(framed_idles(), 1);
    }

    #[test]
    fn the_timer_moves_to_the_next_frame_s_run_loop_when_the_one_it_runs_from_goes() {
        let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        let (one, two) = (TestRunLoop::new(), TestRunLoop::new());
        let first = host.view_with_run_loop(&one).expect("a view");
        let second = host.view_with_run_loop(&two).expect("another view");
        assert_eq!(
            (one.intervals().len(), two.intervals().len()),
            (1, 0),
            "the first frame's run loop runs it"
        );
        drop(first);
        assert_eq!(
            (one.intervals().len(), two.intervals().len()),
            (0, 1),
            "the second frame's run loop runs it now"
        );
        two.fire();
        assert_eq!(framed_idles(), 1);
        drop(second);
        assert!(two.intervals().is_empty());
    }

    #[test]
    fn a_view_that_sets_its_frame_again_keeps_its_place() {
        let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        let (one, two) = (TestRunLoop::new(), TestRunLoop::new());
        let first = host.view_with_run_loop(&one).expect("a view");
        let _second = host.view_with_run_loop(&two).expect("another view");
        assert_eq!(first.set_frame_again(&one), kResultOk);
        assert_eq!(
            (one.intervals().len(), two.intervals().len()),
            (1, 0),
            "the first view's new frame runs it"
        );
    }

    #[test]
    fn a_frame_set_to_null_takes_the_timer_with_it() {
        let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        let view = host.view().expect("a view");
        // SAFETY: the view is alive while `view` holds it, and a null frame
        // is what a host passes as it lets the frame go.
        let answer = unsafe { view.interface().setFrame(std::ptr::null_mut()) };
        assert_eq!(answer, kResultOk);
        assert!(host.run_loop().intervals().is_empty());
    }

    /// A view whose frame drives the timer may go from inside a tick, as a
    /// host that runs its loop inside one of the plugin's calls lets it. The
    /// timer then stops once that tick has returned.
    #[test]
    fn a_frame_that_goes_inside_a_tick_stops_the_timer_after_the_tick() {
        let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        let view = host.view().expect("a view");
        in_idle(move || drop(view));
        host.fire_run_loop_timers();
        assert_eq!(framed_idles(), 1);
        assert!(host.run_loop().intervals().is_empty());
        host.fire_run_loop_timers();
        assert_eq!(framed_idles(), 1, "and never ticks again");
    }

    /// The same, with the frame going inside another instance's tick, which
    /// the host runs inside the first instance's tick.
    #[test]
    fn a_frame_that_goes_inside_a_nested_tick_stops_the_timer_after_the_outer_tick() {
        let outer = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        let inner = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
        let (outer_loop, inner_loop) = (TestRunLoop::new(), TestRunLoop::new());
        let outer_view = outer.view_with_run_loop(&outer_loop).expect("a view");
        let _inner_view = inner.view_with_run_loop(&inner_loop).expect("a view");
        let nested = inner_loop.clone();
        in_idle(move || {
            in_idle(move || drop(outer_view));
            nested.fire();
        });
        outer_loop.fire();
        assert_eq!(framed_idles(), 2, "both instances ticked");
        assert!(outer_loop.intervals().is_empty(), "the outer timer went");
        outer_loop.fire();
        assert_eq!(framed_idles(), 2, "and never ticks again");
    }
}
