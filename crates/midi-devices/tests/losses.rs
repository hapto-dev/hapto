//! Tests, through the public API, that a loss in an input's ring, or a
//! packet that a block has no room for, leaves no note on and hands the
//! plugin no SysEx with a hole in it.

use hapto_midi_devices::{Instant, inputs};
use hapto_ump::{ChannelMessage, Event, EventList, SysEx7, SysExForm, SysExJoin};

fn at(millis: u64) -> Instant {
    Instant::from_nanos(millis * 1_000_000)
}

fn sysex(form: SysExForm, data: &[u8]) -> [u32; 4] {
    SysEx7::new(0, form, data).words()
}

/// A MIDI 1.0 note-on for middle C, key 60, on the first channel.
const MIDDLE_C_ON: [u32; 4] = [0x2090_3C64, 0, 0, 0];
/// The note-off for [`MIDDLE_C_ON`].
const MIDDLE_C_OFF: [u32; 4] = [0x2080_3C40, 0, 0, 0];

/// Returns a move of the mod wheel, controller 1, to `value`.
fn wheel(value: u32) -> [u32; 4] {
    [0x20B0_0100 | (value & 0x7F), 0, 0, 0]
}

/// Returns the frame of each note-on and note-off for middle C in `block`,
/// with `true` for a note-on.
fn middle_c(block: &EventList) -> Vec<(u32, bool)> {
    block
        .as_slice()
        .iter()
        .filter_map(|event: &Event| match event.channel_voice()?.message {
            ChannelMessage::NoteOn { note: 60, .. } => Some((event.offset, true)),
            ChannelMessage::NoteOff { note: 60, .. } => Some((event.offset, false)),
            _ => None,
        })
        .collect()
}

/// Returns how many SysEx messages reach a plugin whole from `blocks`, as
/// its join reads them.
fn whole_sysex<'a>(blocks: impl IntoIterator<Item = &'a [Event]>) -> usize {
    let mut join = SysExJoin::with_room(64 * 1024);
    blocks
        .into_iter()
        .flatten()
        .filter(|event| join.push(event).whole.is_some())
        .count()
}

#[test]
fn a_losss_note_off_that_finds_the_block_full_comes_at_the_next_blocks_start() {
    let (mut inputs, mut reader) = inputs(1024);
    let mut block = EventList::with_capacity(2048);
    reader.read(at(0), 480, &mut block);
    // The first keyboard holds middle C and moves its wheel until its ring
    // is full, so the note-off finds no room there. The second keyboard's
    // moves fill the rest of the block.
    assert!(inputs.push(0, at(1), MIDDLE_C_ON));
    for value in 0..1023 {
        inputs.push(0, at(1), wheel(value));
        inputs.push(1, at(1), wheel(value));
    }
    inputs.push(1, at(1), wheel(0));
    inputs.push(0, at(2), MIDDLE_C_OFF);
    block.clear();
    reader.read(at(10), 480, &mut block);
    assert_eq!(middle_c(&block), [(48, true)]);
    assert_eq!(
        (block.as_slice().len(), block.dropped()),
        (2048, 0),
        "the note-off waits for room, and nothing is dropped"
    );
    block.clear();
    reader.read(at(20), 480, &mut block);
    assert_eq!(middle_c(&block), [(0, false)], "first in the next block");
    assert_eq!(reader.dropped(), 1, "the ring's");
}

#[test]
fn a_note_off_that_the_block_has_no_room_for_ends_its_note_in_the_next() {
    let (mut inputs, mut reader) = inputs(1024);
    let mut block = EventList::with_capacity(2048);
    reader.read(at(0), 480, &mut block);
    // No ring drops anything. The key goes down on the first keyboard, two
    // others move their wheels 1,024 times each, then the key goes up, past
    // what the block holds.
    assert!(inputs.push(0, at(1), MIDDLE_C_ON));
    for value in 0..1024 {
        inputs.push(1, at(2), wheel(value));
        inputs.push(2, at(2), wheel(value));
    }
    inputs.push(0, at(3), MIDDLE_C_OFF);
    block.clear();
    reader.read(at(10), 480, &mut block);
    assert_eq!(middle_c(&block), [(48, true)]);
    assert_eq!(
        (block.as_slice().len(), block.dropped()),
        (2048, 2),
        "a move and the note-off"
    );
    block.clear();
    reader.read(at(20), 480, &mut block);
    assert_eq!(middle_c(&block), [(0, false)], "first in the next block");
    assert_eq!(reader.dropped(), 0, "no ring dropped anything");
}

#[test]
fn a_sysex_that_lost_packets_to_a_full_block_never_reaches_a_plugin_whole() {
    let (mut inputs, mut reader) = inputs(1024);
    // A SysEx's start and 1,023 more packets fill the ring, which then
    // hands them over a packet at a time, past what a block of 100 holds.
    assert!(inputs.push(0, at(1), sysex(SysExForm::Start, &[1; 6])));
    for _ in 1..1024 {
        inputs.push(0, at(1), sysex(SysExForm::Continue, &[2; 6]));
    }
    let mut first = EventList::with_capacity(100);
    reader.read(at(10), 480, &mut first);
    assert!(first.dropped() > 0, "the block is full");
    inputs.push(0, at(12), sysex(SysExForm::End, &[3]));
    let mut second = EventList::with_capacity(2048);
    reader.read(at(20), 480, &mut second);
    let whole = whole_sysex([first.as_slice(), second.as_slice()]);
    assert_eq!(whole, 0, "no SysEx reached the plugin whole");
    assert_eq!(reader.dropped(), 0, "no ring dropped anything");
}

#[test]
fn a_sysex_that_lost_packets_to_a_full_input_never_reaches_a_block_whole() {
    let (mut inputs, mut reader) = inputs(1024);
    // 1,100 packets of a SysEx arrive before a block reads any, so the ring
    // drops 76 of them, and its end comes later.
    assert!(inputs.push(0, at(1), sysex(SysExForm::Start, &[1; 6])));
    for _ in 1..1100 {
        inputs.push(0, at(1), sysex(SysExForm::Continue, &[2; 6]));
    }
    let mut join = SysExJoin::with_room(64 * 1024);
    let mut whole = 0;
    let mut block = EventList::with_capacity(2048);
    reader.read(at(10), 480, &mut block);
    for event in block.as_slice() {
        whole += usize::from(join.push(event).whole.is_some());
    }
    inputs.push(0, at(12), sysex(SysExForm::End, &[3]));
    block.clear();
    reader.read(at(20), 480, &mut block);
    for event in block.as_slice() {
        whole += usize::from(join.push(event).whole.is_some());
    }
    assert_eq!(whole, 0, "no SysEx reached the plugin whole");
    assert_eq!(reader.dropped(), 76);
}

#[test]
fn a_note_off_that_a_full_input_lost_still_ends_its_note() {
    let (mut inputs, mut reader) = inputs(4);
    let mut block = EventList::with_capacity(16);
    reader.read(at(0), 10, &mut block);
    inputs.push(0, at(1), [0x2090_3C64, 0, 0, 0]);
    // Three clocks fill the ring, so the note-off is lost.
    for millis in 2..5 {
        inputs.push(0, at(millis), [0x10F8_0000, 0, 0, 0]);
    }
    inputs.push(0, at(5), [0x2080_3C40, 0, 0, 0]);
    block.clear();
    reader.read(at(10), 10, &mut block);
    let notes: Vec<(u32, bool)> = block
        .as_slice()
        .iter()
        .filter_map(|event: &Event| match event.channel_voice()?.message {
            ChannelMessage::NoteOn { note: 60, .. } => Some((event.offset, true)),
            ChannelMessage::NoteOff { note: 60, .. } => Some((event.offset, false)),
            _ => None,
        })
        .collect();
    assert_eq!(notes, [(1, true), (9, false)], "ended at the block's end");
    assert_eq!(reader.dropped(), 1);
}

#[test]
fn a_loss_behind_a_sysex_that_waits_for_its_lost_end_is_told_in_the_block() {
    let (mut inputs, mut reader) = inputs(1024);
    let mut block = EventList::with_capacity(2048);
    reader.read(at(0), 480, &mut block);
    // The player holds middle C and moves the wheel while the audio stalls.
    // The keyboard starts a SysEx that fills the ring, so its end and the
    // note-off find no room, and then nothing more comes.
    assert!(inputs.push(0, at(1), MIDDLE_C_ON));
    for value in 0..900 {
        inputs.push(0, at(1), wheel(value));
    }
    inputs.push(0, at(2), sysex(SysExForm::Start, &[1; 6]));
    for _ in 0..122 {
        inputs.push(0, at(2), sysex(SysExForm::Continue, &[2; 6]));
    }
    inputs.push(0, at(3), sysex(SysExForm::End, &[3]));
    inputs.push(0, at(3), MIDDLE_C_OFF);
    block.clear();
    reader.read(at(10), 480, &mut block);
    assert_eq!(
        block.as_slice().len(),
        1025,
        "every packet, then the note-off"
    );
    assert_eq!(middle_c(&block), [(48, true), (479, false)]);
    let last = block.as_slice().last().and_then(Event::channel_voice);
    assert!(
        matches!(
            last.map(|voice| voice.message),
            Some(ChannelMessage::NoteOff { note: 60, .. })
        ),
        "the note-off ends the block: {last:?}"
    );
    assert_eq!(whole_sysex([block.as_slice()]), 0);
    assert_eq!(reader.dropped(), 2);
}

#[test]
fn a_sysex_that_begins_right_after_a_loss_comes_after_the_losss_note_offs() {
    let (mut inputs, mut reader) = inputs(1024);
    let mut block = EventList::with_capacity(2048);
    reader.read(at(0), 480, &mut block);
    // The note-off finds the ring full.
    assert!(inputs.push(0, at(1), MIDDLE_C_ON));
    for value in 0..10 {
        inputs.push(0, at(1), wheel(value));
    }
    for value in 0..1013 {
        inputs.push(0, at(5), wheel(value));
    }
    inputs.push(0, at(5), MIDDLE_C_OFF);
    block.clear();
    reader.read(at(2), 480, &mut block);
    assert_eq!(block.as_slice().len(), 11, "what came before the block");
    // The keyboard's next packets begin a SysEx, whose end is on its way.
    inputs.push(0, at(6), sysex(SysExForm::Start, &[1; 6]));
    for _ in 0..2 {
        inputs.push(0, at(6), sysex(SysExForm::Continue, &[2; 6]));
    }
    block.clear();
    reader.read(at(10), 480, &mut block);
    let events = block.as_slice();
    assert_eq!(events.len(), 1013 + 4);
    // The block spans 2 ms to 10 ms, so 6 ms is its frame 240.
    assert_eq!(middle_c(&block), [(240, false)]);
    let forms: Vec<_> = events[1013..]
        .iter()
        .map(|event| (event.offset, SysEx7::decode(event.words).map(|p| p.form)))
        .collect();
    assert_eq!(
        forms,
        [
            (240, None),
            (240, Some(SysExForm::Start)),
            (240, Some(SysExForm::Continue)),
            (240, Some(SysExForm::Continue)),
        ],
        "the note-off, then the SysEx as it came"
    );
    let first = block.as_slice().to_vec();
    inputs.push(0, at(12), sysex(SysExForm::End, &[3]));
    block.clear();
    reader.read(at(20), 480, &mut block);
    assert_eq!(
        whole_sysex([&first[..], block.as_slice()]),
        1,
        "its end came"
    );
}

#[test]
fn a_held_sysex_goes_as_it_is_when_a_packet_after_a_loss_comes() {
    let (mut inputs, mut reader) = inputs(1024);
    let mut block = EventList::with_capacity(2048);
    reader.read(at(0), 480, &mut block);
    assert!(inputs.push(0, at(1), MIDDLE_C_ON));
    for value in 0..1021 {
        inputs.push(0, at(1), wheel(value));
    }
    // A SysEx's start and a packet more fill the ring, so its third packet
    // is lost.
    inputs.push(0, at(5), sysex(SysExForm::Start, &[1; 6]));
    inputs.push(0, at(5), sysex(SysExForm::Continue, &[2; 6]));
    inputs.push(0, at(5), sysex(SysExForm::Continue, &[2; 6]));
    block.clear();
    reader.read(at(2), 480, &mut block);
    assert_eq!(block.as_slice().len(), 1022, "what came before the block");
    // A packet after the loss, and no end.
    inputs.push(0, at(6), sysex(SysExForm::Continue, &[2; 6]));
    block.clear();
    reader.read(at(10), 480, &mut block);
    // The block spans 2 ms to 10 ms, so 5 ms is its frame 180 and 6 ms its
    // frame 240.
    let read: Vec<_> = block
        .as_slice()
        .iter()
        .map(|event| {
            let form = SysEx7::decode(event.words).map(|packet| packet.form);
            (event.offset, form)
        })
        .collect();
    assert_eq!(
        read,
        [
            (180, Some(SysExForm::Start)),
            (180, Some(SysExForm::Continue)),
            (240, None),
        ],
        "what came of the SysEx as it is, then the loss's note-off"
    );
    assert_eq!(middle_c(&block), [(240, false)]);
}
