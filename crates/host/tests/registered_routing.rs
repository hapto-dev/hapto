//! The registered controllers that a plugin ties to its parameters, through
//! the C interface, which has no host route of its own:
//! - A tied controller moves its parameter in the block that it arrives in,
//!   whether it comes as MIDI 2.0's registered controller or as MIDI 1.0's
//!   RPN, and the processor reads the new value in that block.
//! - The host re-reads the values at the next tick, and hears of no gesture,
//!   so it records no automation.
//! - The message still reaches the processor.
//! - A choice takes an equal share of the 32 bits for each label, as MIDI
//!   2.0's bit scaling has it, and an on/off parameter its two halves.
//! - A controller that the Piano Profile claims moves its parameter only on
//!   the profile's channel while the profile is on, and nowhere while it is
//!   off, and an unclaimed one on every channel.

use std::cell::{Cell, RefCell};

use hapto_host::cabi::{HaptoPacket, HostCall, MidiBlock, RESTART_VALUES, TestHost};
use hapto_host::ci::{Identity, Offer, ProfileId};
use hapto_host::layout::Width;
use hapto_host::midi::Message;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    RegisteredController, Status,
};
use hapto_params::{
    Bool, BoolDecl, Choice, ChoiceDecl, Choices, Declarer, Float, FloatDecl, Params,
};
use hapto_ump::{ChannelMessage, ChannelVoice};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;

thread_local! {
    /// Whether a [`Tuned`] offers the Piano Profile on channel 1 on, on the
    /// test's own thread, which ticks it.
    static PROFILE_ON: Cell<bool> = const { Cell::new(true) };
    /// What the processor read in its last block: the fine tuning, and the
    /// registered controllers that reached it.
    static READ: RefCell<(f32, Vec<(u8, u8)>)> = const { RefCell::new((0.0, Vec::new())) };
}

/// The lid of a [`Tuned`] piano, a choice of three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lid {
    Closed,
    Half,
    Open,
}

impl Choices for Lid {
    const LABELS: &'static [&'static str] = &["Closed", "Half", "Open"];

    fn from_index(index: usize) -> Self {
        match index {
            0 => Lid::Closed,
            1 => Lid::Half,
            _ => Lid::Open,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// A fine tuning, a lid and a soft pedal.
#[derive(Clone)]
struct Tuning {
    fine: Float,
    _lid: Choice<Lid>,
    _soft: Bool,
}

impl Params for Tuning {
    fn declare(p: &mut Declarer) -> Self {
        Tuning {
            fine: p.add(FloatDecl::new("fine", "Fine tuning", 0.0..=1.0, 0.5)),
            _lid: p.add(ChoiceDecl::new("lid", "Lid", Lid::Closed)),
            _soft: p.add(BoolDecl::new("soft", "Soft", false)),
        }
    }
}

/// Records what it read in each block.
struct Reading(Tuning);

impl Processor for Reading {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        let fine = self.0.fine.get();
        let registered = block
            .midi
            .messages()
            .filter_map(|message| match message {
                Message::Registered { bank, index, .. } => Some((bank, index)),
                _ => None,
            })
            .collect();
        READ.set((fine, registered));
        Status::Continue
    }
}

/// A piano that ties the channel's fine tuning (bank 0, index 1) and two of
/// the Piano Profile's settings (bank 0x41) to its parameters, and offers
/// the profile on channel 1.
struct Tuned(Tuning);

impl Plugin for Tuned {
    const INFO: PluginInfo = PluginInfo {
        name: "Tuned",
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
            RegisteredController::new(0, 1, "fine"),
            RegisteredController::new(0x41, 7, "lid"),
            RegisteredController::new(0x41, 0x23, "soft"),
        ],
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 7,
        revision: [1, 0, 0, 0],
    });
    type Params = Tuning;
    type Processor = Reading;

    fn new(params: Tuning, _: Parts) -> Self {
        Tuned(params)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Reading {
        Reading(self.0.clone())
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, PROFILE_ON.get()));
    }
}

/// Returns a running host of a [`Tuned`] piano, with its profile on.
fn running() -> TestHost<Tuned> {
    PROFILE_ON.set(true);
    let host = TestHost::<Tuned>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    host
}

/// Returns MIDI 2.0's registered controller `index` of `bank` at `value` on
/// `channel`.
fn registered(channel: u8, bank: u8, index: u8, value: u32) -> HaptoPacket {
    let voice = ChannelVoice {
        group: 0,
        channel,
        message: ChannelMessage::RegisteredController { bank, index, value },
    };
    HaptoPacket {
        frame: 0,
        words: voice.words(),
    }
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

/// Plays one block with `midi` and returns what the processor read.
fn play(host: &TestHost<Tuned>, midi: &[HaptoPacket]) -> (f32, Vec<(u8, u8)>) {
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
fn index(host: &TestHost<Tuned>, key: &str) -> u32 {
    (0..u32::try_from(host.parameter_count()).expect("few"))
        .find(|&index| host.parameter(index).is_some_and(|info| info.key == key))
        .expect("a parameter with that key")
}

#[test]
fn a_tied_controller_moves_its_parameter_in_its_block_and_still_reaches_the_processor() {
    let host = running();
    let fine = index(&host, "fine");
    let _ = host.calls();
    let (read, reached) = play(&host, &[registered(4, 0, 1, 0xC000_0000)]);
    assert!((read - 0.75).abs() < 1e-6, "read in the block: {read}");
    assert!((host.get(fine) - 0.75).abs() < 1e-6);
    assert_eq!(reached, [(0, 1)], "the message reached the processor too");
    // The host re-reads the values at the tick, and hears of no gesture.
    host.idle();
    let calls = host.calls();
    assert!(
        calls
            .iter()
            .any(|call| matches!(call, HostCall::Restart(flags) if flags & RESTART_VALUES != 0)),
        "{calls:?}"
    );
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
    let fine = index(&host, "fine");
    // RPN 0/1, data entry 96 and 0: a quarter past the middle of 14 bits.
    let rpn = [
        control_change(2, 101, 0),
        control_change(2, 100, 1),
        control_change(2, 6, 96),
        control_change(2, 38, 0),
    ];
    let (read, _) = play(&host, &rpn);
    let expected = f64::from(96_u32 << 7) / 16_383.0;
    assert!(
        (f64::from(read) - expected).abs() < 1e-3,
        "{read} against {expected}"
    );
    assert!((host.get(fine) - expected).abs() < 1e-3);
}

#[test]
fn a_choice_takes_a_share_for_each_label_and_an_on_off_parameter_its_halves() {
    let host = running();
    let lid = index(&host, "lid");
    let soft = index(&host, "soft");
    // On channel 1, where the profile is on.
    for (bits, expected) in [(0x5555_5555, 0.0), (0x5555_5556, 0.5), (u32::MAX, 1.0)] {
        play(&host, &[registered(0, 0x41, 7, bits)]);
        assert_eq!(host.get(lid), expected, "{bits:#x}");
    }
    for (bits, expected) in [(0x7FFF_FFFF, 0.0), (0x8000_0000, 1.0)] {
        play(&host, &[registered(0, 0x41, 0x23, bits)]);
        assert_eq!(host.get(soft), expected, "{bits:#x}");
    }
}

#[test]
fn a_claimed_controller_moves_its_parameter_only_where_the_profile_is_on() {
    let host = running();
    let lid = index(&host, "lid");
    let fine = index(&host, "fine");
    // The profile is on at channel 1: the lid moves there and not on 3, and
    // the fine tuning, which no profile claims, moves on 3.
    play(
        &host,
        &[registered(2, 0x41, 7, u32::MAX), registered(2, 0, 1, 0)],
    );
    assert_eq!((host.get(lid), host.get(fine)), (0.0, 0.0));
    play(&host, &[registered(0, 0x41, 7, u32::MAX)]);
    assert_eq!(host.get(lid), 1.0);
    // Off, which the next tick reads: the lid moves nowhere.
    PROFILE_ON.set(false);
    host.idle();
    play(&host, &[registered(0, 0x41, 7, 0)]);
    assert_eq!(host.get(lid), 1.0);
    // On again.
    PROFILE_ON.set(true);
    host.idle();
    play(&host, &[registered(0, 0x41, 7, 0)]);
    assert_eq!(host.get(lid), 0.0);
    assert_eq!(host.faults(), 0);
}
