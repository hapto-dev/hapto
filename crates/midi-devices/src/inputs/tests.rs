//! Tests the reader with rings that the tests push to as devices would: the
//! timing of each block, the order across inputs, the slot that each run of
//! packets names, the note-offs of a close, of a loss and those that a full
//! block owed among them, the upgrade, SysEx held until whole, and the notes
//! that a close or a loss ends.

use hapto_ump::{ChannelMessage, Origin, SysExForm, SysExJoin, scale};

use super::*;

/// Returns a song select for song `tag`, a system message that the upgrade
/// passes unchanged, so a test can follow it.
fn tagged(tag: u32) -> [u32; 4] {
    [0x10F3_0000 | tag << 8, 0, 0, 0]
}

fn cc(controller: u32, value: u32) -> [u32; 4] {
    [0x20B0_0000 | controller << 8 | value, 0, 0, 0]
}

fn at(millis: u64) -> Instant {
    Instant::from_nanos(millis * 1_000_000)
}

/// Returns a reader over `MAX_INPUTS` rings of `room` packets, and their
/// producers.
fn rig(room: usize) -> (Vec<Producer>, InputsReader) {
    let (producers, consumers): (Vec<_>, Vec<_>) = (0..MAX_INPUTS).map(|_| ring(room)).unzip();
    (producers, InputsReader::new(consumers))
}

fn read(reader: &mut InputsReader, now: Instant, frames: usize) -> Vec<Event> {
    let mut out = EventList::with_capacity(32);
    reader.read(now, frames, &mut out);
    out.as_slice().to_vec()
}

/// Returns the frame and tag of each tagged message read.
fn tags(events: &[Event]) -> Vec<(u32, u32)> {
    events
        .iter()
        .map(|event| (event.offset, (event.words[0] >> 8) & 0x7F))
        .collect()
}

#[test]
fn the_time_since_the_last_block_maps_onto_this_one() {
    let (mut producers, mut reader) = rig(8);
    // With no last block to measure from, the first block places everything
    // at its first frame.
    producers[0].push(at(1), tagged(1));
    assert_eq!(tags(&read(&mut reader, at(10), 100)), [(0, 1)]);
    // The next block spans 10 ms to 20 ms, so 12.5 ms is a quarter of the
    // way in.
    producers[0].push(at(12), tagged(2));
    producers[0].push(Instant::from_nanos(12_500_000), tagged(3));
    producers[0].push(at(19), tagged(4));
    let read = tags(&read(&mut reader, at(20), 100));
    assert_eq!(read, [(20, 2), (25, 3), (90, 4)]);
}

#[test]
fn a_message_that_comes_after_the_block_starts_waits_for_the_next() {
    let (mut producers, mut reader) = rig(8);
    assert_eq!(read(&mut reader, at(10), 64), []);
    producers[0].push(at(15), tagged(1));
    producers[0].push(at(25), tagged(2));
    assert_eq!(tags(&read(&mut reader, at(20), 64)), [(32, 1)]);
    assert_eq!(tags(&read(&mut reader, at(30), 64)), [(32, 2)]);
    // A message older than the last block lands at the first frame.
    producers[0].push(at(5), tagged(3));
    assert_eq!(tags(&read(&mut reader, at(40), 64)), [(0, 3)]);
}

#[test]
fn inputs_merge_in_the_order_their_messages_came_ties_by_input() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[3].push(at(2), tagged(30));
    producers[3].push(at(6), tagged(31));
    producers[1].push(at(4), tagged(10));
    producers[0].push(at(6), tagged(0));
    let read = tags(&read(&mut reader, at(10), 10));
    assert_eq!(read, [(2, 30), (4, 10), (6, 0), (6, 31)]);
}

#[test]
fn a_block_of_no_frames_reads_nothing_and_leaves_its_messages() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[0].push(at(5), tagged(1));
    assert_eq!(read(&mut reader, at(10), 0), []);
    assert_eq!(tags(&read(&mut reader, at(20), 10)), [(2, 1)]);
}

#[test]
fn a_message_past_the_lists_room_is_counted_there() {
    let (mut producers, mut reader) = rig(8);
    for tag in 0..5 {
        producers[0].push(at(1), tagged(tag));
    }
    let mut out = EventList::with_capacity(3);
    reader.read(at(10), 16, &mut out);
    assert_eq!((out.as_slice().len(), out.dropped()), (3, 2));
}

#[test]
fn every_input_arrives_on_group_1_upgraded_to_midi_2() {
    let (mut producers, mut reader) = rig(8);
    producers[5].push(at(1), cc(7, 127));
    let events = read(&mut reader, at(10), 10);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].origin, Origin::Midi1);
    let voice = events[0].channel_voice().expect("MIDI 2.0");
    let full = ChannelMessage::ControlChange {
        controller: 7,
        value: u32::MAX,
    };
    assert_eq!((voice.group, voice.message), (0, full));
}

#[test]
fn each_input_keeps_its_own_parameter_numbers() {
    let (mut producers, mut reader) = rig(8);
    // One device selects NRPN 300, and another sends a data entry, which has
    // no address on its own input, so it is a controller of its own there.
    producers[0].push(at(1), cc(99, 2));
    producers[0].push(at(1), cc(98, 44));
    producers[1].push(at(2), cc(6, 64));
    producers[0].push(at(3), cc(6, 10));
    let events = read(&mut reader, at(10), 10);
    let messages: Vec<_> = events
        .iter()
        .filter_map(|event| event.channel_voice().map(|voice| voice.message))
        .collect();
    let alone = ChannelMessage::ControlChange {
        controller: 6,
        value: scale::up_7_to_32(64),
    };
    let entry = ChannelMessage::AssignableController {
        bank: 2,
        index: 44,
        value: scale::up_14_to_32(10 << 7),
    };
    assert_eq!(
        messages,
        [alone, entry],
        "the second input's has no address"
    );
}

#[test]
fn a_new_device_on_an_input_starts_its_translation_over() {
    let (mut producers, mut reader) = rig(8);
    // One device selects an NRPN, and before a block reads it, another
    // device takes the input and sends only a data entry. No address of its
    // own selects anything, so it is a controller of its own.
    producers[0].push(at(1), cc(99, 2));
    producers[0].push(at(1), cc(98, 44));
    producers[0].renew();
    producers[0].push(at(2), cc(6, 10));
    let messages: Vec<_> = read(&mut reader, at(10), 10)
        .iter()
        .filter_map(|event| event.channel_voice().map(|voice| voice.message))
        .collect();
    let alone = ChannelMessage::ControlChange {
        controller: 6,
        value: scale::up_7_to_32(10),
    };
    assert_eq!(messages, [alone], "not the old device's NRPN");
}

/// Returns a 7-bit SysEx packet of `form` with `count` bytes of `tag`,
/// masked to 7 bits.
fn sysex(form: SysExForm, count: usize, tag: u32) -> [u32; 4] {
    SysEx7::new(0, form, &[(tag & 0x7F) as u8; 6][..count]).words()
}

#[test]
fn a_sysex_waits_until_whole_while_other_inputs_go_on() {
    let (mut producers, mut reader) = rig(16);
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    producers[0].push(at(2), sysex(SysExForm::Continue, 6, 2));
    producers[1].push(at(3), tagged(9));
    let first = read(&mut reader, at(10), 10);
    assert_eq!(tags(&first), [(3, 9)], "the other input's message goes on");
    producers[0].push(at(14), sysex(SysExForm::End, 2, 3));
    producers[1].push(at(16), tagged(8));
    let second = read(&mut reader, at(20), 10);
    // The whole SysEx at the frame that its end came, then the rest in order.
    let statuses: Vec<_> = second
        .iter()
        .map(|event| (event.offset, sysex_form(event.words)))
        .collect();
    assert_eq!(
        statuses,
        [
            (4, Some(SysExForm::Start)),
            (4, Some(SysExForm::Continue)),
            (4, Some(SysExForm::End)),
            (6, None)
        ]
    );
}

#[test]
fn a_real_time_message_inside_a_sysex_goes_with_it() {
    let (mut producers, mut reader) = rig(16);
    let clock = [0x10F8_0000, 0, 0, 0];
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    producers[0].push(at(2), clock);
    producers[0].push(at(3), sysex(SysExForm::End, 1, 2));
    let words: Vec<u32> = read(&mut reader, at(10), 10)
        .iter()
        .map(|event| event.words[0])
        .collect();
    assert_eq!(
        words,
        [
            sysex(SysExForm::Start, 6, 1)[0],
            clock[0],
            sysex(SysExForm::End, 1, 2)[0]
        ]
    );
}

#[test]
fn utility_and_stream_messages_inside_a_sysex_go_with_it() {
    let (mut producers, mut reader) = rig(16);
    // A jitter-reduction timestamp and an endpoint discovery message, which
    // have no group.
    let stamp = [0x0020_1234, 0, 0, 0];
    let discovery = [0xF000_0101, 0x0000_001F, 0, 0];
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    producers[0].push(at(2), stamp);
    producers[0].push(at(3), discovery);
    producers[0].push(at(4), sysex(SysExForm::End, 1, 2));
    // The SysEx waits for its end and goes out whole at the end's frame,
    // the two messages inside it included.
    let read: Vec<(u32, u32)> = read(&mut reader, at(10), 10)
        .iter()
        .map(|event| (event.offset, event.words[0]))
        .collect();
    assert_eq!(
        read,
        [
            (4, sysex(SysExForm::Start, 6, 1)[0]),
            (4, stamp[0]),
            (4, discovery[0]),
            (4, sysex(SysExForm::End, 1, 2)[0])
        ]
    );
}

#[test]
fn a_sysex_longer_than_the_room_goes_out_as_it_comes() {
    // Room for 4 packets, all filled by the unfinished SysEx.
    let (mut producers, mut reader) = rig(4);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    for tag in 2..5 {
        producers[0].push(at(u64::from(tag)), sysex(SysExForm::Continue, 6, tag));
    }
    assert_eq!(read(&mut reader, at(10), 10).len(), 4);
}

#[test]
fn a_held_sysex_goes_out_while_a_devices_next_buffer_still_fits() {
    // With room for 512, a held SysEx goes out as it comes once more than 340
    // are held, which leaves less room than `BURST`.
    let held = |count: u32| {
        let (mut producers, mut reader) = rig(512);
        producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
        for tag in 2..=count {
            producers[0].push(at(2), sysex(SysExForm::Continue, 6, tag));
        }
        let mut out = EventList::with_capacity(512);
        reader.read(at(10), 10, &mut out);
        out.as_slice().len()
    };
    assert_eq!(held(300), 0, "room for a burst: it waits for its end");
    assert_eq!(
        held(360),
        360,
        "a burst might not fit: it goes out as it came"
    );
}

#[test]
fn a_sysex_the_device_dropped_part_way_goes_as_it_is() {
    let (mut producers, mut reader) = rig(8);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    producers[0].push(at(2), tagged(5));
    let statuses: Vec<_> = read(&mut reader, at(10), 10)
        .iter()
        .map(|event| sysex_form(event.words))
        .collect();
    assert_eq!(statuses, [Some(SysExForm::Start), None]);
}

/// Returns a MIDI 1.0 note-on for `note` at velocity 100.
fn on(note: u32) -> [u32; 4] {
    [0x2090_0064 | note << 8, 0, 0, 0]
}

/// Returns a MIDI 1.0 note-off for `note`.
fn off(note: u32) -> [u32; 4] {
    [0x2080_0040 | note << 8, 0, 0, 0]
}

/// Returns each channel voice message's frame and the note it turns on or
/// off, or its controller and whether its value is above 0.
fn voices(events: &[Event]) -> Vec<(u32, &'static str, u8)> {
    events
        .iter()
        .filter_map(|event| {
            let (kind, number) = match event.channel_voice()?.message {
                ChannelMessage::NoteOn { note, .. } => ("on", note),
                ChannelMessage::NoteOff { note, .. } => ("off", note),
                ChannelMessage::ControlChange { controller, value } if value > 0 => {
                    ("down", controller)
                }
                ChannelMessage::ControlChange { controller, .. } => ("up", controller),
                _ => return None,
            };
            Some((event.offset, kind, number))
        })
        .collect()
}

#[test]
fn a_device_that_closes_ends_its_notes_and_pedals_at_the_closes_frame() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), on(60));
    producers[0].push(at(2), cc(64, 127));
    producers[0].push(at(3), cc(66, 127));
    producers[0].push(at(4), on(62));
    producers[0].push(at(4), off(62));
    producers[0].close(at(6));
    let read = voices(&read(&mut reader, at(10), 10));
    assert_eq!(
        read,
        [
            (1, "on", 60),
            (2, "down", 64),
            (3, "down", 66),
            (4, "on", 62),
            (4, "off", 62),
            // The device's close: its note, then the sostenuto and the
            // damper lifted.
            (6, "off", 60),
            (6, "up", 66),
            (6, "up", 64),
        ]
    );
}

#[test]
fn a_midi_2_devices_note_on_a_later_group_ends_on_its_group() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    // A MIDI 2.0 note-on on group 5.
    producers[0].push(at(1), [0x4490_3C00, 0xFFFF_0000, 0, 0]);
    producers[0].close(at(6));
    let read = read(&mut reader, at(10), 10);
    assert_eq!(voices(&read), [(1, "on", 60), (6, "off", 60)]);
    let groups: Vec<u8> = read.iter().map(Event::group).collect();
    assert_eq!(groups, [4, 4], "the note and its ending, both on group 5");
}

#[test]
fn a_close_that_finds_the_block_full_ends_its_notes_at_the_next_blocks_start() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), on(60));
    producers[0].push(at(2), on(62));
    producers[0].push(at(3), on(64));
    producers[0].push(at(4), cc(64, 127));
    producers[0].push(at(5), cc(66, 127));
    producers[0].close(at(6));
    producers[1].push(at(7), tagged(1));
    // The five messages fill the block, so the close's offs wait.
    let mut out = EventList::with_capacity(5);
    reader.read(at(10), 10, &mut out);
    let first = voices(out.as_slice());
    assert_eq!(
        first,
        [
            (1, "on", 60),
            (2, "on", 62),
            (3, "on", 64),
            (4, "down", 64),
            (5, "down", 66)
        ]
    );
    assert_eq!(out.dropped(), 1, "the other input's message");
    // The next block has room for two of the five, at its first frame, and
    // the one after for the rest. Each off is one event, so each list holds
    // its share exactly.
    let mut out = EventList::with_capacity(2);
    producers[1].push(at(12), tagged(2));
    reader.read(at(20), 10, &mut out);
    assert_eq!(voices(out.as_slice()), [(0, "off", 60), (0, "off", 62)]);
    assert_eq!(out.dropped(), 1, "the other input's message");
    let mut out = EventList::with_capacity(3);
    reader.read(at(30), 10, &mut out);
    assert_eq!(
        voices(out.as_slice()),
        [(0, "off", 64), (0, "up", 66), (0, "up", 64)]
    );
    assert_eq!(out.dropped(), 0);
    let mut out = EventList::with_capacity(4);
    reader.read(at(40), 10, &mut out);
    assert_eq!(voices(out.as_slice()), [], "nothing more");
}

#[test]
fn a_loss_in_an_inputs_ring_ends_its_notes_before_the_next_packet() {
    let (mut producers, mut reader) = rig(2);
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), on(60));
    producers[0].push(at(15), on(61));
    // The ring is full, so 60's note-off is lost.
    producers[0].push(at(16), off(60));
    assert_eq!(voices(&read(&mut reader, at(10), 10)), [(1, "on", 60)]);
    producers[0].push(at(16), off(61));
    let read = voices(&read(&mut reader, at(20), 10));
    assert_eq!(
        read,
        [
            (5, "on", 61),
            // The loss ends both notes before the packet after it.
            (6, "off", 60),
            (6, "off", 61),
            (6, "off", 61),
        ]
    );
}

#[test]
fn a_loss_that_nothing_came_after_ends_its_notes_at_the_blocks_last_frame() {
    let (mut producers, mut reader) = rig(2);
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), on(60));
    producers[0].push(at(2), on(61));
    producers[0].push(at(3), off(60));
    producers[0].push(at(4), off(61));
    let read = voices(&read(&mut reader, at(10), 10));
    assert_eq!(
        read,
        [(1, "on", 60), (2, "on", 61), (9, "off", 60), (9, "off", 61)]
    );
    assert_eq!(reader.dropped(), 2);
}

#[test]
fn a_new_device_ends_the_notes_of_one_whose_close_found_no_room() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[0].push(at(1), on(60));
    producers[0].renew();
    producers[0].push(at(3), on(64));
    let read = voices(&read(&mut reader, at(10), 10));
    assert_eq!(read, [(1, "on", 60), (3, "off", 60), (3, "on", 64)]);
}

#[test]
fn the_rest_of_a_sysex_that_a_loss_broke_never_reaches_a_block() {
    // Room for 4 packets, the SysEx's start and three more, so the packet
    // after them is lost.
    let (mut producers, mut reader) = rig(4);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    for tag in 2..5 {
        producers[0].push(at(u64::from(tag)), sysex(SysExForm::Continue, 6, tag));
    }
    producers[0].push(at(5), sysex(SysExForm::Continue, 6, 5));
    let first = read(&mut reader, at(10), 10);
    producers[0].push(at(12), sysex(SysExForm::Continue, 6, 6));
    producers[0].push(at(13), sysex(SysExForm::End, 1, 7));
    let second = read(&mut reader, at(20), 10);
    assert!(second.is_empty(), "{second:?}");
    let mut join = SysExJoin::with_room(1024);
    for event in first.iter().chain(&second) {
        assert!(join.push(event).whole.is_none(), "never whole");
    }
}

/// Returns `words`, a packet of the first group, on group `group` instead.
fn on_group(words: [u32; 4], group: u32) -> [u32; 4] {
    [words[0] | group << 24, words[1], words[2], words[3]]
}

#[test]
fn the_rest_of_a_sysex_whose_start_was_lost_never_joins_one_that_a_loss_broke() {
    let clock = [0x10F8_0000, 0, 0, 0];
    let (mut producers, mut reader) = rig(4);
    let mut all = Vec::new();
    // The first SysEx loses its fifth packet, and its end is dropped.
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    for tag in 2..6 {
        producers[0].push(at(2), sysex(SysExForm::Continue, 6, tag));
    }
    all.extend(read(&mut reader, at(10), 10));
    producers[0].push(at(11), sysex(SysExForm::End, 1, 6));
    all.extend(read(&mut reader, at(20), 10));
    // Four clocks fill the ring, so the second one loses its start.
    for _ in 0..4 {
        producers[0].push(at(21), clock);
    }
    producers[0].push(at(22), sysex(SysExForm::Start, 6, 7));
    all.extend(read(&mut reader, at(30), 10));
    assert_eq!(all.len(), 8, "four packets of the first, and the clocks");
    producers[0].push(at(31), sysex(SysExForm::Continue, 6, 8));
    producers[0].push(at(32), sysex(SysExForm::End, 1, 9));
    all.extend(read(&mut reader, at(40), 10));
    let mut join = SysExJoin::with_room(1024);
    assert!(all.iter().all(|event| join.push(event).whole.is_none()));
    // The next one comes whole.
    producers[0].push(at(41), sysex(SysExForm::Start, 6, 10));
    producers[0].push(at(42), sysex(SysExForm::End, 1, 10));
    let next = read(&mut reader, at(50), 10);
    let wholes = next.iter().filter(|event| join.push(event).whole.is_some());
    assert_eq!(wholes.count(), 1);
}

#[test]
fn a_dump_that_a_reopened_input_joins_part_way_never_comes_whole() {
    let (mut producers, mut reader) = rig(16);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    producers[0].push(at(2), sysex(SysExForm::Continue, 6, 2));
    producers[0].close(at(3));
    let first = read(&mut reader, at(10), 10);
    assert_eq!(first.len(), 2);
    // The device goes on with the same dump.
    producers[0].renew();
    producers[0].push(at(11), sysex(SysExForm::Continue, 6, 4));
    producers[0].push(at(12), sysex(SysExForm::End, 1, 5));
    assert_eq!(read(&mut reader, at(20), 10), []);
}

#[test]
fn a_sysex_that_goes_out_as_it_comes_keeps_to_its_own_group() {
    let (mut producers, mut reader) = rig(16);
    read(&mut reader, at(0), 10);
    let mut frames = |packets: &[[u32; 4]], start: u64| {
        for (after, &words) in (1..).zip(packets) {
            producers[0].push(at(start + after), words);
        }
        let events = read(&mut reader, at(start + 10), 10);
        let frames: Vec<_> = events.iter().map(|event| event.offset).collect();
        frames
    };
    let [start, end] = [sysex(SysExForm::Start, 6, 1), sysex(SysExForm::End, 1, 2)];
    let whole = sysex(SysExForm::Complete, 2, 3);
    // The other group's end neither ends this one's SysEx nor takes it along.
    let mixed = [on_group(start, 1), start, on_group(end, 1), end];
    assert_eq!(frames(&mixed, 0), [1, 2, 3, 4]);
    // Another group's note doesn't end it either.
    assert_eq!(frames(&[start, on_group(on(60), 1), end], 10), [1, 2, 3]);
    // Another SysEx on its own group does.
    assert_eq!(frames(&[start, start, end], 20), [1, 3, 3]);
    assert_eq!(frames(&[start, whole, end], 30), [1, 2]);
    // So does any other message, and the rest never comes.
    assert_eq!(frames(&[start, on(60), end], 40), [1, 2]);
}

#[test]
fn a_sysex_that_its_device_closed_on_goes_as_it_is_and_never_whole() {
    let (mut producers, mut reader) = rig(16);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    producers[0].push(at(2), sysex(SysExForm::Continue, 6, 2));
    producers[0].close(at(3));
    let first = read(&mut reader, at(10), 10);
    let forms: Vec<_> = first.iter().map(|event| sysex_form(event.words)).collect();
    assert_eq!(
        forms,
        [Some(SysExForm::Start), Some(SysExForm::Continue)],
        "what came, as it is, with no end"
    );
    // The next device's SysEx is whole, and cuts the last one short.
    producers[0].renew();
    producers[0].push(at(12), sysex(SysExForm::Complete, 2, 9));
    let second = read(&mut reader, at(20), 10);
    let mut join = SysExJoin::with_room(1024);
    let whole: Vec<Vec<u8>> = first
        .iter()
        .chain(&second)
        .filter_map(|event| {
            join.push(event)
                .whole
                .map(|message| message.data().to_vec())
        })
        .collect();
    assert_eq!(whole, [vec![9, 9]]);
}

#[test]
fn a_filling_ring_sends_a_held_sysex_on_even_while_its_newest_packet_waits() {
    let (mut producers, mut reader) = rig(512);
    producers[0].push(at(1), sysex(SysExForm::Start, 6, 1));
    for tag in 2..=359 {
        producers[0].push(at(2), sysex(SysExForm::Continue, 6, tag));
    }
    // Newer than the block, so it waits, but the ring is filling.
    producers[0].push(at(15), sysex(SysExForm::Continue, 6, 0));
    let mut out = EventList::with_capacity(512);
    reader.read(at(10), 10, &mut out);
    assert_eq!(
        out.as_slice().len(),
        359,
        "all that is older than the block"
    );
}

#[test]
fn an_output_is_refused_before_any_input_is_taken() {
    let (mut inputs, _reader) = inputs(8);
    let id = DeviceId::new(Direction::Output, "Synth", 0);
    let synth = Device::new(id, "Synth".into(), Direction::Output);
    assert_eq!(inputs.open(&synth), Err(OpenError::NotAnInput));
    assert_eq!(inputs.devices().count(), 0);
}

#[test]
fn a_device_not_in_the_list_is_gone_and_leaves_its_input_free() {
    let (mut inputs, _reader) = inputs(8);
    let id = DeviceId::new(Direction::Input, "no such device", 0);
    let keys = Device::new(id, "Keys".into(), Direction::Input);
    let refused = inputs.open(&keys);
    assert!(
        matches!(refused, Err(OpenError::Gone | OpenError::NoBackend)),
        "{refused:?}"
    );
    let free = (0..MAX_INPUTS).all(|input| inputs.push(input, at(0), [0x10F8_0000, 0, 0, 0]));
    assert!(free, "every input free");
}

/// Reads a block as [`read`] does, and returns the slot and length of each
/// run that it passed on, with the events.
fn read_runs(
    reader: &mut InputsReader,
    now: Instant,
    frames: usize,
) -> (Vec<Event>, Vec<(usize, usize)>) {
    let mut out = EventList::with_capacity(32);
    let mut runs = Vec::new();
    reader.read_with_slots(now, frames, &mut out, |slot, count| {
        runs.push((slot.index(), count));
    });
    (out.as_slice().to_vec(), runs)
}

#[test]
fn each_run_of_packets_names_the_slot_of_the_input_that_it_came_from() {
    let (mut producers, mut reader) = rig(16);
    read(&mut reader, at(0), 10);
    producers[3].push(at(2), tagged(30));
    producers[1].push(at(4), tagged(10));
    // A SysEx in three packets, which comes whole as one run.
    producers[5].push(at(5), sysex(SysExForm::Start, 6, 1));
    producers[5].push(at(5), sysex(SysExForm::Continue, 6, 2));
    producers[5].push(at(6), sysex(SysExForm::End, 2, 3));
    producers[3].push(at(7), tagged(31));
    let (events, runs) = read_runs(&mut reader, at(10), 10);
    assert_eq!(runs, [(3, 1), (1, 1), (5, 3), (3, 1)]);
    assert_eq!(events.len(), 6, "every packet in a run");
}

#[test]
fn the_notes_that_a_close_ends_belong_to_the_closed_devices_slot() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[2].push(at(1), on(60));
    producers[2].push(at(2), cc(64, 127));
    producers[2].close(at(6));
    producers[0].push(at(8), tagged(1));
    let (events, runs) = read_runs(&mut reader, at(10), 10);
    // The note, the pedal, then the close's note-off and the pedal's lift
    // as one run, then the other input's message.
    assert_eq!(runs, [(2, 1), (2, 1), (2, 2), (0, 1)]);
    assert_eq!(
        voices(&events),
        [
            (1, "on", 60),
            (2, "down", 64),
            (6, "off", 60),
            (6, "up", 64)
        ]
    );
}

#[test]
fn a_device_that_isn_t_open_has_no_slot_and_an_empty_slot_has_no_device() {
    let (inputs, _reader) = inputs(8);
    let keys = DeviceId::new(Direction::Input, "Keys", 0);
    assert_eq!(inputs.slot(&keys), None);
    let first = InputSlot::new(0).expect("a slot");
    assert_eq!(inputs.device(first), None);
    assert_eq!(InputSlot::new(MAX_INPUTS), None, "past the last slot");
}

#[test]
fn the_note_offs_that_a_full_block_owed_belong_to_their_inputs_slot() {
    let (mut producers, mut reader) = rig(8);
    read(&mut reader, at(0), 10);
    producers[4].push(at(1), on(60));
    producers[4].push(at(2), on(62));
    producers[4].close(at(3));
    // The two notes fill the block, so the close's offs wait.
    let mut out = EventList::with_capacity(2);
    reader.read(at(10), 10, &mut out);
    let (events, runs) = read_runs(&mut reader, at(20), 10);
    assert_eq!(voices(&events), [(0, "off", 60), (0, "off", 62)]);
    assert_eq!(runs, [(4, 2)]);
}

#[test]
fn the_note_offs_of_a_loss_at_the_blocks_end_belong_to_their_inputs_slot() {
    // A ring of two, so the note-offs are lost and nothing comes after.
    let (mut producers, mut reader) = rig(2);
    read(&mut reader, at(0), 10);
    producers[6].push(at(1), on(60));
    producers[6].push(at(2), on(61));
    producers[6].push(at(3), off(60));
    producers[6].push(at(4), off(61));
    let (events, runs) = read_runs(&mut reader, at(10), 10);
    assert_eq!(
        voices(&events),
        [(1, "on", 60), (2, "on", 61), (9, "off", 60), (9, "off", 61)]
    );
    assert_eq!(runs, [(6, 1), (6, 1), (6, 2)]);
}
