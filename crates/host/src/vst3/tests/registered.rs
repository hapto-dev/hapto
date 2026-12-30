//! Tests of the registered controllers that a plugin ties to its
//! parameters. The VST3 exporter lists each through `IMidiMapping2` on every
//! channel of each of the plugin's event buses, and the test host, as a host
//! that reads the list, sends the controller to its parameter at full
//! resolution, with MIDI 2.0's centre at a skewed range's skew centre. An RPN
//! through the controller proxies still reaches the plugin's MIDI, and the
//! engine moves the parameter from it at 14 bits, and keys that name no
//! parameter build no instance. A host that has read the list is shown each
//! value that it writes to such a parameter, and no other host is.

use ::vst3::Steinberg::IPluginBaseTrait;
use ::vst3::Steinberg::Vst::{BusDirections, BusDirections_, IComponent};
use ::vst3::Steinberg::kInternalError;
use hapto_midi::{Channel, Group, Message};
use hapto_params::{Declarer, Kind, ParamDecl, Params, host_id};
use hapto_ump::scale::{extend_14_to_32, unit_of_32};
use hapto_ump::{ChannelMessage, ChannelVoice, Event, Midi1Message, Midi1Voice};

use super::super::component::{Clock, Component};
use super::super::test_host::Registered;
use super::super::{HostCall, TestHost};
use super::{Sender, Table, playing};
use crate::faults::{thread_faults, written};
use crate::layout::Stereo;
use crate::{
    Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, RegisteredController, Status,
};

/// The input, where the plugin's controllers are mapped.
const INPUT: BusDirections = BusDirections_::kInput;

/// MIDI's 3D sound controllers' azimuth (bank 0x3D, index 0) and distance
/// ratio (index 3), and the channel's fine tuning (bank 0, index 1), each
/// tied to the parameter of its name.
const TIED: &[RegisteredController] = &[
    RegisteredController::new(0x3D, 0, "azimuth"),
    RegisteredController::new(0, 1, "fine"),
    RegisteredController::new(0x3D, 3, "distance"),
];

/// Where the distance's skewed range puts the middle of its 0 to 1.
const NEAR: f32 = 10.0;

/// The parameters that [`TIED`] names, with no steps, so a value keeps
/// every bit that a float holds. The distance is skewed.
struct Placed;

impl Params for Placed {
    fn declare(p: &mut Declarer) -> Self {
        let degrees = Kind::continuous(-180.0, 180.0, 0.0, None);
        let cents = Kind::continuous(-100.0, 100.0, 0.0, None);
        let ratio = Kind::continuous(0.0, 100.0, 0.0, Some(NEAR));
        p.extend([
            ParamDecl::new("azimuth", "Azimuth", degrees, 0.0),
            ParamDecl::new("fine", "Fine Tuning", cents, 0.0),
            ParamDecl::new("distance", "Distance", ratio, 0.0),
        ]);
        Placed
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

/// A plugin that takes two groups of MIDI and ties [`TIED`] to its
/// parameters.
struct Spatial;

impl Plugin for Spatial {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.spatial",
        vst3_class_id: [13; 16],
        midi_groups: 2,
        registered_controllers: TIED,
        ..<Sender<Quiet, false> as Plugin>::INFO
    };
    type Params = Placed;
    type Processor = Quiet;

    fn new(_: Placed, _parts: Parts) -> Self {
        Spatial
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

/// A plugin with the same parameters that ties the azimuth alone.
struct Azimuth;

impl Plugin for Azimuth {
    const INFO: PluginInfo = PluginInfo {
        name: "Azimuth",
        registered_controllers: &[RegisteredController::new(0x3D, 0, "azimuth")],
        ..Spatial::INFO
    };
    type Params = Placed;
    type Processor = Quiet;

    fn new(_: Placed, _parts: Parts) -> Self {
        Azimuth
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

/// A plugin that ties the 3D sound controllers' gain to its gain, and then
/// the azimuth and the elevation to keys that none of its parameters has.
struct Untied;

impl Plugin for Untied {
    const INFO: PluginInfo = PluginInfo {
        name: "Untied",
        registered_controllers: &[
            RegisteredController::new(0x3D, 2, "gain"),
            RegisteredController::new(0x3D, 0, "azimuth"),
            RegisteredController::new(0x3D, 1, "elevation"),
        ],
        ..Spatial::INFO
    };
    type Params = Table;
    type Processor = Quiet;

    fn new(_: Table, _parts: Parts) -> Self {
        unreachable!("never built")
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        unreachable!("never built")
    }
}

/// Plays `midi` through an audio side of `host` in one block of 16 frames,
/// and returns how many of its packets reached the plugin in no form.
fn play_midi<P: Plugin>(host: &TestHost<P>, midi: &[Event]) -> u32 {
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let input = [0.0_f32; 16];
    let mut out = crate::EventList::with_capacity(crate::MAX_EVENTS);
    let mut side = host.audio_side();
    let outputs = &mut [&mut left[..], &mut right[..]];
    side.process_midi(&[&input, &input], outputs, 16, &[], midi, &mut out)
        .expect("processed")
}

/// A registered controller that a block decoded: its frame, its channel,
/// its bank and index, and its value.
type Heard = (usize, Channel, u8, u8, f32);

/// Returns each registered controller that the last block decoded.
fn registered_heard<P: Plugin>(host: &TestHost<P>) -> Vec<Heard> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(frame, message)| match message {
                    Message::Registered {
                        group,
                        channel,
                        bank,
                        index,
                        value,
                    } => {
                        assert_eq!(group, Group::FIRST);
                        Some((frame, channel, bank, index, value))
                    }
                    _ => None,
                })
                .collect()
        })
        .expect("active")
}

#[test]
fn each_registered_controller_is_listed_on_every_channel_of_every_group_with_its_parameter() {
    let host = TestHost::<Spatial>::new();
    let mut expected = Vec::new();
    for bus in 0..2 {
        for channel in 0..16 {
            for tied in TIED {
                expected.push(Registered {
                    bus,
                    channel,
                    bank: tied.bank(),
                    index: tied.index(),
                    id: host_id(tied.key()),
                });
            }
        }
    }
    assert_eq!(host.midi2_registered(INPUT), expected);
    // Each is tied to one of the plugin's own parameters, which the host
    // automates.
    let automated: Vec<u32> = (0..host.parameter_count())
        .filter_map(|index| host.parameter(index))
        .take_while(|info| !info.is_hidden)
        .filter(|info| info.can_automate)
        .map(|info| info.id)
        .collect();
    assert_eq!(
        automated,
        [host_id("azimuth"), host_id("fine"), host_id("distance")]
    );
    // Learn's pool binds nothing yet, and the output maps nothing.
    assert_eq!(host.midi2_mappings(INPUT), []);
    assert_eq!(host.midi2_registered(BusDirections_::kOutput), []);
}

#[test]
fn a_registered_controller_sent_through_the_list_moves_its_parameter_at_full_resolution() {
    let host = playing::<Spatial>();
    let azimuth = host_id("azimuth");
    // Halfway between two of MIDI 1.0's 14-bit steps.
    let value = 0x0FA2_3E89;
    let sent = ChannelVoice {
        group: 0,
        channel: 3,
        message: ChannelMessage::RegisteredController {
            bank: 0x3D,
            index: 0,
            value,
        },
    };
    assert_eq!(play_midi(&host, &[sent.event(5)]), 0, "nothing dropped");
    let unit = unit_of_32(value);
    let fourteen = (unit * 16383.0).round() / 16383.0;
    assert!((unit - fourteen).abs() > 1e-5, "14 bits can't hold it");
    let moved = host.normalized(azimuth);
    assert!((moved - unit).abs() < 1e-7, "{moved} for {unit}");
    // The plugin reads it through the parameter alone, not in its MIDI too.
    assert_eq!(registered_heard(&host), []);
    assert_eq!(host.normalized(host_id("fine")), 0.5, "the other rests");
}

/// Plays a block of 16 frames in which `host` changes parameters, and returns
/// the values that the plugin has it show.
fn shown_for<P: Plugin>(host: &mut TestHost<P>, changes: &[(u32, f64)]) -> Vec<(u32, f64)> {
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let channels = &mut [&mut left[..], &mut right[..]];
    assert_eq!(host.process_in_place(channels, 16, changes), Ok(()));
    host.output_changes()
}

#[test]
fn a_host_that_read_the_list_is_shown_what_it_writes_to_a_tied_parameter() {
    let mut host = playing::<Azimuth>();
    let [azimuth, fine] = ["azimuth", "fine"].map(host_id);
    // A host that hasn't read the list can't have sent a controller there,
    // so its write is its own automation.
    assert_eq!(shown_for(&mut host, &[(azimuth, 0.25)]), []);
    host.tick();
    assert_eq!(host.calls(), []);

    assert!(!host.midi2_registered(INPUT).is_empty());
    assert_eq!(
        shown_for(&mut host, &[(azimuth, 0.75), (fine, 0.75)]),
        [(azimuth, 0.75)],
        "the tied one alone"
    );
    assert_eq!(host.normalized(fine), 0.75, "the other is written too");
    // Once for each value, however often the host sends it.
    assert_eq!(shown_for(&mut host, &[(azimuth, 0.75)]), []);
    assert_eq!(shown_for(&mut host, &[]), []);
    // Shown in blocks, so the host is never asked to re-read every value, and
    // hears once that its project changed.
    for _ in 0..=60 {
        host.tick();
    }
    assert_eq!(host.calls(), [HostCall::Dirty(true)]);
}

#[test]
fn a_controller_that_the_host_sends_to_its_parameter_is_shown_and_never_stepped_back() {
    let host = playing::<Spatial>();
    assert!(!host.midi2_registered(INPUT).is_empty());
    let azimuth = host_id("azimuth");
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let input = [0.0_f32; 16];
    let mut out = crate::EventList::with_capacity(crate::MAX_EVENTS);
    let mut side = host.audio_side();
    let mut sweep = Vec::new();
    for value in [0x4000_0000, 0x6000_0000, 0xC000_0000] {
        let sent = ChannelVoice {
            group: 0,
            channel: 3,
            message: ChannelMessage::RegisteredController {
                bank: 0x3D,
                index: 0,
                value,
            },
        };
        let outputs = &mut [&mut left[..], &mut right[..]];
        side.process_midi(
            &[&input, &input],
            outputs,
            16,
            &[],
            &[sent.event(5)],
            &mut out,
        )
        .expect("processed");
        let shown = side.output_changes();
        assert_eq!(shown, [(azimuth, host.normalized(azimuth))]);
        sweep.extend(shown);
    }
    // The host stops, and only then writes back what it was shown.
    assert_eq!(host.stop(), Ok(()));
    let newest = host.normalized(azimuth);
    for (id, value) in sweep {
        assert_eq!(host.set_normalized(id, value), Ok(()));
        assert_eq!(host.normalized(azimuth), newest, "{value} written back");
    }
}

#[test]
fn an_rpn_through_the_controller_proxies_moves_the_parameter_and_leaves_the_plugin_s_midi() {
    let host = playing::<Spatial>();
    // The azimuth as MIDI 1.0's RPN 0x3D/0, which is its address and then
    // its value's high and low bytes.
    let rpn = [(101, 0x3D), (100, 0), (6, 0x50), (38, 0x21)].map(|(controller, value)| {
        let voice = Midi1Voice {
            group: 0,
            channel: 3,
            message: Midi1Message::ControlChange { controller, value },
        };
        voice.event(2)
    });
    assert_eq!(play_midi(&host, &rpn), 0, "the proxies carry all four");
    // The engine moves the parameter from the message, at its 14 bits, which
    // index 0 scales up by zero extension, and takes the message.
    let fourteen = unit_of_32(extend_14_to_32(0x50 << 7 | 0x21));
    let moved = host.normalized(host_id("azimuth"));
    assert!(
        (moved - fourteen).abs() < 1e-6,
        "{moved} against {fourteen}"
    );
    assert_eq!(registered_heard(&host), []);
}

#[test]
fn a_registered_controller_tied_to_no_parameter_builds_no_instance_and_says_why() {
    let faults = thread_faults();
    written();
    let component = Component::<Untied>::wrap(Clock::ByHand);
    let plugin = component.to_com_ptr::<IComponent>().expect("a component");
    // SAFETY: the component was just made and `plugin` holds it, and
    // `initialize` takes a null context.
    let initialized = unsafe { plugin.initialize(std::ptr::null_mut()) };
    assert_eq!(initialized, kInternalError, "no instance");
    assert_eq!(thread_faults(), faults + 1, "the refusal counts as a fault");
    let lines = written();
    // The gain is declared, so only the other two are named.
    let refusal = "hapto: Untied: no instance was built, since a declaration was refused: \
                   no declared parameter has the key \"azimuth\" (registered controller bank \
                   0x3D, index 0x00) or \"elevation\" (registered controller bank 0x3D, index \
                   0x01).";
    assert!(lines.iter().any(|line| line == refusal), "{lines:?}");
}

#[test]
fn midi_2_0_s_centre_moves_a_skewed_parameter_to_its_skew_centre() {
    let host = playing::<Spatial>();
    let distance = host_id("distance");
    let sent = ChannelVoice {
        group: 0,
        channel: 0,
        message: ChannelMessage::RegisteredController {
            bank: 0x3D,
            index: 3,
            value: 0x8000_0000,
        },
    };
    assert_eq!(play_midi(&host, &[sent.event(0)]), 0, "nothing dropped");
    // Just past the middle of the 0 to 1, which an `f32` holds as the skew
    // centre itself or the value just above it.
    let normalized = host.normalized(distance);
    assert!((normalized - 0.5).abs() < 1e-6, "{normalized}");
    let plain = host.plain(distance, normalized);
    let above = f64::from(f32::from_bits(NEAR.to_bits() + 1));
    assert!(
        (f64::from(NEAR)..=above).contains(&plain),
        "{plain} at the skew centre"
    );
}
