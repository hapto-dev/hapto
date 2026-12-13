//! Tests of what a plugin's MIDI-CI profiles bring to VST3's interfaces:
//!
//! - A plugin that offers no profiles lists what it did before, on every
//!   channel of every bus.
//! - The Orchestral Articulation Profile lists the articulations, their
//!   note-on attribute types, playing position and the mute's amount on its
//!   channel alone. The Piano Profile lists its positions and its
//!   controllers on its group's bus, and the Drawbar Organ and the Rotary
//!   Speaker list their controllers where they are on.
//! - A profile turned off, added or removed restarts the component with the
//!   flags of what it moved, once, and in one restart with the tick's other
//!   changes. A change that moves nothing, a profile with no counterpart in
//!   VST3 and an offer on a group that the plugin doesn't take restart
//!   nothing.
//! - Two offers that reach one channel list its items once.
//! - A host that counted a list before a change can't read the new one with
//!   the old count, a host that reads inside the restart reads the new
//!   lists, and a change made with no host linked is told once one is.

use std::cell::RefCell;

use ::vst3::Steinberg::Vst::{
    BusDirections, BusDirections_, IComponent, IComponentHandler, IComponentHandlerTrait,
    IEditController, IEditControllerTrait, IMidiMapping2, IMidiMapping2Trait,
    INoteExpressionController, INoteExpressionControllerTrait, NoteExpressionTypeInfo, ParamID,
    ParamValue,
};
use ::vst3::Steinberg::{IPluginBaseTrait, int32, kInvalidArgument, kResultFalse, kResultOk};
use ::vst3::{Class, ComPtr, ComWrapper};
use hapto_ci::{Identity, Offer, ProfileId};
use hapto_midi::{Articulations, Channel, Classification, Group};
use hapto_params::{Declarer, Kind, ParamDecl, Params};

use super::super::component::{Clock, Component};
use super::super::{
    HostCall, RESTART_ARTICULATIONS, RESTART_CONTROLLERS, RESTART_NOTE_EXPRESSIONS, TestHost,
};
use super::Sender;
use crate::layout::Stereo;
use crate::{
    Block, NoteController, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    RegisteredController, Status,
};

/// The Note-On Orchestral Articulation Profile.
const ORCHESTRAL: ProfileId = ProfileId::standard(0x21, 0x01, 0x01, 0x01);
/// The Piano Profile.
const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// The Drawbar Organ Profile.
const DRAWBAR_ORGAN: ProfileId = ProfileId::standard(0x20, 0x01, 0x01, 0x01);
/// The Rotary Speaker Profile.
const ROTARY_SPEAKER: ProfileId = ProfileId::standard(0x22, 0x00, 0x01, 0x01);

/// The input, where the plugin's controllers are mapped.
const INPUT: BusDirections = BusDirections_::kInput;

/// VST3's six note expressions, by type.
const SIX: [u32; 6] = [0, 1, 2, 3, 4, 5];
/// VST3's type for assignable per-note controller 0.
const BOW: u32 = 201_000;
/// VST3's type for the modulation, registered per-note controller 1.
const MODULATION: u32 = 202_001;
/// VST3's type for playing position, registered per-note controller 12.
const PLAYING_POSITION: u32 = 202_012;
/// VST3's types for the key, hammer and damper positions.
const POSITIONS: [u32; 3] = [202_013, 202_014, 202_015];
/// VST3's types for the note-on attribute types of the core sounds (0x10)
/// and the staccatos and shorts (0x11).
const CORE_AND_SHORTS: [u32; 2] = [203_016, 203_017];

/// VST3's flags of a one-shot, absolute note expression.
const ONE_SHOT_ABSOLUTE: int32 = 1 << 1 | 1 << 2;

/// The lid's position, the Piano Profile's registered controller (bank 0x41).
const LID: (u8, u8) = (0x41, 0x07);
/// The 16' drawbar, the Drawbar Organ Profile's (bank 0x40).
const DRAWBAR: (u8, u8) = (0x40, 0x30);
/// The rotary speed, the Rotary Speaker Profile's (bank 0x60).
const SPEED: (u8, u8) = (0x60, 0x20);
/// The mute's amount, the Orchestral Articulation Profile's (bank 0x20).
const MUTE: (u8, u8) = (0x20, 0x23);
/// The fine tuning, which is MIDI's own (bank 0).
const FINE: (u8, u8) = (0x00, 0x01);
/// The registered controllers that the plugin declares, in order.
const TIED_ORDER: [(u8, u8); 5] = [LID, DRAWBAR, SPEED, MUTE, FINE];

/// Sustains in two variations, and a spiccato.
const STRINGS: Articulations =
    Articulations::NONE
        .with(Classification::CORE, 0x0, 2)
        .with(Classification::SHORTS, 0x5, 1);
/// Effects in four variations.
const EFFECTS: Articulations = Articulations::NONE.with(Classification::EFFECTS, 0x3, 4);

thread_local! {
    /// The profiles that the plugin offers now, which a test changes.
    static OFFERS: RefCell<Vec<Offer>> = const { RefCell::new(Vec::new()) };
    /// What the plugin plays on every channel now, which a test changes.
    static PLAYS: RefCell<Articulations> = const { RefCell::new(STRINGS) };
}

/// Sets the profiles that the plugin offers.
fn offer(offers: &[Offer]) {
    OFFERS.with_borrow_mut(|now| *now = offers.to_vec());
}

/// The parameters that the plugin's registered controllers move.
struct Tied;

impl Params for Tied {
    fn declare(p: &mut Declarer) -> Self {
        let unit = Kind::continuous(0.0, 1.0, 0.0, None);
        p.extend(
            ["lid", "drawbar", "speed", "mute", "fine"]
                .map(|key| ParamDecl::new(key, key, unit, 0.0)),
        );
        Tied
    }
}

/// A processor that plays nothing.
#[derive(Default)]
struct Quiet;

impl Processor for Quiet {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

/// A plugin of two groups that plays [`PLAYS`] on every channel, offers
/// [`OFFERS`], and declares an item of each profile: a bowed string's own
/// pressure, the modulation, playing position, the piano's positions, and a
/// registered controller of each profile and of MIDI's own. It names a
/// MIDI-CI identity if `ID`, and takes part in no MIDI-CI without one.
struct Profiled<const ID: bool>;

impl<const ID: bool> Plugin for Profiled<ID> {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.profiled",
        vst3_class_id: [14; 16],
        midi_groups: 2,
        note_controllers: &[
            NoteController::assignable(0, "Bow Pressure"),
            NoteController::registered(1),
            NoteController::registered(12),
            NoteController::registered(13),
            NoteController::registered(14),
            NoteController::registered(15),
        ],
        registered_controllers: &[
            RegisteredController::new(LID.0, LID.1, "lid"),
            RegisteredController::new(DRAWBAR.0, DRAWBAR.1, "drawbar"),
            RegisteredController::new(SPEED.0, SPEED.1, "speed"),
            RegisteredController::new(MUTE.0, MUTE.1, "mute"),
            RegisteredController::new(FINE.0, FINE.1, "fine"),
        ],
        ..<Sender<Quiet, false> as Plugin>::INFO
    };
    const MIDI_CI: Option<Identity> = if ID {
        Some(Identity {
            manufacturer: [0x7D, 0, 0],
            family: 1,
            model: 1,
            revision: [0, 1, 0, 0],
        })
    } else {
        None
    };
    type Params = Tied;
    type Processor = Quiet;

    fn new(_: Tied, _parts: Parts) -> Self {
        Profiled
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn articulations(&self, _group: Group, _channel: Channel) -> Articulations {
        PLAYS.with_borrow(|plays| *plays)
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        OFFERS.with_borrow(|now| offers.extend_from_slice(now));
    }
}

/// Returns a host of a plugin that names an identity and offers `offers`,
/// told of them by a first tick.
fn offering(offers: &[Offer]) -> TestHost<Profiled<true>> {
    offer(offers);
    PLAYS.with_borrow_mut(|plays| *plays = STRINGS);
    let host = TestHost::new();
    host.tick();
    assert_eq!(host.calls(), [], "nothing changed since creation");
    host
}

/// Returns the types of the note expressions that `host` lists on
/// `channel` of event bus `bus`.
fn types<P: Plugin>(host: &TestHost<P>, bus: i32, channel: i16) -> Vec<u32> {
    host.expression_infos(bus, channel)
        .iter()
        .map(|info| info.typeId)
        .collect()
}

/// Returns VST3's six, then `more`.
fn six_and(more: &[u32]) -> Vec<u32> {
    SIX.iter().chain(more).copied().collect()
}

/// Returns every type that the plugin's declarations list on a channel that
/// no profile scopes.
fn unscoped() -> Vec<u32> {
    let mut all = vec![BOW, MODULATION, PLAYING_POSITION];
    all.extend(POSITIONS);
    six_and(&all)
}

/// Returns the registered controllers that `host` lists, each with its bus
/// and channel.
fn registered<P: Plugin>(host: &TestHost<P>) -> Vec<(i32, u8, (u8, u8))> {
    host.midi2_registered(INPUT)
        .iter()
        .map(|tied| (tied.bus, tied.channel, (tied.bank, tied.index)))
        .collect()
}

/// Returns each bus and channel, in order, where `host` lists `controller`.
fn places<P: Plugin>(host: &TestHost<P>, controller: (u8, u8)) -> Vec<(i32, u8)> {
    registered(host)
        .into_iter()
        .filter(|(_, _, listed)| *listed == controller)
        .map(|(bus, channel, _)| (bus, channel))
        .collect()
}

/// Every channel of both of the plugin's buses, in order.
fn everywhere() -> Vec<(i32, u8)> {
    (0..2)
        .flat_map(|bus| (0..16).map(move |channel| (bus, channel)))
        .collect()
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

/// Returns the articulations that `host` returns on `channel` of `bus`.
fn info<P: Plugin>(host: &TestHost<P>, bus: i32, channel: i16) -> [[u8; 16]; 17] {
    let (answer, table) = host.articulation_info(bus, channel, true);
    assert_eq!(answer, kResultOk);
    table
}

/// Returns the title of `info`.
fn title(info: &NoteExpressionTypeInfo) -> String {
    let end = info.title.iter().position(|&unit| unit == 0).unwrap_or(128);
    String::from_utf16_lossy(&info.title[..end])
}

/// Checks that `host` lists every item of its declarations, and its
/// articulations, on every channel of both buses.
fn lists_as_before<P: Plugin>(host: &TestHost<P>) {
    for (bus, channel) in everywhere() {
        let channel = i16::from(channel);
        assert_eq!(types(host, bus, channel), unscoped(), "{bus}, {channel}");
        assert_eq!(info(host, bus, channel), table(STRINGS), "{bus}, {channel}");
    }
    let listed = registered(host);
    let expected: Vec<_> = everywhere()
        .into_iter()
        .flat_map(|(bus, channel)| TIED_ORDER.map(|tied| (bus, channel, tied)))
        .collect();
    assert_eq!(listed, expected);
}

#[test]
fn a_plugin_that_offers_no_profiles_lists_what_it_did_before() {
    offer(&[]);
    lists_as_before(&TestHost::<Profiled<false>>::new());
    lists_as_before(&offering(&[]));
    // A plugin without an identity offers nothing, whatever it lists.
    offer(&[Offer::function_block(PIANO, false)]);
    lists_as_before(&TestHost::<Profiled<false>>::new());
}

#[test]
fn the_orchestral_profile_lists_its_items_on_its_channel_alone() {
    let host = offering(&[Offer::channel(ORCHESTRAL, 0, 2, true)]);
    assert_eq!(info(&host, 0, 2), table(STRINGS));
    for (bus, channel) in [(0, 0), (0, 3), (1, 2)] {
        assert_eq!(info(&host, bus, channel), table(Articulations::NONE));
        let mut kept = vec![BOW, MODULATION];
        kept.extend(POSITIONS);
        assert_eq!(types(&host, bus, channel), six_and(&kept));
    }
    let mut here = vec![BOW, MODULATION, PLAYING_POSITION];
    here.extend(POSITIONS);
    here.extend(CORE_AND_SHORTS);
    assert_eq!(types(&host, 0, 2), six_and(&here));
    assert_eq!(places(&host, MUTE), [(0, 2)]);
    for tied in [LID, DRAWBAR, SPEED, FINE] {
        assert_eq!(places(&host, tied), everywhere(), "{tied:?}");
    }
    let core = host
        .expression_infos(0, 2)
        .into_iter()
        .find(|info| info.typeId == CORE_AND_SHORTS[0])
        .expect("the core sounds' attribute type");
    assert_eq!(title(&core), "Core Sounds - Sustains and Strikes");
    assert_eq!(core.flags, ONE_SHOT_ABSOLUTE);
    assert_eq!(host.expression_text(2, CORE_AND_SHORTS[0], 0.5), None);
    assert_eq!(host.expression_text(3, CORE_AND_SHORTS[0], 0.5), None);
    assert_eq!(
        host.expression_text(2, PLAYING_POSITION, 0.5).as_deref(),
        Some("50%")
    );
    assert_eq!(host.expression_text(3, PLAYING_POSITION, 0.5), None);
}

#[test]
fn the_piano_profile_at_a_group_lists_its_items_on_that_group_s_bus() {
    let host = offering(&[Offer::group(PIANO, 1, true)]);
    for channel in 0..16 {
        assert_eq!(types(&host, 1, channel), unscoped(), "{channel}");
        assert_eq!(
            types(&host, 0, channel),
            six_and(&[BOW, MODULATION, PLAYING_POSITION]),
            "{channel}"
        );
        assert_eq!(info(&host, 0, channel), table(STRINGS));
    }
    let bus_1: Vec<_> = (0..16).map(|channel| (1, channel)).collect();
    assert_eq!(places(&host, LID), bus_1);
    assert_eq!(places(&host, FINE), everywhere());
}

#[test]
fn the_organ_s_and_the_rotary_speaker_s_controllers_list_where_each_is_on() {
    let host = offering(&[
        Offer::function_block(DRAWBAR_ORGAN, true),
        Offer::channel(ROTARY_SPEAKER, 1, 15, true),
    ]);
    assert_eq!(places(&host, DRAWBAR), everywhere());
    assert_eq!(places(&host, SPEED), [(1, 15)]);
    assert_eq!(places(&host, LID), everywhere());
    assert_eq!(types(&host, 1, 15), unscoped());
}

#[test]
fn a_profile_turned_off_lists_nothing_and_restarts_with_the_flags_of_what_it_moved() {
    let host = offering(&[
        Offer::channel(ORCHESTRAL, 0, 2, true),
        Offer::channel(PIANO, 0, 5, true),
    ]);
    offer(&[
        Offer::channel(ORCHESTRAL, 0, 2, false),
        Offer::channel(PIANO, 0, 5, true),
    ]);
    host.tick();
    // The articulations, their attribute types and playing position, and
    // the mute's controller.
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_ARTICULATIONS | RESTART_CONTROLLERS
        )]
    );
    assert_eq!(info(&host, 0, 2), table(Articulations::NONE));
    assert_eq!(types(&host, 0, 2), six_and(&[BOW, MODULATION]));
    assert_eq!(places(&host, MUTE), []);
    offer(&[
        Offer::channel(ORCHESTRAL, 0, 2, false),
        Offer::channel(PIANO, 0, 5, false),
    ]);
    host.tick();
    // The positions and the lid's controller.
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_NOTE_EXPRESSIONS | RESTART_CONTROLLERS
        )]
    );
    assert_eq!(types(&host, 0, 5), six_and(&[BOW, MODULATION]));
    assert_eq!(places(&host, LID), []);
    offer(&[
        Offer::channel(ORCHESTRAL, 0, 2, true),
        Offer::channel(PIANO, 0, 5, true),
    ]);
    host.tick();
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_ARTICULATIONS | RESTART_CONTROLLERS
        )]
    );
    assert_eq!(places(&host, MUTE), [(0, 2)]);
    assert_eq!(places(&host, LID), [(0, 5)]);
    host.tick();
    assert_eq!(host.calls(), [], "told once");
}

#[test]
fn a_profile_added_or_removed_restarts_only_what_it_moves() {
    let host = offering(&[]);
    offer(&[Offer::channel(DRAWBAR_ORGAN, 0, 0, true)]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_CONTROLLERS)]);
    assert_eq!(places(&host, DRAWBAR), [(0, 0)]);
    offer(&[]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_CONTROLLERS)]);
    assert_eq!(places(&host, DRAWBAR), everywhere());
    // Offered off, the profile still claims its controllers.
    offer(&[Offer::channel(DRAWBAR_ORGAN, 0, 0, false)]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_CONTROLLERS)]);
    assert_eq!(places(&host, DRAWBAR), []);
}

#[test]
fn a_profile_with_no_counterpart_in_vst3_lists_nothing_and_restarts_nothing() {
    let none = [
        // MPE, whose expressions a host sends as VST3's own six.
        Offer::channel(ProfileId::standard(0x31, 0x00, 0x01, 0x01), 0, 0, true),
        // The Default Drum Note Map.
        Offer::channel(ProfileId::standard(0x20, 0x03, 0x01, 0x01), 0, 9, true),
        // The Default Control Change Mapping.
        Offer::channel(ProfileId::standard(0x21, 0x00, 0x01, 0x01), 0, 1, true),
        // Both General MIDI 2 profiles.
        Offer::channel(ProfileId::standard(0x20, 0x02, 0x01, 0x01), 1, 0, true),
        Offer::function_block(ProfileId::standard(0x00, 0x00, 0x01, 0x01), true),
    ];
    let host = offering(&none);
    lists_as_before(&host);
    offer(&none.map(|offer| Offer { on: false, ..offer }));
    host.tick();
    assert_eq!(host.calls(), []);
    lists_as_before(&host);
}

#[test]
fn a_change_that_moves_no_item_restarts_nothing() {
    let host = offering(&[Offer::channel(PIANO, 0, 3, true)]);
    // The same profile on the same channel, with another count.
    offer(&[Offer {
        channels: 2,
        max_channels: 4,
        ..Offer::channel(PIANO, 0, 3, true)
    }]);
    host.tick();
    assert_eq!(host.calls(), []);
    assert_eq!(places(&host, LID), [(0, 3)]);
}

#[test]
fn an_offer_on_a_group_that_the_plugin_doesn_t_take_reaches_no_bus() {
    let host = offering(&[Offer::group(ORCHESTRAL, 5, true)]);
    for (bus, channel) in everywhere() {
        let channel = i16::from(channel);
        assert_eq!(info(&host, bus, channel), table(Articulations::NONE));
        let mut kept = vec![BOW, MODULATION];
        kept.extend(POSITIONS);
        assert_eq!(types(&host, bus, channel), six_and(&kept));
    }
    assert_eq!(places(&host, MUTE), []);
    offer(&[Offer::group(ORCHESTRAL, 5, false)]);
    host.tick();
    assert_eq!(host.calls(), []);
}

#[test]
fn two_offers_that_reach_one_channel_list_its_items_once() {
    let host = offering(&[
        Offer::channel(PIANO, 0, 3, true),
        Offer::group(PIANO, 0, true),
    ]);
    let bus_0: Vec<_> = (0..16).map(|channel| (0, channel)).collect();
    assert_eq!(places(&host, LID), bus_0);
    assert_eq!(types(&host, 0, 3), unscoped());
}

#[test]
fn a_profile_and_the_articulations_that_change_in_one_tick_restart_once() {
    let host = offering(&[Offer::channel(ORCHESTRAL, 0, 2, true)]);
    PLAYS.with_borrow_mut(|plays| *plays = EFFECTS);
    offer(&[
        Offer::channel(ORCHESTRAL, 0, 2, true),
        Offer::channel(DRAWBAR_ORGAN, 1, 0, true),
    ]);
    host.tick();
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_ARTICULATIONS | RESTART_CONTROLLERS
        )]
    );
    assert_eq!(info(&host, 0, 2), table(EFFECTS));
    let mut here = vec![BOW, MODULATION, PLAYING_POSITION];
    here.extend(POSITIONS);
    // The effects and noises (0x17).
    here.push(203_023);
    assert_eq!(types(&host, 0, 2), six_and(&here));
}

#[test]
fn a_host_that_counted_before_a_change_reads_nothing_with_the_old_count() {
    let host = offering(&[Offer::channel(PIANO, 0, 3, true)]);
    let count = u32::try_from(host.midi2_registered(INPUT).len()).expect("a count");
    let positions = types(&host, 0, 3).len();
    offer(&[Offer::channel(PIANO, 0, 3, false)]);
    host.tick();
    assert_eq!(host.read_midi2_list(count, true), kResultFalse);
    let index = i32::try_from(positions - 1).expect("an index");
    assert_eq!(
        host.note_expression_answer(0, 3, index, true),
        kInvalidArgument
    );
    let last = i32::try_from(types(&host, 0, 3).len() - 1).expect("an index");
    assert_eq!(host.note_expression_answer(0, 3, last, true), kResultOk);
}

/// A host's handler that reads, inside each restart, how many note
/// expressions the plugin lists on channel 3 of the first bus and how many
/// MIDI 2.0 controllers it maps, and keeps the flags and what it read.
#[derive(Default)]
struct Reader {
    expressions: RefCell<Option<ComPtr<INoteExpressionController>>>,
    mapping: RefCell<Option<ComPtr<IMidiMapping2>>>,
    restarts: RefCell<Vec<(int32, int32, u32)>>,
}

impl Class for Reader {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Reader {
    unsafe fn beginEdit(&self, _: ParamID) -> ::vst3::Steinberg::tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, _: ParamID, _: ParamValue) -> ::vst3::Steinberg::tresult {
        kResultOk
    }

    unsafe fn endEdit(&self, _: ParamID) -> ::vst3::Steinberg::tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> ::vst3::Steinberg::tresult {
        let expressions = self.expressions.borrow().as_ref().map_or(0, |expressions| {
            // SAFETY: the component is alive while the reader holds it.
            unsafe { expressions.getNoteExpressionCount(0, 3) }
        });
        let mapped = self.mapping.borrow().as_ref().map_or(0, |mapping| {
            // SAFETY: as above.
            unsafe { mapping.getNumMidi2ControllerAssignments(INPUT) }
        });
        self.restarts
            .borrow_mut()
            .push((flags, expressions, mapped));
        kResultOk
    }
}

impl Reader {
    /// Lets the component go, since the handler and it hold each other.
    fn unlink(&self) {
        self.expressions.borrow_mut().take();
        self.mapping.borrow_mut().take();
    }
}

/// Links `reader` to `controller` as its host's handler.
fn link(controller: &ComPtr<IEditController>, reader: &ComWrapper<Reader>) {
    *reader.expressions.borrow_mut() = controller.cast();
    *reader.mapping.borrow_mut() = controller.cast();
    let handler = reader
        .as_com_ref::<IComponentHandler>()
        .expect("a handler")
        .as_ptr();
    // SAFETY: the handler is live, and the component keeps a reference.
    let linked = unsafe { controller.setComponentHandler(handler) };
    assert_eq!(linked, kResultOk);
}

/// Returns a component of a plugin that names an identity and offers
/// `offers`, initialized, and its controller, with no handler linked.
fn unlinked(
    offers: &[Offer],
) -> (
    ComWrapper<Component<Profiled<true>>>,
    ComPtr<IEditController>,
) {
    offer(offers);
    PLAYS.with_borrow_mut(|plays| *plays = STRINGS);
    let component = Component::<Profiled<true>>::wrap(Clock::ByHand);
    let plugin = component.as_com_ref::<IComponent>().expect("a component");
    // SAFETY: a call on a live component, passing no pointer.
    let initialized = unsafe { plugin.initialize(std::ptr::null_mut()) };
    assert_eq!(initialized, kResultOk);
    let controller = component
        .to_com_ptr::<IEditController>()
        .expect("its own controller");
    (component, controller)
}

/// How many MIDI 2.0 controllers the plugin maps with the Piano Profile on
/// channel 3 and with it off: the four that it doesn't claim on 32
/// channels, and the lid on one or none.
const MAPPED: (u32, u32) = (4 * 32 + 1, 4 * 32);

#[test]
fn a_host_that_reads_inside_the_restart_reads_the_new_lists() {
    let (component, controller) = unlinked(&[Offer::channel(PIANO, 0, 3, true)]);
    let reader = ComWrapper::new(Reader::default());
    link(&controller, &reader);
    offer(&[Offer::channel(PIANO, 0, 3, false)]);
    component.tick();
    let flags = RESTART_NOTE_EXPRESSIONS | RESTART_CONTROLLERS;
    // VST3's six, the bow and the modulation, and playing position, which
    // no offer claims.
    assert_eq!(*reader.restarts.borrow(), [(flags, 9, MAPPED.1)]);
    reader.unlink();
}

#[test]
fn a_change_made_with_no_host_linked_is_told_once_one_is() {
    let (component, controller) = unlinked(&[Offer::channel(PIANO, 0, 3, true)]);
    let mapping = controller.cast::<IMidiMapping2>().expect("a mapping");
    offer(&[Offer::channel(PIANO, 0, 3, false)]);
    component.tick();
    // SAFETY: the component is alive while `mapping` holds it.
    let mapped = unsafe { mapping.getNumMidi2ControllerAssignments(INPUT) };
    assert_eq!(mapped, MAPPED.0, "kept until a host is told");
    let reader = ComWrapper::new(Reader::default());
    link(&controller, &reader);
    component.tick();
    let flags = RESTART_NOTE_EXPRESSIONS | RESTART_CONTROLLERS;
    assert_eq!(*reader.restarts.borrow(), [(flags, 9, MAPPED.1)]);
    component.tick();
    assert_eq!(reader.restarts.borrow().len(), 1, "told once");
    reader.unlink();
}
