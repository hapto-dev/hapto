use std::sync::Arc;
use std::time::Duration;

use hapto_host::Event;
use hapto_host::standalone::StandaloneBlock;
use hapto_midi_devices::{Device, Direction, Instant};
use hapto_ump::{Midi1Message, Midi1Voice};

use super::{DevMidi, DeviceShown, LOG_ROOM, Logged, MidiSettings, Picks, Seen};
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
    let mut render = Logged {
        inner: Box::new(Echo),
        log: midi.log.clone(),
        rate: 1000.0,
        start: Instant::now(),
    };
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
