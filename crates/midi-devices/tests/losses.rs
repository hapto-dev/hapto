//! Tests, through the public API, that a loss in an input's ring leaves no
//! note on and hands the plugin no SysEx with a hole in it.

use hapto_midi_devices::{Instant, inputs};
use hapto_ump::{ChannelMessage, Event, EventList, SysEx7, SysExForm, SysExJoin};

fn at(millis: u64) -> Instant {
    Instant::from_nanos(millis * 1_000_000)
}

fn sysex(form: SysExForm, data: &[u8]) -> [u32; 4] {
    SysEx7::new(0, form, data).words()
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
