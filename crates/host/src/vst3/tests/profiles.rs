//! Tests of what a plugin's MIDI-CI profiles bring to VST3's interfaces:
//!
//! - A plugin whose offers claim nothing lists what it did before, on every
//!   channel of every bus and on any thread, before `initialize` too.
//! - The Orchestral Articulation Profile lists the articulations, the
//!   note-on attribute type of each classification, with its title and its
//!   65,535 steps and no text, playing position and the mute's amount on its
//!   channel alone. The Piano Profile lists its positions and its
//!   controllers on its channel, and the Drawbar Organ and the Rotary
//!   Speaker their controllers. An offer at a group or the function block
//!   reaches every channel of its bus or of every bus, and an assignable
//!   per-note controller is never claimed.
//! - A profile turned off, added, removed or moved restarts the component
//!   with the flags of the lists that it moved alone, once, and in one
//!   restart with the tick's other changes, on any bus and channel. A change
//!   that moves nothing, a profile with no counterpart in VST3, an offer on
//!   a group that the plugin doesn't take and articulations that a profile
//!   keeps off every channel restart nothing.
//! - A change that doesn't fit the processor's queue is listed at once.
//! - An item lists where any offer of its profile that is on reaches.
//! - The test host's public readers name what each item stands for in
//!   MIDI 2.0: a registered per-note controller, a classification's
//!   attribute type, or a registered controller with its parameter.
//! - Off the main thread, a list that depends on the offers is refused,
//!   whole. A host that counted a list before a change can't read the new
//!   one with the old count, nor an index past the new count. A host that
//!   reads inside the restart reads the new lists, and a change made with no
//!   host linked is told once one is.

use std::cell::RefCell;

use ::vst3::Steinberg::Vst::{
    BusDirections, BusDirections_, IComponent, IComponentHandler, IComponentHandlerTrait,
    IEditController, IEditControllerTrait, IMidiMapping2, IMidiMapping2Trait,
    INoteExpressionController, INoteExpressionControllerTrait,
    Midi2ControllerParamIDAssignmentList, NoteExpressionTypeInfo, ParamID, ParamValue, String128,
};
use ::vst3::Steinberg::{
    IPluginBaseTrait, int32, kInvalidArgument, kResultFalse, kResultOk, tresult,
};
use ::vst3::{Class, ComPtr, ComWrapper};
use hapto_ci::{Identity, Offer, ProfileId};
use hapto_midi::{Articulations, Channel, Classification, Group};
use hapto_params::{Declarer, Kind, ParamDecl, Params};

use super::super::component::{Clock, Component};
use super::super::text::copy_utf16;
use super::super::{
    HostCall, RESTART_ARTICULATIONS, RESTART_CONTROLLERS, RESTART_NOTE_EXPRESSIONS, TestHost,
};
use super::Sender;
use crate::engine::CHANGES;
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
/// The MPE Profile, which claims nothing.
const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);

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
    places_in(&registered(host), controller)
}

/// Returns each bus and channel, in order, where `listed`, which
/// [`registered`] returned, holds `controller`.
fn places_in(listed: &[(i32, u8, (u8, u8))], controller: (u8, u8)) -> Vec<(i32, u8)> {
    listed
        .iter()
        .filter(|(_, _, listed)| *listed == controller)
        .map(|(bus, channel, _)| (*bus, *channel))
        .collect()
}

/// Every channel of both of the plugin's buses, in order.
fn everywhere() -> Vec<(i32, u8)> {
    (0..2)
        .flat_map(|bus| (0..16).map(move |channel| (bus, channel)))
        .collect()
}

/// Returns the channels that a check of both buses reads, which are every
/// channel, or one in 11 under Miri, which takes half a second for each.
fn checked() -> impl Iterator<Item = (i32, i16)> {
    let stride = if cfg!(miri) { 11 } else { 1 };
    everywhere()
        .into_iter()
        .step_by(stride)
        .map(|(bus, channel)| (bus, i16::from(channel)))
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

/// Returns the articulations that `host` returns on `channel` of `bus`,
/// which is an empty table where it answers that there are none.
fn info<P: Plugin>(host: &TestHost<P>, bus: i32, channel: i16) -> [[u8; 16]; 17] {
    let (answer, table) = host.articulation_info(bus, channel, true);
    let none = table == [[0; 16]; 17];
    assert_eq!(answer, if none { kResultFalse } else { kResultOk });
    table
}

/// Returns the title of `info`.
fn title(info: &NoteExpressionTypeInfo) -> String {
    let end = info.title.iter().position(|&unit| unit == 0).unwrap_or(128);
    String::from_utf16_lossy(&info.title[..end])
}

/// Checks that `host` lists every item of its declarations, and its
/// articulations, on each channel that [`checked`] returns.
fn lists_as_before<P: Plugin>(host: &TestHost<P>) {
    for (bus, channel) in checked() {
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
    let listed = registered(&host);
    assert_eq!(places_in(&listed, MUTE), [(0, 2)]);
    for tied in [LID, DRAWBAR, SPEED, FINE] {
        assert_eq!(places_in(&listed, tied), everywhere(), "{tied:?}");
    }
    let core = host
        .expression_infos(0, 2)
        .into_iter()
        .find(|info| info.typeId == CORE_AND_SHORTS[0])
        .expect("the core sounds' attribute type");
    assert_eq!(title(&core), "Core Sounds - Sustains and Strikes");
    assert_eq!(core.flags, ONE_SHOT_ABSOLUTE);
    let value = core.valueDesc;
    assert_eq!(
        (value.defaultValue, value.minimum, value.maximum),
        (0.0, 0.0, 1.0)
    );
    assert_eq!(value.stepCount, 65_535);
    // An attribute type has no text, and a type that isn't listed on the
    // channel is refused.
    let attribute = CORE_AND_SHORTS[0];
    assert_eq!(texts(&host, 2, attribute), (kResultFalse, kResultFalse));
    assert_eq!(
        texts(&host, 3, attribute),
        (kInvalidArgument, kInvalidArgument)
    );
    assert_eq!(texts(&host, 2, PLAYING_POSITION), (kResultOk, kResultOk));
    assert_eq!(
        texts(&host, 3, PLAYING_POSITION),
        (kInvalidArgument, kInvalidArgument)
    );
}

/// Returns what the plugin returns when a host asks for the text of note
/// expression `kind`'s value 0.5 on `channel` of the first bus, and for the
/// value of the text "50".
fn texts<P: Plugin>(host: &TestHost<P>, channel: i16, kind: u32) -> (tresult, tresult) {
    let (_, _, controller) = host.interfaces();
    let expressions = controller
        .cast::<INoteExpressionController>()
        .expect("note expressions");
    let mut text: String128 = [0; 128];
    let mut fifty: String128 = [0; 128];
    copy_utf16("50", &mut fifty);
    let mut value = 0.0;
    // SAFETY: the component is alive while `host` holds it, `text` and
    // `value` are valid for writing during the calls, and `fifty` is a
    // terminated string.
    unsafe {
        (
            expressions.getNoteExpressionStringByValue(0, channel, kind, 0.5, &mut text),
            expressions.getNoteExpressionValueByString(
                0,
                channel,
                kind,
                fifty.as_ptr(),
                &mut value,
            ),
        )
    }
}

#[test]
fn each_attribute_type_lists_with_its_classification_s_title() {
    let every = (0x10..=0x1F)
        .filter_map(Classification::from_attribute_type)
        .fold(Articulations::NONE, |all, kind| all.with(kind, 0, 1));
    offer(&[Offer::channel(ORCHESTRAL, 0, 2, true)]);
    PLAYS.with_borrow_mut(|plays| *plays = every);
    let host = TestHost::<Profiled<true>>::new();
    let listed: Vec<(u32, String)> = host
        .expression_infos(0, 2)
        .iter()
        .filter(|info| info.typeId >= 203_000)
        .map(|info| (info.typeId, title(info)))
        .collect();
    let expected = [
        (203_016, "Core Sounds - Sustains and Strikes"),
        (203_017, "Staccatos and Shorts"),
        (203_018, "Same Note Trills/Repeats"),
        (203_019, "Intervallic Trills"),
        (203_020, "Additional Colors - Sustained"),
        (203_021, "Pitch and Dynamic Gestures"),
        (203_022, "Scales, Runs, and Arpeggios"),
        (203_023, "Effects and Noises"),
        (203_026, "Custom 1 (classification 11)"),
        (203_027, "Custom 2 (classification 12)"),
        (203_028, "Custom 3 (classification 13)"),
        (203_029, "Custom 4 (classification 14)"),
        (203_030, "Custom 5 (classification 15)"),
        (203_031, "Custom 6 (classification 16)"),
    ]
    .map(|(id, title)| (id, title.to_owned()));
    assert_eq!(listed, expected);
}

#[test]
fn the_test_host_s_readers_name_what_each_item_stands_for() {
    let host = offering(&[Offer::channel(ORCHESTRAL, 1, 2, true)]);
    assert_eq!((host.event_inputs(), host.event_outputs()), (2, 0));
    let listed = host.listed_note_expressions(1, 2);
    let kinds: Vec<u32> = listed.iter().map(|expression| expression.kind).collect();
    assert_eq!(kinds, types(&host, 1, 2));
    let named = |kind: u32| {
        let found = listed.iter().find(|expression| expression.kind == kind);
        let found = found.expect("listed").clone();
        (found.title, found.registered, found.articulation)
    };
    // VST3's own, and an assignable per-note controller.
    assert_eq!(named(0), ("Volume".to_owned(), None, None));
    assert_eq!(named(BOW), ("Bow Pressure".to_owned(), None, None));
    assert_eq!(
        named(PLAYING_POSITION),
        ("Playing Position".to_owned(), Some(12), None)
    );
    assert_eq!(
        named(CORE_AND_SHORTS[0]),
        (
            "Core Sounds - Sustains and Strikes".to_owned(),
            None,
            Some(Classification::CORE)
        )
    );
    assert_eq!(host.listed_note_expressions(2, 0), [], "no third bus");
    let mapped = host.midi2_controllers();
    let mute: Vec<_> = mapped
        .iter()
        .filter(|mapped| (mapped.bank, mapped.index) == MUTE)
        .collect();
    let [mute] = mute[..] else {
        panic!("one place: {mute:?}");
    };
    assert_eq!((mute.bus, mute.channel, mute.registered), (1, 2, true));
    let parameter = (0..host.parameter_count())
        .filter_map(|index| host.parameter(index))
        .find(|parameter| parameter.id == mute.id);
    assert_eq!(parameter.expect("its parameter").title, "mute");
}

#[test]
fn the_piano_profile_lists_its_items_on_its_channel_alone() {
    let host = offering(&[Offer::channel(PIANO, 1, 7, true)]);
    let mut kept = vec![BOW, MODULATION, PLAYING_POSITION];
    assert_eq!(types(&host, 1, 6), six_and(&kept));
    assert_eq!(types(&host, 0, 7), six_and(&kept));
    kept.extend(POSITIONS);
    assert_eq!(types(&host, 1, 7), six_and(&kept));
    let listed = registered(&host);
    assert_eq!(places_in(&listed, LID), [(1, 7)]);
    assert_eq!(places_in(&listed, FINE), everywhere());
    assert_eq!(info(&host, 0, 0), table(STRINGS));
}

#[test]
fn a_single_channel_profile_offered_at_a_group_reaches_every_channel_of_its_bus() {
    // The Piano Profile plays on one channel, so a group's offer of it is
    // read leniently.
    let host = offering(&[Offer::group(PIANO, 1, true)]);
    for (bus, channel) in checked() {
        let listed = match bus {
            0 => six_and(&[BOW, MODULATION, PLAYING_POSITION]),
            _ => unscoped(),
        };
        assert_eq!(types(&host, bus, channel), listed, "{bus}, {channel}");
        assert_eq!(info(&host, bus, channel), table(STRINGS));
    }
    let bus_1: Vec<_> = (0..16).map(|channel| (1, channel)).collect();
    let listed = registered(&host);
    assert_eq!(places_in(&listed, LID), bus_1);
    assert_eq!(places_in(&listed, FINE), everywhere());
}

#[test]
fn the_organ_s_and_the_rotary_speaker_s_controllers_list_where_each_is_on() {
    let host = offering(&[
        Offer::function_block(DRAWBAR_ORGAN, true),
        Offer::channel(ROTARY_SPEAKER, 1, 15, true),
    ]);
    // The organ's offer at the function block is read leniently, and
    // reaches every bus.
    let listed = registered(&host);
    assert_eq!(places_in(&listed, DRAWBAR), everywhere());
    assert_eq!(places_in(&listed, SPEED), [(1, 15)]);
    assert_eq!(places_in(&listed, LID), everywhere());
    assert_eq!(types(&host, 1, 15), unscoped());
    offer(&[
        Offer::function_block(DRAWBAR_ORGAN, false),
        Offer::channel(ROTARY_SPEAKER, 1, 15, true),
    ]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_CONTROLLERS)]);
    let listed = registered(&host);
    assert_eq!(places_in(&listed, DRAWBAR), []);
    assert_eq!(places_in(&listed, SPEED), [(1, 15)]);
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
    let listed = registered(&host);
    assert_eq!(places_in(&listed, MUTE), [(0, 2)]);
    assert_eq!(places_in(&listed, LID), [(0, 5)]);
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
fn a_change_that_moves_no_item_restarts_nothing_and_more_channels_claim_more() {
    let host = offering(&[Offer::channel(PIANO, 0, 3, true)]);
    // The same profile on the same channel, with room for more.
    offer(&[Offer {
        max_channels: 4,
        ..Offer::channel(PIANO, 0, 3, true)
    }]);
    host.tick();
    assert_eq!(host.calls(), []);
    assert_eq!(places(&host, LID), [(0, 3)]);
    // On two channels from there, as MIDI-CI's controller lists and the
    // engine's route take it.
    offer(&[Offer {
        channels: 2,
        max_channels: 4,
        ..Offer::channel(PIANO, 0, 3, true)
    }]);
    host.tick();
    let both = RESTART_CONTROLLERS | RESTART_NOTE_EXPRESSIONS;
    assert_eq!(host.calls(), [HostCall::Restart(both)]);
    assert_eq!(places(&host, LID), [(0, 3), (0, 4)]);
}

#[test]
fn an_offer_on_a_group_that_the_plugin_doesn_t_take_reaches_no_bus() {
    let host = offering(&[Offer::group(ORCHESTRAL, 5, true)]);
    for (bus, channel) in checked() {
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
fn an_item_lists_once_where_any_offer_of_its_profile_that_is_on_reaches() {
    let bus_0: Vec<_> = (0..16).map(|channel| (0, channel)).collect();
    for (channel_on, group_on, lid) in [
        (true, true, bus_0.clone()),
        (true, false, vec![(0, 3)]),
        (false, true, bus_0),
    ] {
        let host = offering(&[
            Offer::channel(PIANO, 0, 3, channel_on),
            Offer::group(PIANO, 0, group_on),
        ]);
        assert_eq!(places(&host, LID), lid, "{channel_on}, {group_on}");
        assert_eq!(types(&host, 0, 3), unscoped());
    }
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
fn indexes_past_the_new_count_are_refused_and_an_old_count_reads_no_list() {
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

/// A plugin like [`Profiled`] that declares playing position, the key
/// position and assignable per-note controller 13, and no registered
/// controller.
struct Positions;

impl Plugin for Positions {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.positions",
        vst3_class_id: [15; 16],
        note_controllers: &[
            NoteController::registered(12),
            NoteController::registered(13),
            NoteController::assignable(13, "Thirteen"),
        ],
        registered_controllers: &[],
        ..<Profiled<true> as Plugin>::INFO
    };
    const MIDI_CI: Option<Identity> = <Profiled<true> as Plugin>::MIDI_CI;
    type Params = Tied;
    type Processor = Quiet;

    fn new(_: Tied, _parts: Parts) -> Self {
        Positions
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

/// Returns a host of [`Positions`] that offers `offers` and plays `plays`,
/// told of them by a first tick.
fn positions(offers: &[Offer], plays: Articulations) -> TestHost<Positions> {
    offer(offers);
    PLAYS.with_borrow_mut(|played| *played = plays);
    let host = TestHost::new();
    host.tick();
    assert_eq!(host.calls(), [], "nothing changed since creation");
    host
}

#[test]
fn each_restart_names_only_the_lists_that_moved() {
    // The key position alone.
    let host = positions(&[Offer::channel(PIANO, 0, 3, true)], STRINGS);
    offer(&[Offer::channel(PIANO, 0, 3, false)]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_NOTE_EXPRESSIONS)]);
    // The articulations, their attribute types and playing position.
    let host = positions(&[Offer::channel(ORCHESTRAL, 0, 3, true)], STRINGS);
    offer(&[Offer::channel(ORCHESTRAL, 0, 3, false)]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_ARTICULATIONS)]);
    // The organ's controllers, which the plugin doesn't declare.
    let host = positions(&[Offer::channel(DRAWBAR_ORGAN, 0, 3, true)], STRINGS);
    offer(&[Offer::channel(DRAWBAR_ORGAN, 0, 3, false)]);
    host.tick();
    assert_eq!(host.calls(), []);
}

#[test]
fn profiles_that_swap_one_item_for_another_restart_the_note_expressions() {
    let host = positions(
        &[
            Offer::channel(ORCHESTRAL, 0, 3, true),
            Offer::channel(PIANO, 0, 3, false),
        ],
        Articulations::NONE,
    );
    // As many note expressions as before, playing position for the key
    // position.
    offer(&[
        Offer::channel(ORCHESTRAL, 0, 3, false),
        Offer::channel(PIANO, 0, 3, true),
    ]);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_NOTE_EXPRESSIONS)]);
}

#[test]
fn an_assignable_per_note_controller_is_never_claimed() {
    let host = positions(&[Offer::channel(PIANO, 0, 3, true)], Articulations::NONE);
    for channel in [0, 3] {
        assert!(types(&host, 0, channel).contains(&201_013), "{channel}");
    }
    assert!(!types(&host, 0, 0).contains(&202_013));
}

#[test]
fn a_change_on_the_last_channel_of_the_second_bus_restarts_the_lists() {
    let host = offering(&[Offer::channel(PIANO, 1, 15, true)]);
    offer(&[Offer::channel(PIANO, 1, 15, false)]);
    host.tick();
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_NOTE_EXPRESSIONS | RESTART_CONTROLLERS
        )]
    );
}

#[test]
fn a_profile_that_moves_to_another_channel_restarts_the_lists() {
    let host = offering(&[Offer::channel(PIANO, 0, 3, true)]);
    offer(&[Offer::channel(PIANO, 0, 5, true)]);
    host.tick();
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_NOTE_EXPRESSIONS | RESTART_CONTROLLERS
        )]
    );
    assert_eq!(places(&host, LID), [(0, 5)]);
}

/// Every list that a host reads: the note expressions and the articulations
/// of each channel that [`checked`] returns, and the registered controllers.
type Lists = (Vec<(Vec<u32>, [[u8; 16]; 17])>, Vec<(i32, u8, (u8, u8))>);

/// Returns every list that `host` shows.
fn shown<P: Plugin>(host: &TestHost<P>) -> Lists {
    let channels = checked()
        .map(|(bus, channel)| (types(host, bus, channel), info(host, bus, channel)))
        .collect();
    (channels, registered(host))
}

#[test]
fn articulations_that_a_profile_keeps_off_every_channel_restart_nothing() {
    let host = offering(&[Offer::channel(ORCHESTRAL, 0, 5, false)]);
    let before = shown(&host);
    PLAYS.with_borrow_mut(|plays| *plays = EFFECTS);
    host.tick();
    assert_eq!(host.calls(), []);
    assert_eq!(shown(&host), before);
    // Where the profile is on, the host reads them again.
    offer(&[Offer::channel(ORCHESTRAL, 0, 5, true)]);
    host.tick();
    let _ = host.calls();
    PLAYS.with_borrow_mut(|plays| *plays = STRINGS);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_ARTICULATIONS)]);
    assert_eq!(info(&host, 0, 5), table(STRINGS));
}

#[test]
fn a_change_that_doesn_t_fit_the_processor_s_queue_is_listed_at_once() {
    let host = offering(&[
        Offer::channel(PIANO, 0, 3, true),
        Offer::channel(MPE, 0, 0, false),
    ]);
    // With no block to drain it, the processor's queue of changes fills
    // with MPE's, which move no item.
    for turn in 0..CHANGES + 4 {
        offer(&[
            Offer::channel(PIANO, 0, 3, true),
            Offer::channel(MPE, 0, 0, turn % 2 == 0),
        ]);
        host.tick();
    }
    assert_eq!(host.calls(), []);
    offer(&[
        Offer::channel(PIANO, 0, 3, false),
        Offer::channel(MPE, 0, 0, false),
    ]);
    host.tick();
    assert_eq!(
        host.calls(),
        [HostCall::Restart(
            RESTART_NOTE_EXPRESSIONS | RESTART_CONTROLLERS
        )]
    );
    assert_eq!(places(&host, LID), []);
}

/// A value that a test moves to another thread, as a host's worker thread
/// would hold it.
struct Elsewhere<T>(T);

// SAFETY: the tests move a reference to the component, whose count is
// atomic, and the component checks the thread of each call itself, which is
// what they test.
unsafe impl<T> Send for Elsewhere<T> {}

/// Returns how many note expressions channel 1 of the first bus lists and
/// how many MIDI 2.0 controllers the input maps, asked on this thread.
fn counted(controller: &ComPtr<IEditController>) -> (i32, u32) {
    let expressions = controller
        .cast::<INoteExpressionController>()
        .expect("note expressions");
    let mapping = controller.cast::<IMidiMapping2>().expect("a mapping");
    // SAFETY: the component is alive while `controller` holds it.
    unsafe {
        (
            expressions.getNoteExpressionCount(0, 0),
            mapping.getNumMidi2ControllerAssignments(INPUT),
        )
    }
}

/// Returns the same counts, asked on another thread.
fn counted_elsewhere(controller: &ComPtr<IEditController>) -> (i32, u32) {
    let moved = Elsewhere(controller.clone());
    std::thread::spawn(move || {
        let moved = moved;
        counted(&moved.0)
    })
    .join()
    .expect("counted elsewhere")
}

/// What a plugin of [`Profiled`]'s declarations lists before any offer
/// claims an item: twelve note expressions, and five registered controllers
/// on 32 channels.
const AS_BEFORE: (i32, u32) = (12, 5 * 32);

#[test]
fn a_plugin_whose_offers_claim_nothing_lists_as_before_on_any_thread() {
    offer(&[]);
    let plain = TestHost::<Profiled<false>>::new();
    let (_, _, controller) = plain.interfaces();
    assert_eq!(counted_elsewhere(controller), AS_BEFORE);
    assert_eq!(plain.faults(), 0);
    for offers in [&[][..], &[Offer::channel(MPE, 0, 0, true)][..]] {
        let host = offering(offers);
        let (_, _, controller) = host.interfaces();
        assert_eq!(counted(controller), AS_BEFORE);
        assert_eq!(counted_elsewhere(controller), AS_BEFORE);
        assert_eq!(host.faults(), 0);
    }
}

#[test]
fn a_plugin_lists_as_before_until_it_is_initialized() {
    offer(&[Offer::channel(PIANO, 0, 0, true)]);
    let component = Component::<Profiled<true>>::wrap(Clock::ByHand);
    let controller = component
        .to_com_ptr::<IEditController>()
        .expect("its own controller");
    assert_eq!(counted(&controller), AS_BEFORE);
}

#[test]
fn a_list_that_the_offers_scope_is_refused_whole_off_the_main_thread() {
    let host = offering(&[Offer::channel(PIANO, 0, 0, true)]);
    let (_, _, controller) = host.interfaces();
    let moved = Elsewhere(controller.clone());
    let (counts, read) = std::thread::spawn(move || {
        let moved = moved;
        let mapping = moved.0.cast::<IMidiMapping2>().expect("a mapping");
        let list = Midi2ControllerParamIDAssignmentList {
            count: 0,
            map: std::ptr::null_mut(),
        };
        // SAFETY: the component is alive while `moved` holds it, and a list
        // of no room has a count of 0.
        let read = unsafe { mapping.getMidi2ControllerAssignments(INPUT, &list) };
        (counted(&moved.0), read)
    })
    .join()
    .expect("read elsewhere");
    assert_eq!(counts, (0, 0));
    assert_eq!(read, kResultFalse);
    host.expect_faults(host.faults());
    let (expressions, mapped) = counted(controller);
    assert_eq!((expressions, mapped), (12, 4 * 32 + 1));
}
