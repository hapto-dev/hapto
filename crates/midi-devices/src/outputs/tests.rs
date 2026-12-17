//! Tests, with no device, what the app's MIDI writer hands each output that
//! is read, or the one output in a slot, when each event is due, and what is
//! dropped.

use std::time::Duration;

use hapto_ump::Event;

use super::*;

const START: Instant = Instant::from_nanos(1_000_000_000);

fn later(duration: Duration) -> Instant {
    START.after(duration)
}

fn first_words(taken: &[(Instant, [u32; 4])]) -> Vec<(Instant, u32)> {
    taken.iter().map(|&(at, words)| (at, words[0])).collect()
}

#[test]
fn a_block_goes_to_each_open_output_each_event_due_at_its_frame() {
    let (mut outputs, mut writer) = outputs(16);
    // Output 0 is read as an open device reads it, but output 1 is not.
    assert_eq!(outputs.take(0), Some(Vec::new()));
    let sent = [
        Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0]),
        Event::new(480, [0x40B0_0700, u32::MAX, 0, 0]),
    ];
    writer.write(START, 48_000.0, &sent);
    let taken = outputs.take(0).expect("no device there");
    assert_eq!(
        first_words(&taken),
        [
            (START, 0x4090_3C00),
            (later(Duration::from_millis(10)), 0x40B0_0700)
        ],
        "480 frames at 48 kHz are 10 ms"
    );
    assert_eq!(outputs.take(1), Some(Vec::new()), "nothing for no device");
    assert_eq!((writer.dropped(), writer.untranslated()), (0, 0));
}

#[test]
fn a_message_of_several_midi_1_messages_waits_as_one_event() {
    let (mut outputs, mut writer) = outputs(16);
    outputs.take(0);
    // A pitch bend range, which MIDI 1.0 sends as four controllers, so an
    // output can never take it from its middle.
    let range = [
        0x4020_0000,
        hapto_ump::scale::extend_14_to_32(12 << 7),
        0,
        0,
    ];
    writer.write(START, 48_000.0, &[Event::new(0, range)]);
    let taken = outputs.take(0).expect("no device there");
    assert_eq!(taken, [(START, range)]);
}

#[test]
fn two_blocks_of_the_most_midi_a_block_sends_fit_while_the_first_waits() {
    let (mut outputs, mut writer) = outputs(2 * 2048);
    outputs.take(0);
    // 300 registered controllers and a note-off, then a full block of notes,
    // all due later than now.
    let mut first: Vec<Event> = (0..300_u32)
        .map(|n| Event::new(n, [0x4020_0000 | (n % 128), 0x8000_0000, 0, 0]))
        .collect();
    first.push(Event::new(400, [0x4080_3C00, 0, 0, 0]));
    let second: Vec<Event> = (0..2048_u32)
        .map(|n| Event::new(n % 512, [0x4090_0000 | (n % 128) << 8, 0x8000_0000, 0, 0]))
        .collect();
    writer.write(START, 48_000.0, &first);
    writer.write(later(Duration::from_millis(11)), 48_000.0, &second);
    let taken = outputs.take(0).expect("no device there");
    assert_eq!(taken.len(), 301 + 2048);
    assert_eq!(taken[300].1[0], 0x4080_3C00, "the note-off waits, whole");
    assert_eq!(writer.dropped(), 0);
}

#[test]
fn past_an_outputs_room_an_event_is_dropped_and_counted() {
    let (mut outputs, mut writer) = outputs(4);
    outputs.take(0);
    let notes: Vec<Event> = (0..6)
        .map(|key| Event::new(0, [0x4090_0000 | key << 8, 0xFFFF_0000, 0, 0]))
        .collect();
    writer.write(START, 48_000.0, &notes);
    assert_eq!(outputs.take(0).map(|taken| taken.len()), Some(4));
    assert_eq!(writer.dropped(), 2);
}

#[test]
fn a_block_that_no_output_reads_is_not_queued() {
    let (mut outputs, mut writer) = outputs(4);
    writer.write(START, 48_000.0, &[Event::new(0, [0x10F8_0000, 0, 0, 0])]);
    assert_eq!(outputs.take(0), Some(Vec::new()));
    assert_eq!(writer.dropped(), 0);
}

#[test]
fn an_input_is_not_an_output() {
    let (mut outputs, _writer) = outputs(4);
    let keyboard = Device::for_tests("Keys", Direction::Input);
    assert_eq!(outputs.open(&keyboard), Err(OpenError::NotAnOutput));
    assert_eq!(outputs.devices().count(), 0);
}

#[test]
fn a_block_written_to_one_slot_reaches_that_output_alone() {
    let (mut outputs, mut writer) = outputs(16);
    // Outputs 0 and 1 are read as open devices read them, but 2 is not.
    outputs.take(0);
    outputs.take(1);
    let note = [Event::new(480, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
    let second = OutputSlot::new(1).expect("a slot");
    writer.write_to(second, START, 48_000.0, &note);
    assert_eq!(outputs.take(0), Some(Vec::new()), "not the first output");
    let taken = outputs.take(1).expect("no device there");
    assert_eq!(
        first_words(&taken),
        [(later(Duration::from_millis(10)), 0x4090_3C00)],
        "the second, due at its frame"
    );
    // A slot that no device reads takes nothing.
    let third = OutputSlot::new(2).expect("a slot");
    writer.write_to(third, START, 48_000.0, &note);
    assert_eq!(outputs.take(2), Some(Vec::new()));
    assert_eq!(writer.dropped(), 0);
}

#[test]
fn a_device_that_isn_t_open_has_no_slot_and_an_empty_slot_has_no_device() {
    let (outputs, _writer) = outputs(4);
    let synth = Device::for_tests("Synth", Direction::Output);
    assert_eq!(outputs.slot(synth.id()), None);
    let first = OutputSlot::new(0).expect("a slot");
    assert_eq!(outputs.device(first), None);
    assert_eq!(OutputSlot::new(MAX_OUTPUTS), None, "past the last slot");
}
