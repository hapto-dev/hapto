//! The latency, told to a host inside the activation that changed it, so a
//! render that no tick runs in is compensated. Also what a host may do in
//! answer: restart the plugin, inside the call or later, and ask for the bus
//! layout again.

use std::cell::RefCell;

use ::vst3::Steinberg::Vst::{
    IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentHandlerTrait,
    IComponentTrait, ParamID, ParamValue,
};
use ::vst3::Steinberg::{int32, kResultOk, tresult, uint32};
use ::vst3::{Class, ComPtr, ComWrapper};

use super::super::test_host::Recorder;
use super::super::{HostCall, RESTART_LATENCY, TestHost};
use super::told::link;
use super::{Probe, ShapedProcessor};
use crate::{Parts, Plugin, PluginInfo, ProcessSetup};

/// Looks 5 ms ahead while active, and has no latency while it isn't.
struct Limiter {
    latency: u32,
}

impl Plugin for Limiter {
    const INFO: PluginInfo = Probe::INFO;
    type Params = ();
    type Processor = ShapedProcessor;

    fn new((): (), _: Parts) -> Self {
        Limiter { latency: 0 }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> ShapedProcessor {
        self.latency = (setup.sample_rate * 0.005) as u32;
        ShapedProcessor
    }

    fn deactivate(&mut self, _: ShapedProcessor) {
        self.latency = 0;
    }

    fn latency(&self) -> u32 {
        self.latency
    }
}

const TOLD: HostCall = HostCall::Restart(RESTART_LATENCY);

#[test]
fn a_latency_that_an_activation_changed_is_told_inside_it_and_once() {
    let host = TestHost::<Limiter>::new();
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.latency(), 0, "read before, as JUCE's hosting does");
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.calls(), [TOLD], "with no tick");
    // The host reads nothing, as one that ignores the call does.
    host.tick();
    host.tick();
    assert_eq!(host.calls(), []);

    assert_eq!(host.deactivate(), Ok(()));
    assert_eq!(host.latency(), 240, "of the next activation too");
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.calls(), [], "so there is nothing to tell");

    assert_eq!(host.deactivate(), Ok(()));
    assert_eq!(host.setup(96_000.0, 64), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.calls(), [TOLD]);
    assert_eq!(host.latency(), 480);
}

#[test]
fn a_latency_that_moved_with_no_handler_linked_is_told_to_the_next_one() {
    let host = TestHost::<Limiter>::new();
    link(&host, None);
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.latency(), 0);
    assert_eq!(host.activate(), Ok(()));
    host.tick();
    let next = ComWrapper::new(Recorder::default());
    let handler = next.to_com_ptr::<IComponentHandler>().expect("a handler");
    link(&host, Some(&handler));
    host.tick();
    assert_eq!(*next.calls.borrow(), [TOLD]);
}

/// A host's handler that restarts the plugin from inside the call, as the
/// SDK asks of a host, reading the latency at each step.
///
/// It asserts nothing there: a panic in a COM callback aborts the test
/// binary with no failure named, so the test's body checks what it recorded.
#[derive(Default)]
struct Restarter {
    instance: RefCell<Option<ComPtr<IComponent>>>,
    calls: RefCell<Vec<HostCall>>,
    /// The latency before it deactivates, before it activates and after.
    read: RefCell<Vec<uint32>>,
}

impl Class for Restarter {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Restarter {
    unsafe fn beginEdit(&self, _: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, _: ParamID, _: ParamValue) -> tresult {
        kResultOk
    }

    unsafe fn endEdit(&self, _: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.calls.borrow_mut().push(HostCall::Restart(flags));
        let instance = self.instance.borrow().clone();
        let processor = instance.as_ref().and_then(ComPtr::cast::<IAudioProcessor>);
        if let (Some(plugin), Some(processor)) = (instance, processor) {
            // SAFETY: the instance is alive while `plugin` and `processor`
            // hold their references, and this is its main thread, inside its
            // own call to the host.
            unsafe {
                let read = || self.read.borrow_mut().push(processor.getLatencySamples());
                read();
                plugin.setActive(0);
                read();
                plugin.setActive(1);
                read();
            }
        }
        kResultOk
    }
}

#[test]
fn a_host_that_restarts_the_plugin_as_it_is_told_does_so_once() {
    let host = TestHost::<Limiter>::new();
    let restarter = ComWrapper::new(Restarter::default());
    let handler = restarter
        .to_com_ptr::<IComponentHandler>()
        .expect("a handler");
    link(&host, Some(&handler));
    *restarter.instance.borrow_mut() = Some(host.interfaces().0.clone());

    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.latency(), 0);
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(*restarter.read.borrow(), [240, 240, 240]);
    host.tick();
    assert_eq!(*restarter.calls.borrow(), [TOLD]);
    assert_eq!(host.faults(), 0);
    // The handler's reference to the instance goes before the host's.
    restarter.instance.borrow_mut().take();
}

/// Has a new latency at each activation, up to the twentieth.
struct Drifting {
    latency: u32,
}

impl Plugin for Drifting {
    const INFO: PluginInfo = Probe::INFO;
    type Params = ();
    type Processor = ShapedProcessor;

    fn new((): (), _: Parts) -> Self {
        Drifting { latency: 0 }
    }

    fn activate(&mut self, _: &ProcessSetup) -> ShapedProcessor {
        self.latency = (self.latency + 1).min(20);
        ShapedProcessor
    }

    fn latency(&self) -> u32 {
        self.latency
    }
}

#[test]
fn a_restart_inside_the_call_is_told_of_its_own_latency_after_it() {
    let host = TestHost::<Drifting>::new();
    let restarter = ComWrapper::new(Restarter::default());
    let handler = restarter
        .to_com_ptr::<IComponentHandler>()
        .expect("a handler");
    link(&host, Some(&handler));
    *restarter.instance.borrow_mut() = Some(host.interfaces().0.clone());

    assert_eq!(host.activate(), Ok(()));
    assert_eq!(*restarter.calls.borrow(), [TOLD], "not from inside itself");
    host.tick();
    assert_eq!(*restarter.calls.borrow(), [TOLD, TOLD]);
    restarter.instance.borrow_mut().take();
}

/// The order that Steinberg gives for a host that hears of a latency:
/// deactivate, read it, activate.
#[test]
fn a_host_that_restarts_the_plugin_after_the_call_does_so_once() {
    let host = TestHost::<Limiter>::new();
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.latency(), 0);
    assert_eq!(host.activate(), Ok(()));
    let mut restarts = 0;
    while host.calls().contains(&TOLD) && restarts < 10 {
        restarts += 1;
        assert_eq!(host.deactivate(), Ok(()));
        let _ = host.latency();
        assert_eq!(host.activate(), Ok(()));
    }
    assert_eq!(restarts, 1);
}
