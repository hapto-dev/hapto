//! Tests typed controller reads:
//! - Each typed controller's address and default.
//! - MIDI 1.0's, from a keyboard's own values.
//! - Each from its own message only.
//! - A registered, an assignable and a note's own.
//! - Each sent and read back unchanged.

use hapto_midi::controller::{self, Address, Controller};
use hapto_midi::{Centred, Channel, Decoder, Group, Message, MidiOut, Pedal};
use hapto_ump::{Event, EventList, Midi1Message, Midi1Voice, Upgrade};

/// Returns a MIDI 1.0 control change, upgraded as a keyboard's is and then
/// decoded.
fn sent(controller: u8, value: u8) -> Message<'static> {
    let voice = Midi1Voice {
        group: 0,
        channel: 0,
        message: Midi1Message::ControlChange { controller, value },
    };
    let mut upgraded = EventList::with_capacity(4);
    Upgrade::new().event(&voice.event(0), &mut upgraded);
    decode(upgraded.as_slice()[0])
}

/// Returns the one message that `event` decodes to.
fn decode(event: Event) -> Message<'static> {
    let mut decoder = Decoder::new();
    let message = decoder.decode(&event).next().expect("a message");
    match message {
        Message::SysEx { .. } => panic!("no SysEx here"),
        // A message that borrows nothing can take the `'static` lifetime.
        other => owned(other),
    }
}

fn owned(message: Message<'_>) -> Message<'static> {
    match message {
        Message::Control {
            group,
            channel,
            controller,
            value,
        } => Message::Control {
            group,
            channel,
            controller,
            value,
        },
        Message::Registered {
            group,
            channel,
            bank,
            index,
            value,
        } => Message::Registered {
            group,
            channel,
            bank,
            index,
            value,
        },
        Message::Assignable {
            group,
            channel,
            bank,
            index,
            value,
        } => Message::Assignable {
            group,
            channel,
            bank,
            index,
            value,
        },
        Message::NoteControl {
            note,
            controller,
            value,
        } => Message::NoteControl {
            note,
            controller,
            value,
        },
        other => panic!("not a controller: {other}"),
    }
}

#[test]
fn a_keyboards_values_read_typed_and_its_defaults_as_the_controllers_rest() {
    assert_eq!(controller::PAN.read(&sent(10, 0)), Some(Centred::new(-1.0)));
    assert_eq!(
        controller::PAN.read(&sent(10, 64)),
        Some(Centred::CENTRE),
        "the middle, exactly"
    );
    assert_eq!(
        controller::PAN.read(&sent(10, 127)),
        Some(Centred::new(1.0))
    );
    // A default is what a keyboard's default value reads as.
    assert_eq!(
        controller::VOLUME.read(&sent(7, 100)),
        Some(controller::VOLUME.default())
    );
    assert_eq!(
        controller::EXPRESSION.read(&sent(11, 127)),
        Some(controller::EXPRESSION.default())
    );
    assert_eq!(
        controller::BRIGHTNESS.read(&sent(74, 64)),
        Some(controller::BRIGHTNESS.default())
    );
}

#[test]
fn a_pedal_is_down_from_the_middle_and_keeps_its_depth_for_half_pedal() {
    let up = controller::SUSTAIN.read(&sent(64, 63)).expect("the damper");
    let half = controller::SUSTAIN.read(&sent(64, 64)).expect("the damper");
    let down = controller::SUSTAIN
        .read(&sent(64, 127))
        .expect("the damper");
    assert!(!up.is_down() && half.is_down() && down.is_down());
    assert_eq!((half.depth(), down), (0.5, Pedal::DOWN));
    // A switch reads as on or off.
    assert_eq!(controller::LEGATO.read(&sent(68, 64)), Some(true));
    assert_eq!(controller::PORTAMENTO.read(&sent(65, 10)), Some(false));
}

#[test]
fn a_controller_reads_its_own_message_and_no_other() {
    let volume = sent(7, 100);
    assert_eq!(controller::PAN.read(&volume), None);
    assert_eq!(controller::SUSTAIN.read(&volume), None);
    let note_on = Message::NoteOn(hapto_midi::NoteOn::new(hapto_midi::Key::C4, 1.0));
    assert_eq!(controller::VOLUME.read(&note_on), None);
    // A note's own brightness is not the channel's.
    let own = decode(Event::new(0, [0x4000_3C4A, u32::MAX, 0, 0]));
    assert_eq!(controller::BRIGHTNESS.read(&own), None);
    let (note, bright) = controller::BRIGHTNESS
        .read_note(&own)
        .expect("a note's brightness");
    assert_eq!((note.key.wire(), bright), (60, Centred::new(1.0)));
}

#[test]
fn registered_and_assignable_controllers_read_by_bank_and_index() {
    // Registered controller 0/1, the fine tuning, at its middle.
    let fine = decode(Event::new(0, [0x4020_0001, 0x8000_0000, 0, 0]));
    assert_eq!(controller::FINE_TUNING.read(&fine), Some(Centred::CENTRE));
    assert_eq!(controller::COARSE_TUNING.read(&fine), None);
    // A plugin's own, on assignable controller 1/7.
    const CUTOFF: Controller<f32> = Controller::assignable(1, 7, 0.5);
    let cutoff = decode(Event::new(0, [0x4030_0107, u32::MAX, 0, 0]));
    assert_eq!(CUTOFF.read(&cutoff), Some(1.0));
    assert_eq!(CUTOFF.default(), 0.5);
}

/// Sends `message` through a block's MIDI out and returns it decoded again.
fn round_trip(message: Message<'_>) -> Message<'static> {
    let mut packets = EventList::with_capacity(4);
    MidiOut::new(&mut packets).send(0, message);
    decode(packets.as_slice()[0])
}

#[test]
fn a_controllers_message_reads_back_as_it_was_sent() {
    let (group, channel) = (Group::FIRST, Channel::number(3));
    let pan = round_trip(controller::PAN.message(group, channel, Centred::new(-0.5)));
    let read = controller::PAN.read(&pan).expect("a pan").get();
    assert!((read + 0.5).abs() < 1e-6, "{read}");
    assert!(matches!(pan, Message::Control { channel: c, .. } if c == channel));
    let damper = round_trip(controller::SUSTAIN.message(group, channel, Pedal::DOWN));
    assert_eq!(controller::SUSTAIN.read(&damper), Some(Pedal::DOWN));
    let legato = round_trip(controller::LEGATO.message(group, channel, true));
    assert_eq!(controller::LEGATO.read(&legato), Some(true));
    let fine = round_trip(controller::FINE_TUNING.message(group, channel, Centred::new(0.25)));
    let read = controller::FINE_TUNING.read(&fine).expect("a tuning").get();
    assert!((read - 0.25).abs() < 1e-6, "{read}");
}

#[test]
fn a_value_that_is_not_a_number_reads_as_each_types_rest() {
    use hapto_midi::ControllerValue;
    assert_eq!(f32::from_unit(f32::NAN), 0.0);
    assert_eq!(Centred::from_unit(f32::NAN), Centred::CENTRE);
    assert_eq!(Centred::new(f32::NAN), Centred::CENTRE);
    assert_eq!(Pedal::new(f32::NAN), Pedal::UP);
    // Out of range, each is clamped to its ends.
    assert_eq!(Centred::from_unit(2.0), Centred::new(1.0));
    assert_eq!(f32::from_unit(-1.0), 0.0);
}

#[test]
fn a_controller_made_at_run_time_is_the_one_its_constant_would_be() {
    let (group, channel) = (Group::FIRST, Channel::number(2));
    let swell = Controller::control(20, 0.5_f32);
    assert_eq!(swell.address(), Address::Control(20));
    let full = round_trip(swell.message(group, channel, 1.0));
    assert_eq!(swell.read(&full), Some(1.0));
    let fine = Controller::registered(0, 1, Centred::CENTRE);
    assert_eq!(fine.address(), controller::FINE_TUNING.address());
    let cutoff = Controller::assignable(1, 7, 0.5_f32);
    assert_eq!(cutoff.address(), Address::Assignable { bank: 1, index: 7 });
    let shut = round_trip(cutoff.message(group, channel, 0.0));
    assert_eq!(cutoff.read(&shut), Some(0.0));
}

#[test]
fn every_controller_midi_1_0_defines_has_a_name_and_no_other_does() {
    // The numbers that MIDI 1.0's table of controllers leaves undefined.
    let undefined = |number: u8| {
        matches!(
            number,
            3 | 9 | 14 | 15 | 20..=31 | 35 | 41 | 46 | 47 | 52..=63 | 85..=87 | 89 | 90 | 102..=119
        )
    };
    let mut names = std::collections::HashSet::new();
    for number in 0..=127 {
        let name = controller::name(number);
        assert_eq!(
            name.is_none(),
            undefined(number),
            "controller {number}: {name:?}"
        );
        if let Some(name) = name {
            assert!(names.insert(name), "{name} names two controllers");
        }
    }
    assert_eq!(controller::name(128), None, "past MIDI 1.0's 7 bits");
}

#[test]
fn every_registered_per_note_controller_midi_2_0_defines_has_a_name_and_no_other_does() {
    // The UMP specification's numbers, the orchestral articulation profile's
    // playing position and the piano profile's key, hammer and damper.
    let defined = |number: u8| matches!(number, 1..=3 | 7 | 8 | 10..=15 | 70..=79 | 91..=95);
    let mut names = std::collections::HashSet::new();
    for number in 0..=255 {
        let name = controller::per_note_name(number);
        assert_eq!(
            name.is_some(),
            defined(number),
            "controller {number}: {name:?}"
        );
        if let Some(name) = name {
            assert!(names.insert(name), "{name} names two controllers");
        }
    }
}

#[test]
fn a_registered_per_note_controller_rests_at_the_centre_full_or_0() {
    let rests: Vec<(u8, f32)> = (0..=255)
        .filter_map(|number| controller::per_note_default(number).map(|rest| (number, rest)))
        .filter(|&(_, rest)| rest != 0.0)
        .collect();
    let centre = [8, 10, 12, 71, 72, 73, 74, 75, 76, 77, 78].map(|number| (number, 0.5));
    let full = [(7, 1.0), (11, 1.0)];
    let mut expected = [centre.as_slice(), full.as_slice()].concat();
    expected.sort_by_key(|&(number, _)| number);
    assert_eq!(rests, expected);
    // The pitch rests at its note's own, and a reserved number has no rest.
    assert_eq!(controller::per_note_default(3), None);
    assert_eq!(controller::per_note_default(64), None);
    assert_eq!(controller::per_note_default(15), Some(0.0));
}

#[test]
fn each_typed_controller_is_at_its_address_with_its_default() {
    use controller::*;
    let control = Address::Control;
    let tuning = |index| Address::Registered { bank: 0, index };
    let volume = (hapto_ump::scale::up_7_to_32(100) as f64 / u32::MAX as f64) as f32;
    let levels = [MOD_WHEEL, BREATH, FOOT, VOLUME, EXPRESSION];
    assert_eq!(
        levels.map(|level| (level.address(), level.default())),
        [
            (control(1), 0.0),
            (control(2), 0.0),
            (control(4), 0.0),
            (control(7), volume),
            (control(11), 1.0)
        ]
    );
    let centred = [BALANCE, PAN, BRIGHTNESS, FINE_TUNING, COARSE_TUNING];
    assert_eq!(
        centred.map(|value| (value.address(), value.default())),
        [control(8), control(10), control(74), tuning(1), tuning(2)]
            .map(|at| (at, Centred::CENTRE))
    );
    assert_eq!(
        [SUSTAIN, SOSTENUTO, SOFT].map(|pedal| (pedal.address(), pedal.default())),
        [control(64), control(66), control(67)].map(|at| (at, Pedal::UP))
    );
    assert_eq!(
        [PORTAMENTO, LEGATO, HOLD_2].map(|switch| (switch.address(), switch.default())),
        [control(65), control(68), control(69)].map(|at| (at, false))
    );
}
