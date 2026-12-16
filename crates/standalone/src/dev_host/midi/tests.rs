//! The dev host's MIDI: its settings and picks, the log of each message in
//! and out, and the MIDI-CI tab's queue into a block and ring out of one. A
//! MIDI Message Report's channel messages go to the tab until its end or
//! the end of its block.

use std::sync::Arc;
use std::time::Duration;

use hapto_host::standalone::StandaloneBlock;
use hapto_host::{Event, MAX_EVENTS};
use hapto_midi_devices::{Device, Direction, Instant};
use hapto_ump::{Midi1Message, Midi1Voice, SysEx7};

use super::{DevMidi, DeviceShown, INJECT_ROOM, LOG_ROOM, Logged, MidiSettings, Picks, Seen};
use crate::block::Render;
use crate::midi::Listed;
use crate::routing::Filters;

#[test]
fn the_settings_read_back_as_they_were_written_and_a_line_they_cant_read_is_skipped() {
    let mut settings = MidiSettings::default();
    settings
        .picks
        .insert((Direction::Input, "Keystation 49 MK3".to_owned()), false);
    settings
        .picks
        .insert((Direction::Output, "Synth".to_owned()), true);
    let text = settings.write();
    assert_eq!(text, "input off Keystation 49 MK3\noutput on Synth\n");
    // A line from an older version, a state it can't read, an unknown kind
    // and a missing name.
    let noisy = format!("upgrade on\n{text}input maybe Pad\nchannel on Pad\noutput on \n");
    assert_eq!(MidiSettings::read(&noisy), settings);
    assert_eq!(MidiSettings::read(""), MidiSettings::default());
}

#[test]
fn the_author_s_choice_of_a_device_wins_over_the_plugin_s_filter() {
    let plugin = Filters {
        inputs: Arc::new(|device: &Device| device.name() == "Keys"),
        outputs: Arc::new(|_| false),
    };
    let picks = Picks::default();
    let filters = picks.over(&plugin);
    let keys = Device::for_tests("Keys", Direction::Input);
    let pad = Device::for_tests("Pad", Direction::Input);
    let synth = Device::for_tests("Synth", Direction::Output);
    assert!(
        (filters.inputs)(&keys) && !(filters.inputs)(&pad),
        "the plugin's filter"
    );
    picks.set(Direction::Input, "Keys", Some(false));
    picks.set(Direction::Input, "Pad", Some(true));
    picks.set(Direction::Output, "Synth", Some(true));
    assert!(!(filters.inputs)(&keys), "switched off");
    assert!((filters.inputs)(&pad), "switched on");
    assert!((filters.outputs)(&synth), "an output switched on");
    assert!(
        !(filters.outputs)(&Device::for_tests("Pad", Direction::Output)),
        "a choice names one direction"
    );
    picks.set(Direction::Input, "Keys", None);
    assert!(
        (filters.inputs)(&keys),
        "a forgotten choice: the filter again"
    );
}

/// A device as the MIDI tab shows it, switched `on`, which the plugin's own
/// filter passes if `by_filter`.
fn shown(name: &str, direction: Direction, on: bool, by_filter: bool) -> DeviceShown {
    DeviceShown {
        listed: Listed {
            device: Device::for_tests(name, direction),
            wanted: on,
            open: false,
            why: None,
        },
        by_filter,
    }
}

#[test]
fn a_switch_that_agrees_with_the_plugin_s_filter_is_not_kept_as_a_choice() {
    let mut midi = DevMidi::none();
    midi.shown = vec![
        shown("Keys", Direction::Input, true, true),
        shown("Pad", Direction::Input, false, false),
    ];
    midi.pick(Direction::Input, "Keys", false);
    midi.pick(Direction::Input, "Pad", true);
    let keys = (Direction::Input, "Keys".to_owned());
    let pad = (Direction::Input, "Pad".to_owned());
    assert_eq!(
        midi.settings().picks,
        [(keys.clone(), false), (pad, true)].into()
    );
    // Back as the filter has it.
    midi.pick(Direction::Input, "Pad", false);
    assert_eq!(midi.settings().picks, [(keys, false)].into());
    // A device that the tab doesn't list keeps the choice.
    midi.pick(Direction::Output, "Synth", true);
    assert_eq!(midi.settings().picks.len(), 2);
}

#[test]
fn a_device_s_switch_is_picked_when_it_differs_from_the_filter() {
    assert!(shown("Keys", Direction::Input, false, true).picked());
    assert!(!shown("Keys", Direction::Input, true, true).picked());
}

#[test]
fn the_kept_switches_come_back_and_a_new_one_is_kept() {
    let mut kept = MidiSettings::default();
    kept.picks
        .insert((Direction::Input, "Pad".to_owned()), true);
    // A plugin that neither takes nor sends MIDI reads no list.
    let mut midi = DevMidi::new("Test", false, false, &Filters::default(), None, &kept)
        .expect("no devices to reach");
    assert_eq!(midi.settings(), kept);
    midi.pick(Direction::Output, "Synth", true);
    assert_eq!(
        midi.settings()
            .picks
            .get(&(Direction::Output, "Synth".to_owned())),
        Some(&true)
    );
}

/// A render that sends a controller back at the frame of each message that
/// it gets.
struct Echo;

impl Render for Echo {
    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let message = Midi1Message::ControlChange {
            controller: 1,
            value: 2,
        };
        let back: Vec<Event> = block
            .midi
            .iter()
            .map(|event| {
                Midi1Voice {
                    group: 0,
                    channel: 0,
                    message,
                }
                .event(event.offset)
            })
            .collect();
        sent(&back);
    }
}

/// Returns an echo of each block's MIDI, logged in `midi`'s log.
fn logged(midi: &DevMidi) -> Logged {
    logged_with(midi, false, Box::new(Echo))
}

/// Returns `inner`, logged in `midi`'s log, for a plugin that replies to
/// MIDI-CI in-band or not.
fn logged_with(midi: &DevMidi, in_band: bool, inner: Box<dyn Render>) -> Logged {
    Logged::new(inner, &midi.log, &midi.injection, in_band, 1000.0)
}

/// Returns `bytes` as SysEx7 packets on the first group.
fn sysex(bytes: &[u8]) -> Vec<Event> {
    let mut packets = Vec::new();
    SysEx7::packets(0, bytes, |words| packets.push(Event::new(0, words)));
    packets
}

/// A render that sends a MIDI-CI reply of three packets, as the engine
/// writes one, then a note.
struct Replies;

impl Render for Replies {
    fn render(&mut self, _: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let mut back = sysex(&[0x7E, 0x7F, 0x0D, 0x71, 0x02, 1, 2, 3, 4, 5, 6, 7, 8]);
        back.extend(identity_reply());
        back.push(note(5));
        sent(&back);
    }
}

/// Returns the packet of a SysEx that isn't MIDI-CI: the start of an
/// Identity Reply, a Universal Non-Real Time message of its own.
fn identity_reply() -> Vec<Event> {
    sysex(&[0x7E, 0x7F, 0x06, 0x02, 0x7D])
}

/// Plays one block of `midi` through `render`, and returns what went to the
/// devices.
fn play(render: &mut Logged, midi: &[Event]) -> Vec<Event> {
    let mut outputs: [&mut [f32]; 0] = [];
    let mut sent = Vec::new();
    render.render(
        StandaloneBlock::new(&[], &mut outputs).with_midi(64, midi),
        &mut |events| sent.extend_from_slice(events),
    );
    sent
}

#[test]
fn the_plugin_s_midi_ci_goes_to_the_tab_and_its_other_midi_to_the_devices() {
    let midi = DevMidi::none();
    let mut render = logged_with(&midi, true, Box::new(Replies));
    let sent = play(&mut render, &[]);
    let mut other = identity_reply();
    other.push(note(5));
    assert_eq!(sent, other, "the SysEx that isn't MIDI-CI and the note");
    let mut packets = 0;
    let missed = midi.injection().read(|_| packets += 1);
    assert_eq!(
        (packets, missed),
        (4, 0),
        "the tab gets the first group's SysEx"
    );

    // A plugin that doesn't reply in-band sends all of it to the devices.
    let mut render = logged_with(&midi, false, Box::new(Replies));
    assert_eq!(play(&mut render, &[]).len(), 5);
    let mut packets = 0;
    midi.injection().read(|_| packets += 1);
    assert_eq!(packets, 0);
}

/// A render that sends a MIDI Message Report of a control change, as the
/// engine writes one, then a note of the plugin's own.
struct Reports;

impl Render for Reports {
    fn render(&mut self, _: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let header = [0x7E, 0x7F, 0x0D, 0x43, 0x02, 1, 2, 3, 4, 5, 6, 7, 8];
        let mut back = sysex(&[&header[..], &[0, 0, 0x02, 0]].concat());
        back.push(Event::new(0, [0x40B0_0700, 0x8000_0000, 0, 0]));
        back.extend(sysex(&[
            0x7E, 0x7F, 0x0D, 0x44, 0x02, 1, 2, 3, 4, 5, 6, 7, 8,
        ]));
        back.push(note(5));
        sent(&back);
    }
}

#[test]
fn a_report_s_channel_messages_go_to_the_tab_and_not_to_the_devices() {
    let midi = DevMidi::none();
    let mut render = logged_with(&midi, true, Box::new(Reports));
    assert_eq!(play(&mut render, &[]), [note(5)], "the plugin's own note");
    let mut packets = Vec::new();
    midi.injection().read(|words| packets.push(words));
    assert_eq!(
        packets.len(),
        7,
        "the report's six SysEx packets and its control change"
    );
    assert_eq!(packets[3], [0x40B0_0700, 0x8000_0000, 0, 0]);
}

/// A render that sends the beginning of a report and a control change in
/// its first block, with no end, as a processor's own SysEx could, then a
/// note of the plugin's own in each later block.
struct Unended {
    blocks: usize,
}

impl Render for Unended {
    fn render(&mut self, _: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let back = if self.blocks == 0 {
            let header = [0x7E, 0x7F, 0x0D, 0x43, 0x02, 1, 2, 3, 4, 5, 6, 7, 8];
            let mut back = sysex(&[&header[..], &[0, 0, 0x02, 0]].concat());
            back.push(Event::new(0, [0x40B0_0700, 0x8000_0000, 0, 0]));
            back
        } else {
            vec![note(5)]
        };
        self.blocks += 1;
        sent(&back);
    }
}

#[test]
fn a_report_with_no_end_keeps_no_later_block_s_messages_off_the_devices() {
    let midi = DevMidi::none();
    let mut render = logged_with(&midi, true, Box::new(Unended { blocks: 0 }));
    assert_eq!(play(&mut render, &[]), [], "the report's control change");
    let later: Vec<Event> = (0..3).flat_map(|_| play(&mut render, &[])).collect();
    assert_eq!(later, [note(5); 3], "the plugin's own notes");
}

#[test]
fn the_tab_s_packets_wait_while_a_device_s_sysex_is_under_way_or_the_block_is_full() {
    let midi = DevMidi::none();
    let mut render = logged(&midi);
    let device = sysex(&[0x7D, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert_eq!(device.len(), 2);
    let tab = sysex(&[0x7E, 0x7F, 0x0D, 0x70]);
    let send = || assert!(midi.injection().send(&[tab[0].words]));
    // Nothing is open, so the tab's packet goes in ahead of the device's
    // start.
    send();
    play(&mut render, &device[..1]);
    assert!(!midi.injection().waiting());
    // The device's SysEx is under way, so the tab's packet waits, until a
    // block after the one that ends it.
    send();
    play(&mut render, &[]);
    assert!(midi.injection().waiting());
    play(&mut render, &device[1..]);
    assert!(midi.injection().waiting());
    play(&mut render, &[]);
    assert!(!midi.injection().waiting());
    // A block whose own MIDI fills it leaves no room for the tab's packet.
    send();
    play(&mut render, &vec![note(0); MAX_EVENTS]);
    assert!(midi.injection().waiting());
    play(&mut render, &[]);
    assert!(!midi.injection().waiting());
}

#[test]
fn the_midi_ci_tab_s_packets_go_in_first_at_frame_0_and_each_block_counts() {
    let mut midi = DevMidi::none();
    let mut render = logged(&midi);
    let tab = [[0x3016_7E7F, 0x0D70_0200, 0, 0], [0x3032_0102, 0, 0, 0]];
    assert!(midi.injection().send(&tab));
    assert!(midi.injection().waiting());
    let mut outputs: [&mut [f32]; 0] = [];
    let mut sent = Vec::new();
    let packets = [note(10)];
    render.render(
        StandaloneBlock::new(&[], &mut outputs).with_midi(64, &packets),
        &mut |events| sent.extend_from_slice(events),
    );
    assert!(!midi.injection().waiting(), "one block took them both");
    assert_eq!(midi.injection().blocks(), 1);
    // The echo sends one controller at the frame of each message.
    let frames: Vec<u32> = sent.iter().map(|event| event.offset).collect();
    assert_eq!(frames, [0, 0, 10]);
    let (seen, _) = midi.tick(std::time::Instant::now(), 100);
    let incoming: Vec<[u32; 4]> = seen
        .iter()
        .filter(|seen| seen.direction == Direction::Input)
        .map(|seen| seen.words)
        .collect();
    assert_eq!(
        incoming,
        [tab[0], tab[1], packets[0].words],
        "the tab's first"
    );

    // The block keeps its frames, so the echo's events stay inside it.
    assert!(sent.iter().all(|event| event.offset < 64));

    // A block with nothing from the tab plays its own MIDI as it is.
    sent.clear();
    render.render(
        StandaloneBlock::new(&[], &mut outputs).with_midi(64, &packets),
        &mut |events| sent.extend_from_slice(events),
    );
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].offset, 10);
    assert_eq!(midi.injection().blocks(), 2);
}

#[test]
fn a_message_too_long_for_the_tab_s_queue_does_not_go_in() {
    let midi = DevMidi::none();
    let long = vec![[0x3020_0000, 0, 0, 0]; INJECT_ROOM + 1];
    assert!(!midi.injection().send(&long));
    assert!(!midi.injection().waiting());
}

fn note(frame: u32) -> Event {
    let message = Midi1Message::NoteOn {
        note: 60,
        velocity: 9,
    };
    Midi1Voice {
        group: 0,
        channel: 0,
        message,
    }
    .event(frame)
}

#[test]
fn each_message_in_and_out_reaches_the_log_in_frame_order_at_its_frame_s_time() {
    let mut midi = DevMidi::none();
    let (device, system) = midi.clocks;
    let mut render = logged(&midi);
    // The block starts a second after the clocks were read.
    render.starts_at(Instant::from_nanos(device.nanos() + 1_000_000_000));
    let mut outputs: [&mut [f32]; 0] = [];
    let mut sent = Vec::new();
    let packets = [note(10), note(30)];
    render.render(
        StandaloneBlock::new(&[], &mut outputs).with_midi(64, &packets),
        &mut |events| sent.extend_from_slice(events),
    );
    assert_eq!(sent.len(), 2, "what the plugin sent goes on");
    let (seen, lines) = midi.tick(std::time::Instant::now(), 100);
    assert!(lines.is_empty(), "{lines:?}");
    let ways: Vec<(Direction, u32)> = seen.iter().map(|s| (s.direction, s.frame)).collect();
    assert_eq!(
        ways,
        [
            (Direction::Input, 10),
            (Direction::Output, 10),
            (Direction::Input, 30),
            (Direction::Output, 30)
        ],
        "each message after what went in at or before its frame"
    );
    let at = |seen: &Seen| seen.at.duration_since(system);
    assert_eq!(
        at(&seen[0]),
        Duration::from_millis(1010),
        "frame 10 at 1 kHz"
    );
    assert_eq!(
        at(&seen[3]),
        Duration::from_millis(1030),
        "frame 30 at 1 kHz"
    );
    assert_eq!(seen[0].words, note(10).words);
    assert!(
        midi.tick(std::time::Instant::now(), 100).0.is_empty(),
        "taken once"
    );
}

#[test]
fn a_log_with_no_room_counts_what_it_missed_and_says_so_once() {
    let mut midi = DevMidi::none();
    let log = midi.log.clone();
    let event = Event::new(0, [0x2090_3C40, 0, 0, 0]);
    for _ in 0..LOG_ROOM + 5 {
        log.see(Direction::Input, Instant::now(), 48_000.0, &event);
    }
    log.count_dropped(2);
    let (seen, lines) = midi.tick(std::time::Instant::now(), usize::MAX);
    assert_eq!(seen.len(), LOG_ROOM);
    assert_eq!(
        lines,
        [
            "The log skipped 5 MIDI messages so far, because MIDI came faster than the log is \
             updated",
            "2 MIDI messages were dropped so far, because the format has no event for them or the \
             block was full"
        ]
    );
    assert!(
        midi.tick(std::time::Instant::now(), usize::MAX)
            .1
            .is_empty(),
        "each count is said once"
    );
}

#[test]
fn a_tick_takes_at_most_the_messages_it_asks_for_and_leaves_the_rest() {
    let mut midi = DevMidi::none();
    for frame in 0..5 {
        midi.log
            .see(Direction::Output, Instant::now(), 48_000.0, &note(frame));
    }
    assert_eq!(midi.tick(std::time::Instant::now(), 3).0.len(), 3);
    let rest = midi.tick(std::time::Instant::now(), 3).0;
    assert_eq!(
        rest.iter().map(|seen| seen.frame).collect::<Vec<_>>(),
        [3, 4]
    );
}
