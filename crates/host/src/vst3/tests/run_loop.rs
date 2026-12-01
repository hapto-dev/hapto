//! Tests the engine's timer on a host's run loop, through a component: a timer
//! that runs until release, a second start, a tick on the wrong thread, a
//! release inside a tick or on another thread, and a run loop that refuses
//! the timer. Then where a Linux host passes its run loop: in the factory's
//! context, only in views' frames, or nowhere.

use std::cell::{Cell, RefCell};
use std::error::Error;

use ::vst3::ComWrapper;
use ::vst3::Steinberg::Vst::{
    IComponent, IComponentHandler, IComponentTrait, IEditController, IEditControllerTrait,
};
use ::vst3::Steinberg::{IPlugViewTrait, kResultOk};

use super::super::component::Component;
use super::super::{RunLoopIn, TestHost, TestRunLoop};
use super::{Probe, Releaser, ShapedProcessor, initialized, probe};
use crate::faults::{thread_faults, written};
use crate::{Editor, ParentWindow, Parts, Plugin, PluginInfo, ProcessSetup, Size};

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
/// and whose idle runs what a test leaves it once.
struct Framed;

thread_local! {
    static FRAMED_IDLES: Cell<u32> = const { Cell::new(0) };
    static IN_IDLE: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}

/// How many times this thread's `Framed` idled.
fn framed_idles() -> u32 {
    FRAMED_IDLES.with(Cell::get)
}

struct Blank;

impl Editor for Blank {
    fn size(&self) -> Size {
        Size {
            width: 320,
            height: 200,
        }
    }

    fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn close(&mut self) {}
    fn set_size(&mut self, _size: Size) {}
    fn set_scale(&mut self, _scale: f64) {}
    fn tick(&mut self) {}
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

    fn editor(&mut self) -> Option<Box<dyn Editor>> {
        Some(Box::new(Blank))
    }
}

/// The line that says the host passed no run loop to the factory.
const NO_RUN_LOOP: &str = "hapto: Probe: the host passed the plugin's factory no run loop, so \
                           the plugin ticks only while its editor is open.";

#[test]
fn the_run_loop_in_the_factory_s_context_ticks_the_plugin_with_no_editor_open() {
    written();
    let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Context);
    assert_eq!(host.run_loop().intervals(), [16]);
    host.run_loop().fire();
    host.run_loop().fire();
    assert_eq!(framed_idles(), 2);
    assert!(written().is_empty(), "no line about a missing run loop");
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
    host.run_loop().fire();
    assert_eq!(framed_idles(), 1);
    drop(view);
    assert!(
        host.run_loop().intervals().is_empty(),
        "the timer went with the frame"
    );
    host.run_loop().fire();
    assert_eq!(framed_idles(), 1);
}

#[test]
fn the_timer_moves_to_the_next_frame_when_the_one_it_runs_from_goes() {
    let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
    let first = host.view().expect("a view");
    let second = host.view().expect("another view");
    assert_eq!(host.run_loop().intervals().len(), 1, "one timer for both");
    drop(first);
    assert_eq!(
        host.run_loop().intervals().len(),
        1,
        "the second frame's run loop runs it now"
    );
    host.run_loop().fire();
    assert_eq!(framed_idles(), 1);
    drop(second);
    assert!(host.run_loop().intervals().is_empty());
}

#[test]
fn a_frame_set_to_null_takes_the_timer_with_it() {
    let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
    let view = host.view().expect("a view");
    // SAFETY: the view is alive while `view` holds it, and a null frame is
    // what a host passes as it lets the frame go.
    let answer = unsafe { view.interface().setFrame(std::ptr::null_mut()) };
    assert_eq!(answer, kResultOk);
    assert!(host.run_loop().intervals().is_empty());
}

#[test]
fn with_no_run_loop_anywhere_the_plugin_never_ticks() {
    written();
    let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Nowhere);
    let _view = host.view().expect("a view");
    assert!(host.run_loop().intervals().is_empty());
    assert_eq!(written(), [NO_RUN_LOOP]);
}

/// A view whose frame drives the timer may go from inside a tick, as a host
/// that runs its loop inside one of the plugin's calls lets it. The timer
/// then stops once that tick has returned.
#[test]
fn a_frame_that_goes_inside_a_tick_stops_the_timer_after_the_tick() {
    let host = TestHost::<Framed>::on_run_loop(RunLoopIn::Frames);
    let view = host.view().expect("a view");
    IN_IDLE.with(|run| *run.borrow_mut() = Some(Box::new(move || drop(view))));
    host.run_loop().fire();
    assert_eq!(framed_idles(), 1);
    assert!(host.run_loop().intervals().is_empty());
    host.run_loop().fire();
    assert_eq!(framed_idles(), 1, "and never ticks again");
}
