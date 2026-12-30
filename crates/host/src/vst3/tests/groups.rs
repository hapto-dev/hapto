//! Tests of a plugin's UMP groups through the VST3 exporter, which offers an
//! event bus for each group that the plugin declares.

use std::cell::Cell;

use ::vst3::Steinberg::Vst::{
    BusDirection, BusDirections_, BusType, BusTypes_, ControllerNumbers_,
};
use ::vst3::Steinberg::{kInvalidArgument, kResultOk};
use hapto_midi::controller::VOLUME;
use hapto_midi::{Articulations, Channel, Classification, Group, Message, NoteId};
use hapto_ump::SysEx7;
use hapto_ump::SysExForm::{End, Start};

use super::super::{BusEvent, HostCall, RESTART_ARTICULATIONS, TestHost};
use super::{GAIN, Sender, Table, note_on};
use crate::layout::Stereo;
use crate::{Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

/// The first proxy's id, which starts the range that Hapto reserves.
const FIRST_PROXY: u32 = 0x7FFF_0000;
/// How many proxies a group's grid has, 16 channels by 130 controllers.
const GRID: u32 = 2080;
/// How many proxies the pool has.
const POOL: u32 = 128;
/// The first id of the second group's grid, which follows the pool.
const SECOND_GRID: u32 = FIRST_PROXY + GRID + POOL;
/// VST3's number for the pitch bend.
const BEND: u32 = 129;
/// VST3's type for a tuning expression.
const TUNING: u32 = 2;
/// VST3's type for MIDI 2.0's registered per-note controller 7, the volume.
const NOTE_VOLUME: u32 = 202_007;
/// VST3's type for a note-on's attribute of type 0x10.
const ORCHESTRAL: u32 = 203_016;
/// VST3's type for a note-off's attribute of type 0x10.
const ORCHESTRAL_OFF: u32 = 204_016;
const INPUT: BusDirection = BusDirections_::kInput as BusDirection;
const OUTPUT: BusDirection = BusDirections_::kOutput as BusDirection;

thread_local! {
    /// How many variations of core sound subclass 0 the plugin plays on its
    /// third group, which a test changes.
    static THIRD: Cell<u8> = const { Cell::new(3) };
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

/// A MIDI thru, which sends on every message as it came, and for each
/// note-on sends the volume on the second group.
#[derive(Default)]
struct Thru;

impl Processor for Thru {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi.iter() {
            midi_out.send(frame, message);
            if let Message::NoteOn(_) = message {
                let volume = VOLUME.message(Group::from_wire(1), Channel::FIRST, 1.0);
                midi_out.send(frame, volume);
            }
        }
        Status::Continue
    }
}

/// A processor that sends the first two groups' SysEx in interleaved
/// packets, so the second group's begins while the first group's is under
/// way.
#[derive(Default)]
struct Interleaved;

impl Processor for Interleaved {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        for (frame, group, form, data) in [
            (0, 0, Start, [1; 6]),
            (1, 1, Start, [2; 6]),
            (2, 0, End, [3; 6]),
            (3, 1, End, [4; 6]),
        ] {
            let packet = SysEx7::new(group, form, &data);
            block.midi_out.send_packet(packet.event(frame));
        }
        Status::Continue
    }
}

/// A plugin around processor `R` that takes three groups of MIDI, and sends
/// them if `SENDS`. It plays core sound subclass 0 in one variation more than
/// its group's number, or in as many as [`THIRD`] says on its third group.
struct Grouped<R, const SENDS: bool = true>(R);

impl<R: Processor<Layout = Stereo> + Default, const SENDS: bool> Plugin for Grouped<R, SENDS> {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.grouped",
        vst3_class_id: [14; 16],
        midi_output: SENDS,
        midi_groups: 3,
        ..<Sender<R, true> as Plugin>::INFO
    };
    type Params = Table;
    type Processor = R;

    fn new(_: Table, _parts: Parts) -> Self {
        Grouped(R::default())
    }

    fn activate(&mut self, _: &ProcessSetup) -> R {
        R::default()
    }

    fn articulations(&self, group: Group, _channel: Channel) -> Articulations {
        let number = match group.wire() {
            2 => THIRD.get(),
            group => group.saturating_add(2),
        };
        Articulations::NONE.with(Classification::CORE, 0x0, number)
    }
}

/// Returns a host of `P`, set up and started.
fn playing<P: Plugin>() -> TestHost<P> {
    let host = TestHost::<P>::new();
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    host
}

/// Plays one block of `events`, each on the bus that it names, with
/// `queues`.
fn play<P: Plugin>(
    host: &mut TestHost<P>,
    events: &[(i32, BusEvent<'_>)],
    queues: &[(u32, &[(i32, f64)])],
) {
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let block = &mut [&mut left[..], &mut right[..]];
    assert_eq!(host.process_bus_events(block, 16, events, queues), Ok(()));
}

/// Returns the note-ons, note-offs, note pitches and controllers that the
/// plugin heard in the last block, each with its group's number from 0.
fn heard<P: Plugin>(host: &TestHost<P>) -> Vec<(u8, Message<'static>)> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(_, message)| {
                    let owned = match message {
                        Message::NoteOn(on) => Message::NoteOn(on),
                        Message::NoteOff(off) => Message::NoteOff(off),
                        Message::NotePitch { note, pitch } => Message::NotePitch { note, pitch },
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
                        _ => return None,
                    };
                    Some((message.group().wire(), owned))
                })
                .collect()
        })
        .expect("active")
}

/// Returns the group and key of each note-on that the plugin heard in the
/// last block.
fn keys_on<P: Plugin>(host: &TestHost<P>) -> Vec<(u8, u8)> {
    heard(host)
        .into_iter()
        .filter_map(|(group, message)| match message {
            Message::NoteOn(on) => Some((group, on.key.wire())),
            _ => None,
        })
        .collect()
}

/// Returns each event that the plugin sent in the last block as its bus and
/// its kind.
fn sent_kinds<P: Plugin>(host: &mut TestHost<P>) -> Vec<(i32, &'static str)> {
    host.sent_on_buses()
        .into_iter()
        .map(|(bus, event)| {
            let kind = match event {
                BusEvent::NoteOn { .. } => "note",
                BusEvent::Controller { .. } => "controller",
                BusEvent::Expression { .. } => "expression",
                BusEvent::IntExpression { .. } => "attribute",
                BusEvent::SysEx { .. } => "sysex",
                _ => "other",
            };
            (bus, kind)
        })
        .collect()
}

#[test]
fn a_plugin_offers_an_event_bus_for_each_of_its_groups() {
    let host = TestHost::<Grouped<Quiet>>::new();
    let (main, aux) = (BusTypes_::kMain as BusType, BusTypes_::kAux as BusType);
    let expected = [
        ("Group 1".to_owned(), main),
        ("Group 2".to_owned(), aux),
        ("Group 3".to_owned(), aux),
    ];
    assert_eq!(host.event_buses(INPUT), expected);
    assert_eq!(host.event_buses(OUTPUT), expected);
    assert_eq!(host.event_bus(INPUT, 3), Err(kInvalidArgument));
    let one = TestHost::<Sender<Quiet, true>>::new();
    assert_eq!(one.event_buses(INPUT), [("Group 1".to_owned(), main)]);
    // A plugin that takes MIDI and sends none has no event output.
    let listens = TestHost::<Grouped<Quiet, false>>::new();
    assert_eq!(listens.event_buses(INPUT).len(), 3);
    assert_eq!(listens.event_buses(OUTPUT), []);
}

#[test]
fn each_bus_s_notes_reach_the_plugin_on_its_own_group() {
    let mut host = playing::<Grouped<Quiet>>();
    play(
        &mut host,
        &[
            (0, note_on(4, 60, 1.0, 0.0, 3)),
            (2, note_on(4, 62, 1.0, 0.0, 3)),
            // A bus past the plugin's groups.
            (3, note_on(4, 64, 1.0, 0.0, 4)),
        ],
        &[],
    );
    let notes: Vec<(u8, u8, NoteId)> = heard(&host)
        .into_iter()
        .filter_map(|(group, message)| match message {
            Message::NoteOn(on) => Some((group, on.key.wire(), on.id)),
            _ => None,
        })
        .collect();
    assert_eq!(
        notes,
        [(0, 60, NoteId::hosts(3)), (2, 62, NoteId::hosts(3))]
    );
}

#[test]
fn an_input_bus_that_the_host_deactivated_is_not_read() {
    let mut host = playing::<Grouped<Quiet>>();
    let notes = [
        (0, note_on(4, 60, 1.0, 0.0, 3)),
        (1, note_on(4, 62, 1.0, 0.0, 3)),
    ];
    assert_eq!(host.activate_event_bus(INPUT, 1, false), kResultOk);
    play(&mut host, &notes, &[]);
    assert_eq!(keys_on(&host), [(0, 60)]);
    assert_eq!(host.activate_event_bus(INPUT, 1, true), kResultOk);
    play(&mut host, &notes, &[]);
    assert_eq!(keys_on(&host), [(0, 60), (1, 62)]);
    assert_eq!(
        host.activate_event_bus(INPUT, 3, true),
        kInvalidArgument,
        "past the plugin's groups"
    );
}

#[test]
fn an_integer_expression_reaches_the_note_on_its_own_bus_and_channel() {
    let mut host = playing::<Grouped<Quiet>>();
    // Two notes under one id, on two buses, and the second on channel 6.
    let mut second = note_on(4, 62, 1.0, 0.0, 3);
    if let BusEvent::NoteOn { channel, .. } = &mut second {
        *channel = 5;
    }
    let volume = BusEvent::IntExpression {
        offset: 4,
        id: 3,
        kind: NOTE_VOLUME,
        // The controller's value is the low 32 bits alone.
        value: 0x1_1234_5678,
    };
    play(
        &mut host,
        &[(0, note_on(4, 60, 1.0, 0.0, 3)), (1, second), (1, volume)],
        &[],
    );
    let last = host
        .component()
        .heard(|midi| midi.packets().last().map(|packet| packet.words))
        .expect("active");
    assert_eq!(last, Some([0x4105_3E07, 0x1234_5678, 0, 0]));
}

#[test]
fn a_note_s_expression_and_attribute_name_it_on_its_own_bus() {
    let mut host = playing::<Grouped<Quiet>>();
    // Two notes under one id, on two buses, then an expression for each and
    // an attribute for the second group's.
    let up = |bus| {
        (
            bus,
            BusEvent::Expression {
                offset: 4,
                id: 3,
                kind: TUNING,
                value: 0.5 + 0.5 / 240.0,
            },
        )
    };
    play(
        &mut host,
        &[
            (0, note_on(4, 60, 1.0, 0.0, 3)),
            (1, note_on(4, 62, 1.0, 0.0, 3)),
            up(0),
            up(1),
            (
                1,
                BusEvent::IntExpression {
                    offset: 4,
                    id: 3,
                    kind: ORCHESTRAL,
                    value: 1,
                },
            ),
        ],
        &[],
    );
    let heard = heard(&host);
    let attributes: Vec<(u8, bool)> = heard
        .iter()
        .filter_map(|(group, message)| match message {
            Message::NoteOn(on) => Some((*group, on.attribute().is_some())),
            _ => None,
        })
        .collect();
    assert_eq!(attributes, [(0, false), (1, true)]);
    let pitches: Vec<(u8, f32)> = heard
        .iter()
        .filter_map(|(group, message)| match message {
            Message::NotePitch { pitch, .. } => Some((*group, pitch.semitones())),
            _ => None,
        })
        .collect();
    assert_eq!(
        pitches,
        [(0, 60.5), (1, 62.5)],
        "each group's own note, half a semitone up"
    );
}

#[test]
fn a_controller_on_a_later_bus_comes_through_its_group_s_own_proxy() {
    let mut host = playing::<Grouped<Quiet>>();
    // The first group's proxies keep their ids, and the later groups' follow
    // the pool.
    assert_eq!(host.midi_mapping_on(0, 0, 7), Some(FIRST_PROXY + 7));
    let second = SECOND_GRID + 7;
    assert_eq!(host.midi_mapping_on(1, 0, 7), Some(second));
    assert_eq!(
        host.midi_mapping_on(3, 0, 7),
        None,
        "past the plugin's groups"
    );
    // The fourth group's proxy, which the plugin doesn't take.
    let fourth = SECOND_GRID + 2 * GRID + 7;
    play(
        &mut host,
        &[],
        &[(second, &[(4, 1.0)]), (fourth, &[(4, 1.0)])],
    );
    let controls: Vec<(u8, u8)> = heard(&host)
        .into_iter()
        .filter_map(|(group, message)| match message {
            Message::Control { controller, .. } => Some((group, controller)),
            _ => None,
        })
        .collect();
    assert_eq!(controls, [(1, 7)]);
    let dropped = host.component().heard(|midi| midi.dropped().messages);
    assert_eq!(
        dropped,
        Some(0),
        "the fourth group's proxy uses no room and loses nothing"
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "lists 6,240 proxies, as the learn tests list one group's"
)]
fn each_group_s_proxies_are_on_its_own_bus_in_the_list_of_midi_1_0_controllers() {
    let host = playing::<Grouped<Quiet>>();
    let buses = host.midi1_buses(BusDirections_::kInput);
    assert_eq!(buses.len(), (3 * GRID) as usize);
    let second = SECOND_GRID + 7;
    assert!(buses.contains(&(second, 1)), "{:?}", &buses[..4]);
}

#[test]
fn a_later_group_s_proxy_is_read_and_written_as_the_first_group_s_is() {
    let host = TestHost::<Grouped<Quiet>>::new();
    let bend = SECOND_GRID + BEND;
    assert_eq!(host.normalized(bend), 0.5, "the bend's centre");
    assert_eq!(host.text(bend, 1.0).as_deref(), Some("16383"));
    assert_eq!(host.parse(bend, "16383"), Some(1.0));
    // A write is accepted, and the controller goes only through `process`.
    assert_eq!(host.set_normalized(bend, 0.25), Ok(()));
    assert_eq!(host.normalized(bend), 0.5);
    // The fourth group's, which the plugin doesn't take.
    let fourth = SECOND_GRID + 2 * GRID + BEND;
    assert_eq!(host.text(fourth, 1.0), None);
    assert!(host.set_normalized(fourth, 0.25).is_err());
}

#[test]
fn a_note_ends_before_a_controller_though_another_group_strikes_its_key_there() {
    let mut host = playing::<Grouped<Quiet>>();
    play(&mut host, &[(0, note_on(0, 60, 1.0, 0.0, 1))], &[]);
    let pedal = host.midi_mapping(0, 64).expect("mapped");
    let off = BusEvent::NoteOff {
        offset: 4,
        channel: 0,
        pitch: 60,
        velocity: 0.0,
        id: 1,
    };
    let events = [(1, note_on(4, 60, 1.0, 0.0, 2)), (0, off)];
    play(&mut host, &events, &[(pedal, &[(4, 1.0)])]);
    let order: Vec<(u8, &str)> = heard(&host)
        .iter()
        .map(|(group, message)| match message {
            Message::NoteOn(_) => (*group, "on"),
            Message::NoteOff(_) => (*group, "off"),
            _ => (*group, "pedal"),
        })
        .collect();
    assert_eq!(order, [(0, "off"), (0, "pedal"), (1, "on")]);
}

#[test]
fn each_kind_of_message_on_a_later_bus_reaches_the_plugin_on_its_group() {
    let mut host = playing::<Grouped<Quiet>>();
    let song_select = ControllerNumbers_::kSystemSongSelect as u8;
    let attribute = |id, kind| BusEvent::IntExpression {
        offset: 4,
        id,
        kind,
        value: 1,
    };
    play(
        &mut host,
        &[
            (2, note_on(4, 62, 1.0, 0.0, 3)),
            (
                2,
                BusEvent::Pressure {
                    offset: 4,
                    channel: 0,
                    pitch: 62,
                    pressure: 0.5,
                    id: 3,
                },
            ),
            (2, attribute(3, ORCHESTRAL_OFF)),
            (
                2,
                BusEvent::NoteOff {
                    offset: 4,
                    channel: 0,
                    pitch: 62,
                    velocity: 0.5,
                    id: 3,
                },
            ),
            // A note with both an attribute and a tuning, which follows it as
            // a pitch of its own.
            (2, attribute(4, ORCHESTRAL)),
            (2, note_on(4, 64, 1.0, 50.0, 4)),
            // A note-on at velocity 0, which ends the note on its key.
            (2, note_on(4, 66, 0.0, 0.0, 5)),
            (
                2,
                BusEvent::Controller {
                    offset: 4,
                    channel: 0,
                    controller: 7,
                    value: 100,
                    value2: 0,
                },
            ),
            (
                2,
                BusEvent::Controller {
                    offset: 4,
                    channel: 0,
                    controller: song_select,
                    value: 5,
                    value2: 0,
                },
            ),
            (
                2,
                BusEvent::SysEx {
                    offset: 4,
                    bytes: &[0xF0, 0x7D, 0x01, 0xF7],
                },
            ),
        ],
        &[],
    );
    // Each packet's group is the low nibble of its first word's high byte.
    let groups: Vec<u32> = host
        .component()
        .heard(|midi| {
            midi.packets()
                .map(|packet| packet.words[0] >> 24 & 0xF)
                .collect()
        })
        .expect("active");
    assert_eq!(groups.len(), 9, "{groups:?}");
    assert!(groups.iter().all(|&group| group == 2), "{groups:?}");
    let ended: Vec<(u8, bool)> = heard(&host)
        .into_iter()
        .filter_map(|(_, message)| match message {
            Message::NoteOff(off) => Some((off.key.wire(), off.attribute().is_some())),
            _ => None,
        })
        .collect();
    assert_eq!(
        ended,
        [(62, true), (66, false)],
        "each with its own attribute"
    );
}

#[test]
fn each_group_s_proxies_are_listed_after_the_pool() {
    let host = TestHost::<Grouped<Quiet>>::new();
    let own = host.parameter_count() - (3 * GRID + POOL) as usize;
    let first = host.parameter(own).expect("listed");
    assert_eq!(
        (first.id, first.title.as_str()),
        (FIRST_PROXY, "MIDI CC 0, channel 1")
    );
    for group in [2, 3] {
        let index = own + (GRID + POOL + (group - 2) * GRID) as usize;
        let listed = host.parameter(index).expect("listed");
        assert_eq!(listed.id, SECOND_GRID + (group - 2) * GRID);
        assert_eq!(listed.title, format!("MIDI CC 0, group {group}, channel 1"));
    }
    assert!(host.parameter(own + (3 * GRID + POOL) as usize).is_none());
}

#[test]
fn the_plugin_s_own_automation_lands_after_every_group_s_proxies() {
    let mut host = playing::<Grouped<Quiet>>();
    // A host that moves every proxy of the three groups, and the pool's,
    // before the plugin's own parameter. Miri takes one in 60 of them, so
    // only an ordinary run has more than the plugin reads without counting
    // the proxies.
    let stride = if cfg!(miri) { 60 } else { 1 };
    let point: &[(i32, f64)] = &[(0, 0.5)];
    let mut queues: Vec<(u32, &[(i32, f64)])> = (0..3 * GRID + POOL)
        .step_by(stride)
        .map(|proxy| (FIRST_PROXY + proxy, point))
        .collect();
    queues.push((GAIN, &[(3, 0.0)]));
    play(&mut host, &[], &queues);
    assert_eq!(host.normalized(GAIN), 0.0, "the plugin's own point landed");
}

#[test]
fn each_group_s_messages_go_out_on_its_own_bus_unless_the_host_deactivated_it() {
    let mut host = playing::<Grouped<Thru>>();
    let note = [(2, note_on(4, 60, 1.0, 0.0, 5))];
    play(&mut host, &note, &[]);
    assert_eq!(sent_kinds(&mut host), [(2, "note"), (1, "controller")]);
    assert_eq!(host.component().lost_out(), 0);
    assert_eq!(host.activate_event_bus(OUTPUT, 1, false), kResultOk);
    play(&mut host, &note, &[]);
    assert_eq!(sent_kinds(&mut host), [(2, "note")]);
    assert_eq!(host.component().lost_out(), 1, "the second group's volume");
}

#[test]
fn an_audio_side_reads_what_a_later_group_sends_back_on_its_group() {
    let host = playing::<Grouped<Thru>>();
    let note = hapto_ump::ChannelVoice {
        group: 0,
        channel: 0,
        message: hapto_ump::ChannelMessage::NoteOn {
            note: 60,
            velocity: 0xFFFF,
            attribute: hapto_ump::Attribute::NONE,
        },
    }
    .event(0);
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let input = [0.0_f32; 16];
    let mut out = crate::EventList::with_capacity(crate::MAX_EVENTS);
    let mut side = host.audio_side();
    let outputs = &mut [&mut left[..], &mut right[..]];
    let dropped = side.process_midi(&[&input, &input], outputs, 16, &[], &[note], &mut out);
    assert_eq!(dropped, Ok(0));
    let mut groups: Vec<u8> = out.as_slice().iter().map(crate::Event::group).collect();
    groups.sort_unstable();
    assert_eq!(groups, [0, 1], "the note, and the second group's volume");
    assert_eq!(out.dropped(), 0);
}

#[test]
fn what_a_later_group_sends_goes_out_with_its_own_notes() {
    let mut host = playing::<Grouped<Thru>>();
    // Two notes under one id, the second group's half a semitone up, then a
    // tuning a semitone up on the second group's.
    let up = 0.5 + 1.0 / 240.0;
    play(
        &mut host,
        &[
            (0, note_on(0, 60, 1.0, 0.0, 5)),
            (1, note_on(0, 60, 1.0, 50.0, 5)),
            (
                1,
                BusEvent::Expression {
                    offset: 2,
                    id: 5,
                    kind: TUNING,
                    value: up,
                },
            ),
            // The third group's note with an attribute, and its SysEx.
            (
                2,
                BusEvent::IntExpression {
                    offset: 4,
                    id: 7,
                    kind: ORCHESTRAL,
                    value: 1,
                },
            ),
            (2, note_on(4, 64, 1.0, 0.0, 7)),
            (
                2,
                BusEvent::SysEx {
                    offset: 6,
                    bytes: &[0xF0, 0x7D, 0x01, 0xF7],
                },
            ),
        ],
        &[],
    );
    let sent = host.sent_on_buses();
    let tunings: Vec<(i32, f64)> = sent
        .iter()
        .filter_map(|&(bus, event)| match event {
            BusEvent::Expression {
                kind: TUNING,
                value,
                ..
            } => Some((bus, value)),
            _ => None,
        })
        .collect();
    assert_eq!(tunings.len(), 1, "{sent:?}");
    assert_eq!(tunings[0].0, 1);
    assert!(
        (tunings[0].1 - up).abs() < 1e-6,
        "from its own note's tuning: {}",
        tunings[0].1
    );
    let kinds = sent_kinds(&mut host);
    for kind in ["note", "attribute", "sysex"] {
        assert!(kinds.contains(&(2, kind)), "{kind}: {kinds:?}");
    }
}

#[test]
fn two_groups_sysex_messages_may_interleave() {
    let mut host = playing::<Grouped<Interleaved>>();
    play(&mut host, &[], &[]);
    let whole = |first: u8, last: u8| -> Vec<u8> {
        [0xF0]
            .into_iter()
            .chain([first; 6])
            .chain([last; 6])
            .chain([0xF7])
            .collect()
    };
    let (first, second) = (whole(1, 3), whole(2, 4));
    assert_eq!(
        host.sent_on_buses(),
        [
            (
                0,
                BusEvent::SysEx {
                    offset: 2,
                    bytes: &first
                }
            ),
            (
                1,
                BusEvent::SysEx {
                    offset: 3,
                    bytes: &second
                }
            ),
        ]
    );
    assert_eq!(host.component().lost_out(), 0);
}

#[test]
fn each_group_s_articulations_reach_its_own_bus_and_a_change_is_told() {
    THIRD.set(4);
    let host = TestHost::<Grouped<Quiet>>::new();
    for bus in 0..3 {
        let (answer, table) = host.articulation_info(bus, 0, true);
        assert_eq!(answer, kResultOk);
        assert_eq!(table[0][0], bus as u8 + 2, "bus {bus}");
    }
    assert_eq!(host.articulation_info(3, 0, true).0, kInvalidArgument);
    host.tick();
    assert_eq!(host.calls(), []);
    THIRD.set(6);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_ARTICULATIONS)]);
    assert_eq!(host.articulation_info(2, 0, true).1[0][0], 6);
}
