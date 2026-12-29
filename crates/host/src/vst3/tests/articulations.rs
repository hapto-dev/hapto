//! Tests of the orchestral articulations that a plugin plays, which the VST3
//! exporter reads at each tick and returns through VST3's articulation info.

use std::cell::{Cell, RefCell};

use ::vst3::Steinberg::Vst::NoteOnOrchestralArticulation::{
    ClassificationVariations, IInfo, IInfoTrait, Variations,
};
use ::vst3::Steinberg::Vst::{
    IComponent, IComponentHandler, IComponentHandlerTrait, IEditController, IEditControllerTrait,
    ParamID, ParamValue,
};
use ::vst3::Steinberg::{
    IPluginBaseTrait, int32, kInvalidArgument, kResultFalse, kResultOk, tresult,
};
use ::vst3::{Class, ComPtr, ComWrapper};
use hapto_midi::{Articulations, Channel, Classification, Group};

use super::super::component::{Clock, Component};
use super::super::{HostCall, RESTART_ARTICULATIONS, RESTART_LATENCY, TestHost};
use super::{Sender, Table};
use crate::layout::Stereo;
use crate::{Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

thread_local! {
    /// What the plugin plays on each channel now, which a test changes.
    static PLAYS: Cell<[Articulations; 16]> = const { Cell::new([Articulations::NONE; 16]) };
    /// How many times the plugin's articulations were read.
    static READ: Cell<u32> = const { Cell::new(0) };
    /// The plugin's latency now, which a test changes.
    static LATENCY: Cell<u32> = const { Cell::new(0) };
}

/// Sustains in two variations, and a spiccato.
const STRINGS: Articulations =
    Articulations::NONE
        .with(Classification::CORE, 0x0, 2)
        .with(Classification::SHORTS, 0x5, 1);
/// Effects in four variations, and sixteen of a library's own sounds.
const LIBRARY: Articulations = Articulations::NONE
    .with(Classification::EFFECTS, 0x3, 4)
    .with(Classification::custom(1), 0xF, 16);

/// A processor that plays nothing.
#[derive(Default)]
struct Quiet;

impl Processor for Quiet {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

/// A plugin that plays what [`PLAYS`] holds on each channel, with the
/// latency that [`LATENCY`] holds, and takes MIDI if `MIDI`.
struct Sampler<const MIDI: bool>;

impl<const MIDI: bool> Plugin for Sampler<MIDI> {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.sampler",
        vst3_class_id: [13; 16],
        midi_input: MIDI,
        ..<Sender<Quiet, false> as Plugin>::INFO
    };
    type Params = Table;
    type Processor = Quiet;

    fn new(_: Table, _parts: Parts) -> Self {
        Sampler
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn latency(&self) -> u32 {
        LATENCY.get()
    }

    fn articulations(&self, group: Group, channel: Channel) -> Articulations {
        assert_eq!(
            group,
            Group::FIRST,
            "the plugin takes the first group alone"
        );
        READ.set(READ.get() + 1);
        PLAYS.get()[channel.index()]
    }
}

/// Sets what the plugin plays: `first` on channel 1, `last` on channel 16,
/// and none on the rest.
fn plays(first: Articulations, last: Articulations) {
    let mut plays = [Articulations::NONE; 16];
    plays[0] = first;
    plays[15] = last;
    PLAYS.set(plays);
}

/// Returns VST3's table for `articulations`, by its 17 classifications.
fn table(articulations: Articulations) -> [[u8; 16]; 17] {
    let mut table = [[0; 16]; 17];
    for (kind, row) in (0x10_u8..).zip(table.iter_mut()) {
        if let Some(classification) = Classification::from_attribute_type(kind) {
            *row = articulations.subclasses(classification);
        }
    }
    table
}

#[test]
fn a_plugin_s_articulations_reach_the_host_on_each_channel_of_the_event_bus() {
    plays(STRINGS, LIBRARY);
    let host = TestHost::<Sampler<true>>::new();
    let (answer, first) = host.articulation_info(0, 0, true);
    assert_eq!(answer, kResultOk);
    assert_eq!((first[0][0x0], first[1][0x5]), (2, 1), "{first:?}");
    assert_eq!(first, table(STRINGS));
    // VST3 numbers the classifications from 0 for attribute type 0x10, so a
    // library's first, 0x1A, is at 10.
    let (_, last) = host.articulation_info(0, 15, true);
    assert_eq!((last[7][0x3], last[10][0xF]), (4, 16), "{last:?}");
    assert_eq!(last, table(LIBRARY));
    // A channel that plays none has no table.
    assert_eq!(host.articulation_info(0, 1, true).0, kResultFalse);
}

/// Cubase 16.0.10 asks each new instrument track's plugin for its table, and
/// crashes on an empty one.
#[test]
fn a_plugin_with_no_articulations_returns_false_on_every_channel() {
    plays(Articulations::NONE, Articulations::NONE);
    let host = TestHost::<Sampler<true>>::new();
    for channel in 0..16 {
        assert_eq!(
            host.articulation_info(0, channel, true).0,
            kResultFalse,
            "channel {channel}"
        );
    }
}

/// Cubase 16.0.10 crashes on a table of one variation as it loads a project
/// with the plugin, and opened the same project with two variations of one
/// articulation, and with one of each of two.
#[test]
fn a_channel_with_one_articulation_in_one_variation_returns_false() {
    let one = Articulations::NONE.with(Classification::custom(6), 0xF, 1);
    plays(one, one.with(Classification::custom(6), 0xF, 2));
    let host = TestHost::<Sampler<true>>::new();
    let refused = (kResultFalse, table(Articulations::NONE));
    assert_eq!(host.articulation_info(0, 0, true), refused);
    let (answer, last) = host.articulation_info(0, 15, true);
    assert_eq!(answer, kResultOk, "two variations of one articulation");
    assert_eq!(last[15][0xF], 2, "{last:?}");

    let two = one.with(Classification::CORE, 0x0, 1);
    plays(two, one);
    host.tick();
    let (answer, first) = host.articulation_info(0, 0, true);
    assert_eq!(answer, kResultOk, "one variation of two articulations");
    assert_eq!(first, table(two));
    assert_eq!(host.articulation_info(0, 15, true), refused);
}

#[test]
fn a_change_between_no_articulation_and_a_single_one_is_not_told() {
    let single = |subclass| Articulations::NONE.with(Classification::CORE, subclass, 1);
    plays(Articulations::NONE, single(0x0));
    let host = TestHost::<Sampler<true>>::new();
    plays(single(0x1), single(0x2));
    host.tick();
    plays(Articulations::NONE, Articulations::NONE);
    host.tick();
    assert_eq!(host.calls(), []);
    plays(single(0x1), single(0x1).with(Classification::CORE, 0x2, 1));
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_ARTICULATIONS)]);
}

#[test]
fn a_call_off_the_event_bus_or_without_room_is_refused() {
    plays(STRINGS, STRINGS);
    let host = TestHost::<Sampler<true>>::new();
    for (bus, channel, room) in [(1, 0, true), (0, 16, true), (0, -1, true), (0, 0, false)] {
        assert_eq!(
            host.articulation_info(bus, channel, room).0,
            kInvalidArgument,
            "bus {bus}, channel {channel}, room {room}"
        );
    }
}

#[test]
fn a_change_of_articulations_on_any_channel_is_told_once_at_the_next_tick() {
    plays(STRINGS, Articulations::NONE);
    let host = TestHost::<Sampler<true>>::new();
    host.tick();
    assert_eq!(host.calls(), []);
    plays(STRINGS, LIBRARY);
    assert_eq!(
        host.articulation_info(0, 15, true).1,
        table(Articulations::NONE),
        "what the engine read before the tick"
    );
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_ARTICULATIONS)]);
    assert_eq!(host.articulation_info(0, 15, true).1, table(LIBRARY));
    host.tick();
    assert_eq!(host.calls(), [], "told once");
}

#[test]
fn a_latency_and_articulations_that_change_together_are_told_in_one_restart() {
    plays(STRINGS, STRINGS);
    LATENCY.set(0);
    let host = TestHost::<Sampler<true>>::new();
    host.tick();
    assert_eq!(host.calls(), []);
    plays(LIBRARY, STRINGS);
    LATENCY.set(64);
    host.tick();
    assert_eq!(
        host.calls(),
        [HostCall::Restart(RESTART_LATENCY | RESTART_ARTICULATIONS)]
    );
}

#[test]
fn a_plugin_that_takes_no_midi_has_no_articulations_read_or_told() {
    plays(STRINGS, STRINGS);
    READ.set(0);
    let host = TestHost::<Sampler<false>>::new();
    host.tick();
    assert_eq!(READ.get(), 0);
    assert_eq!(host.articulation_info(0, 0, true).0, kInvalidArgument);
    assert_eq!(host.calls(), []);
}

/// A host's handler that reads the plugin's articulations on channel 1 inside
/// each restart, and keeps the flags and what it read.
#[derive(Default)]
struct Reader {
    info: RefCell<Option<ComPtr<IInfo>>>,
    restarts: RefCell<Vec<(int32, [[u8; 16]; 17])>>,
}

impl Class for Reader {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Reader {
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
        let read = self.info.borrow().as_ref().map_or([[0; 16]; 17], read);
        self.restarts.borrow_mut().push((flags, read));
        kResultOk
    }
}

/// Returns what `info` gives for channel 1 of the event bus.
fn read(info: &ComPtr<IInfo>) -> [[u8; 16]; 17] {
    let empty = Variations { variation: [0; 16] };
    let mut table = ClassificationVariations {
        classification: [empty; 17],
    };
    // SAFETY: the component is alive while `info` holds it, and `table` is
    // valid for writing during the call.
    let answer = unsafe { info.getVariationsInfo(0, 0, &raw mut table) };
    assert_eq!(answer, kResultOk);
    table.classification.map(|class| class.variation)
}

/// Returns a sampler's component, initialized, and its controller, with no
/// handler linked.
fn unlinked() -> (
    ComWrapper<Component<Sampler<true>>>,
    ComPtr<IEditController>,
) {
    let component = Component::<Sampler<true>>::wrap(Clock::ByHand);
    let plugin = component.as_com_ref::<IComponent>().expect("a component");
    // SAFETY: a call on a live component, passing no pointer.
    let initialized = unsafe { plugin.initialize(std::ptr::null_mut()) };
    assert_eq!(initialized, kResultOk);
    let controller = component
        .to_com_ptr::<IEditController>()
        .expect("its own controller");
    (component, controller)
}

/// Links `reader` to `controller` as its host's handler.
fn link(controller: &ComPtr<IEditController>, reader: &ComWrapper<Reader>) {
    *reader.info.borrow_mut() = controller.cast::<IInfo>();
    let handler = reader
        .as_com_ref::<IComponentHandler>()
        .expect("a handler")
        .as_ptr();
    // SAFETY: the handler is live, and the component keeps a reference.
    let linked = unsafe { controller.setComponentHandler(handler) };
    assert_eq!(linked, kResultOk);
}

#[test]
fn a_host_that_reads_inside_the_restart_reads_the_new_articulations() {
    plays(STRINGS, Articulations::NONE);
    let (component, controller) = unlinked();
    let reader = ComWrapper::new(Reader::default());
    link(&controller, &reader);
    plays(LIBRARY, Articulations::NONE);
    component.tick();
    assert_eq!(
        *reader.restarts.borrow(),
        [(RESTART_ARTICULATIONS, table(LIBRARY))]
    );
    // The handler and the component hold each other.
    reader.info.borrow_mut().take();
}

#[test]
fn a_change_made_with_no_host_linked_is_told_once_one_is() {
    plays(STRINGS, Articulations::NONE);
    let (component, controller) = unlinked();
    let info = controller.cast::<IInfo>().expect("articulation info");
    plays(LIBRARY, Articulations::NONE);
    component.tick();
    assert_eq!(read(&info), table(STRINGS), "kept until a host is told");
    let reader = ComWrapper::new(Reader::default());
    link(&controller, &reader);
    component.tick();
    assert_eq!(
        *reader.restarts.borrow(),
        [(RESTART_ARTICULATIONS, table(LIBRARY))]
    );
    reader.info.borrow_mut().take();
}
