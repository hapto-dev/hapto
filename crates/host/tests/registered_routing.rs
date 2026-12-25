//! The registered controllers that a plugin ties to its parameters, through
//! the C interface, which has no host route of its own:
//! - A tied controller moves its parameter in the block that it arrives in,
//!   whether it comes as MIDI 2.0's registered controller or as MIDI 1.0's
//!   RPN, and the processor reads the new value in that block.
//! - The message leaves the block, so the processor reads it only through the
//!   parameter. Any other registered controller reaches the processor.
//! - The host re-reads the values at the next tick, at most every few ticks
//!   while a controller moves and once more when it rests, and hears of no
//!   gesture, so it records no automation.
//! - A stepped parameter takes an equal share of the 32 bits for each step,
//!   as MIDI 2.0's bit scaling has it, and an on/off parameter its two halves.
//! - A controller that the Piano Profile claims moves its parameter only on
//!   the profile's channel while the profile is on, and nowhere while it is
//!   off, and an unclaimed one on every channel.
//! - The MIDI that the plugin sends to its own processor moves nothing.
//! - Learn writes after the route, so a learned controller's value wins in a
//!   block that moves one parameter both ways.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::cell::{Cell, RefCell};

use hapto_host::cabi::{HaptoPacket, HostCall, MidiBlock, RESTART_VALUES, TestHost};
use hapto_host::ci::{Identity, Offer, ProfileId};
use hapto_host::layout::Width;
use hapto_host::midi::{Channel, Group, Message};
use hapto_host::{
    AuCodes, Block, Category, MidiSender, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    RegisteredController, Status,
};
use hapto_learn::{Config, Control, Mapping, Source};
use hapto_params::{
    Bool, BoolDecl, Choice, ChoiceDecl, Choices, Declarer, Float, FloatDecl, Labels, Params,
};
use hapto_ump::scale::{extend_14_to_32, unit_of_32};
use hapto_ump::{ChannelMessage, ChannelVoice};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;

thread_local! {
    /// Whether a [`Spatial`] offers the Piano Profile on channel 1 on, on the
    /// test's own thread, which ticks it.
    static PROFILE_ON: Cell<bool> = const { Cell::new(true) };
    /// What the processor read in its last block: the azimuth, and the
    /// registered controllers that reached it.
    static READ: RefCell<(f32, Vec<(u8, u8)>)> = const { RefCell::new((0.0, Vec::new())) };
    /// The sender of the [`Spatial`] made last.
    static SENDER: RefCell<Option<MidiSender>> = const { RefCell::new(None) };
}

/// The lid of a [`Spatial`] piano, in the Piano Profile's five positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lid {
    Closed,
    ShortStick,
    HalfStick,
    FullStick,
    Off,
}

impl Choices for Lid {
    const LABELS: Labels = Labels::new(&[
        "Closed",
        "Short Stick",
        "Half Stick",
        "Full Stick",
        "Lid Off",
    ]);

    fn from_index(index: usize) -> Self {
        match index {
            0 => Lid::Closed,
            1 => Lid::ShortStick,
            2 => Lid::HalfStick,
            3 => Lid::FullStick,
            _ => Lid::Off,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// An azimuth, a lid, a sordino, and a count from 0 to 10.
#[derive(Clone)]
struct Setting {
    azimuth: Float,
    _lid: Choice<Lid>,
    _sordino: Bool,
    _count: Float,
}

impl Params for Setting {
    fn declare(p: &mut Declarer) -> Self {
        Setting {
            azimuth: p.add(FloatDecl::new("azimuth", "Azimuth", 0.0..=1.0, 0.5)),
            _lid: p.add(ChoiceDecl::new("lid", "Lid", Lid::FullStick)),
            _sordino: p.add(BoolDecl::new("sordino", "Sordino", false)),
            _count: p.add(FloatDecl::new("count", "Count", 0.0..=10.0, 0.0).with_step(1.0)),
        }
    }
}

/// Records what it read in each block.
struct Reading(Setting);

impl Processor for Reading {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let azimuth = self.0.azimuth.get();
        let registered = block
            .midi
            .messages()
            .filter_map(|message| match message {
                Message::Registered { bank, index, .. } => Some((bank, index)),
                _ => None,
            })
            .collect();
        READ.set((azimuth, registered));
        Status::Continue
    }
}

/// A piano that ties the 3D sound controllers' azimuth (bank 0x3D, index 0),
/// a count on an index that MIDI leaves undefined (bank 0, index 0x40), and
/// two of the Piano Profile's settings (bank 0x41) to its parameters, offers
/// the profile on channel 1, and learns controller 11 to the azimuth.
struct Spatial(Setting);

impl Plugin for Spatial {
    const INFO: PluginInfo = PluginInfo {
        name: "Spatial",
        vendor: "Hapto Tests",
        url: "",
        email: "",
        description: "",
        version: "1.0.0",
        id: "dev.hapto.tied-routing",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Tied",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[
            RegisteredController::new(0x3D, 0, "azimuth"),
            RegisteredController::new(0, 0x40, "count"),
            RegisteredController::new(0x41, 7, "lid"),
            RegisteredController::new(0x41, 0x20, "sordino"),
        ],
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 7,
        revision: [1, 0, 0, 0],
    });
    type Params = Setting;
    type Processor = Reading;

    fn new(params: Setting, mut parts: Parts) -> Self {
        SENDER.set(Some(parts.midi_sender()));
        parts.midi_learn(Config::default());
        let expression = Mapping::new(Source::any(Control::Cc(11)));
        parts
            .learn()
            .map(&params.azimuth, expression)
            .expect("a legal mapping");
        Spatial(params)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Reading {
        Reading(self.0.clone())
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, PROFILE_ON.get()));
    }
}

/// Returns a running host of a [`Spatial`] piano, with its profile on.
fn running() -> TestHost<Spatial> {
    PROFILE_ON.set(true);
    let host = TestHost::<Spatial>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    host
}

/// Returns `message` on `channel` at `frame`.
fn at(frame: u32, channel: u8, message: ChannelMessage) -> HaptoPacket {
    let voice = ChannelVoice {
        group: 0,
        channel,
        message,
    };
    HaptoPacket {
        frame,
        words: voice.words(),
    }
}

/// Returns MIDI 2.0's registered controller `index` of `bank` at `value` on
/// `channel`.
fn registered(channel: u8, bank: u8, index: u8, value: u32) -> HaptoPacket {
    at(
        0,
        channel,
        ChannelMessage::RegisteredController { bank, index, value },
    )
}

/// Returns MIDI 1.0's control change `controller` at `value` on `channel`.
fn control_change(channel: u8, controller: u8, value: u8) -> HaptoPacket {
    let word =
        0x20B0_0000 | u32::from(channel) << 16 | u32::from(controller) << 8 | u32::from(value);
    HaptoPacket {
        frame: 0,
        words: [word, 0, 0, 0],
    }
}

/// Returns MIDI 1.0's RPN `index` of `bank` at the 14 bits `value`, on
/// channel 3.
fn rpn(bank: u8, index: u8, value: u16) -> [HaptoPacket; 4] {
    let [high, low] = [(value >> 7) as u8, (value & 0x7F) as u8];
    [
        control_change(2, 101, bank),
        control_change(2, 100, index),
        control_change(2, 6, high),
        control_change(2, 38, low),
    ]
}

/// Plays one block with `midi` and returns what the processor read.
fn play(host: &TestHost<Spatial>, midi: &[HaptoPacket]) -> (f32, Vec<(u8, u8)>) {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let mut out = [HaptoPacket::NONE; 16];
    let block = MidiBlock {
        midi_in: midi,
        midi_out: &mut out,
        midi_1_out: false,
        midi_in_dropped: 0,
    };
    host.process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, block);
    READ.take()
}

/// Returns the host's index of the parameter with `key`.
fn index(host: &TestHost<Spatial>, key: &str) -> u32 {
    (0..u32::try_from(host.parameter_count()).expect("few"))
        .find(|&index| host.parameter(index).is_some_and(|info| info.key == key))
        .expect("a parameter with that key")
}

/// Returns how many of `calls` ask the host to re-read the values.
fn re_reads(calls: &[HostCall]) -> usize {
    calls
        .iter()
        .filter(|call| matches!(call, HostCall::Restart(flags) if flags & RESTART_VALUES != 0))
        .count()
}

#[test]
fn a_tied_controller_moves_its_parameter_in_its_block_and_leaves_the_block() {
    let host = running();
    let azimuth = index(&host, "azimuth");
    let _ = host.calls();
    // The azimuth, and the coarse tuning (bank 0, index 2), which the plugin
    // ties to nothing.
    let (read, reached) = play(
        &host,
        &[
            registered(4, 0x3D, 0, 0xC000_0000),
            registered(4, 0, 2, 0x0400_0000),
        ],
    );
    assert!((read - 0.75).abs() < 1e-6, "read in the block: {read}");
    assert!((host.get(azimuth) - 0.75).abs() < 1e-6);
    assert_eq!(reached, [(0, 2)], "only the untied controller");
    // The host re-reads the values at the tick, and hears of no gesture.
    host.idle();
    let calls = host.calls();
    assert_eq!(re_reads(&calls), 1, "{calls:?}");
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, HostCall::Begin(_) | HostCall::Perform(..))),
        "{calls:?}"
    );
    assert_eq!(host.faults(), 0);
}

#[test]
fn an_rpn_of_midi_1_0_moves_the_parameter_at_its_14_bits() {
    let host = running();
    let azimuth = index(&host, "azimuth");
    let count = index(&host, "count");
    // RPN 0x3D/0 at 96 and 0, three quarters of 14 bits, which index 0
    // scales up by zero extension, and leaves the block.
    let (read, reached) = play(&host, &rpn(0x3D, 0, 96 << 7));
    let expected = unit_of_32(extend_14_to_32(96 << 7));
    assert!((expected - 0.75).abs() < 1e-9, "{expected}");
    assert!((f64::from(read) - expected).abs() < 1e-6, "{read}");
    assert!((host.get(azimuth) - expected).abs() < 1e-9);
    assert_eq!(reached, []);
    // Each step of the count as a sender puts it in the middle of its share
    // of 14 bits, which index 0x40 scales up by Min-Center-Max.
    for step in 0..11_u32 {
        let value = u16::try_from((16_384 * step).div_ceil(11) + 16_384 / 22).expect("14 bits");
        play(&host, &rpn(0, 0x40, value));
        assert_eq!(host.get(count), f64::from(step) / 10.0, "step {step}");
    }
}

#[test]
fn a_stepped_parameter_takes_a_share_for_each_step_and_an_on_off_parameter_its_halves() {
    let host = running();
    let lid = index(&host, "lid");
    let sordino = index(&host, "sordino");
    let count = index(&host, "count");
    // On channel 1, where the profile is on, at the edges of the profile's
    // ranges of the lid's positions.
    for (bits, position) in [
        (0x3333_3333, 0.0),
        (0x3333_3334, 1.0),
        (0x9999_999A, 3.0),
        (0xCCCC_CCCC, 3.0),
        (0xCCCC_CCCD, 4.0),
    ] {
        play(&host, &[registered(0, 0x41, 7, bits)]);
        assert_eq!(host.get(lid), position / 4.0, "{bits:#x}");
    }
    for (bits, expected) in [(0x7FFF_FFFF, 0.0), (0x8000_0000, 1.0)] {
        play(&host, &[registered(0, 0x41, 0x20, bits)]);
        assert_eq!(host.get(sordino), expected, "{bits:#x}");
    }
    // The count's 11 steps, each a share of the 32 bits.
    for (bits, step) in [
        (0, 0.0),
        (0x1745_D174, 0.0),
        (0x1745_D175, 1.0),
        (u32::MAX, 10.0),
    ] {
        play(&host, &[registered(9, 0, 0x40, bits)]);
        assert_eq!(host.get(count), step / 10.0, "{bits:#x}");
    }
}

#[test]
fn a_claimed_controller_moves_its_parameter_only_where_the_profile_is_on() {
    let host = running();
    let lid = index(&host, "lid");
    let azimuth = index(&host, "azimuth");
    // The profile is on at channel 1: the lid moves there and not on 3, and
    // the azimuth, which no profile claims, moves on 3.
    play(
        &host,
        &[registered(2, 0x41, 7, 0), registered(2, 0x3D, 0, 0)],
    );
    assert_eq!((host.get(lid), host.get(azimuth)), (0.75, 0.0));
    play(&host, &[registered(0, 0x41, 7, 0)]);
    assert_eq!(host.get(lid), 0.0);
    // Off, which the next tick reads: the lid moves nowhere.
    PROFILE_ON.set(false);
    host.idle();
    play(&host, &[registered(0, 0x41, 7, u32::MAX)]);
    assert_eq!(host.get(lid), 0.0);
    // On again.
    PROFILE_ON.set(true);
    host.idle();
    play(&host, &[registered(0, 0x41, 7, u32::MAX)]);
    assert_eq!(host.get(lid), 1.0);
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_sweep_asks_the_host_to_re_read_every_few_ticks_and_once_when_it_rests() {
    let host = running();
    host.idle();
    let _ = host.calls();
    // A second of sweeping at a block a tick, and a tick at rest.
    let mut asked = 0;
    for step in 0..60_u32 {
        play(&host, &[registered(0, 0x3D, 0, step << 26)]);
        host.idle();
        asked += re_reads(&host.calls());
    }
    host.idle();
    asked += re_reads(&host.calls());
    // At once, then every ten ticks, then at rest.
    assert_eq!(asked, 7);
    host.idle();
    assert_eq!(re_reads(&host.calls()), 0);
}

#[test]
fn the_midi_that_the_plugin_sends_itself_moves_nothing() {
    let host = running();
    let azimuth = index(&host, "azimuth");
    let sender = SENDER.take().expect("a plugin was made");
    sender.send(Message::Registered {
        group: Group::FIRST,
        channel: Channel::from_wire(0),
        bank: 0x3D,
        index: 0,
        value: 1.0,
    });
    let (read, reached) = play(&host, &[]);
    assert_eq!((read, host.get(azimuth)), (0.5, 0.5));
    assert_eq!(reached, [(0x3D, 0)], "the processor reads what it sent");
}

#[test]
fn a_learned_controller_wins_over_a_tied_one_in_the_same_block() {
    let host = running();
    let azimuth = index(&host, "azimuth");
    let expression = |frame, value| {
        at(
            frame,
            0,
            ChannelMessage::ControlChange {
                controller: 11,
                value,
            },
        )
    };
    let tied = |frame, value| {
        at(
            frame,
            0,
            ChannelMessage::RegisteredController {
                bank: 0x3D,
                index: 0,
                value,
            },
        )
    };
    // Whichever comes later in the block, learn writes after the route.
    play(&host, &[expression(0, 0), tied(10, u32::MAX)]);
    assert_eq!(host.get(azimuth), 0.0);
    play(&host, &[tied(0, 0), expression(10, u32::MAX)]);
    assert_eq!(host.get(azimuth), 1.0);
}
