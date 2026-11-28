//! Tests that these neither allocate nor free:
//! - Decoding every kind of message, notes and their ids, a note's own
//!   messages and a SysEx joined across packets.
//! - Reading a block's list whole and in parts.
//! - Sending.
//! - A list and decoder run past each of their rooms.

hapto_testkit::install_alloc_gate!();

use hapto_midi::{Decoder, Key, Message, MidiList, MidiOut, NoteOn};
use hapto_testkit::alloc::assert_no_allocations;
use hapto_ump::{Event, EventList};

#[test]
fn decoding_every_kind_of_packet_does_not_allocate() {
    let packets: Vec<Event> = [
        [0x4090_3C00, 0xFFFF_0000],
        [0x4090_3C03, 0xFFFF_8A00],
        [0x40A0_3C00, 0x8000_0000],
        [0x4000_3C4A, 0x8000_0000],
        [0x4060_3C00, 0x8000_0000],
        [0x40F0_3C03, 0],
        [0x40B0_0700, u32::MAX],
        [0x40C0_0001, 0x0500_0102],
        [0x40D0_0000, 0x1234_5678],
        [0x40E0_0000, 0x8000_0000],
        [0x4020_0000, 0x1800_0000],
        [0x4030_0205, 1],
        [0x3016_0102, 0x0304_0506],
        [0x10F8_0000, 0],
        [0x3032_0708, 0],
        [0x4080_3C00, 0x8000_0000],
    ]
    .into_iter()
    .map(|[first, second]| Event::new(0, [first, second, 0, 0]))
    .collect();
    let mut decoder = Decoder::new();
    let seen = assert_no_allocations("packets decoded", || {
        let mut seen = 0;
        for _ in 0..4 {
            for packet in &packets {
                for message in decoder.decode(packet) {
                    if let Message::SysEx { data, .. } = message {
                        seen += data.len();
                    }
                    seen += 1;
                }
            }
        }
        seen
    });
    // Per round, twelve packets give one message each, the note-off two for
    // its key's two notes, and the whole SysEx one plus its eight bytes. The
    // SysEx's first packet and the clock give none.
    assert_eq!(seen, 4 * (12 + 2 + 1 + 8));
}

#[test]
fn reading_a_block_and_sending_does_not_allocate() {
    let mut packets = EventList::with_capacity(16);
    for (offset, words) in [
        (0, [0x4090_3C00, 0xFFFF_0000]),
        (3, [0x40B0_0700, u32::MAX]),
        (5, [0x3016_0102, 0x0304_0506]),
        (6, [0x3032_0708, 0]),
        (9, [0x4080_3C00, 0x8000_0000]),
    ] {
        packets.push(Event::new(offset, [words[0], words[1], 0, 0]));
    }
    let mut list = MidiList::new();
    let mut sent = EventList::with_capacity(64);
    let seen = assert_no_allocations("a block read and sent", || {
        let mut seen = 0;
        for _ in 0..4 {
            sent.clear();
            list.read(&packets, 16);
            let midi = list.midi();
            for part in [midi, midi.between(0, 8), midi.between(8, 16)] {
                let mut out = MidiOut::new(&mut sent);
                for (frame, message) in part {
                    out.send(frame, message);
                    seen += 1;
                }
                out.extend(part.packets());
                out.thru(part);
            }
            MidiOut::new(&mut sent).send(0, NoteOn::new(Key::C4, 1.0));
        }
        seen
    });
    // The block's four messages, read whole and then in its two halves.
    assert_eq!(seen, 4 * 8);
}

#[test]
fn a_small_list_and_decoder_run_past_every_room_without_allocating() {
    // Room a block for six messages and six packets, and for 16 bytes of
    // SysEx; four notes held, and a SysEx joined up to 8 bytes.
    let mut list = MidiList::with_room(6, 16, Decoder::with_room(4, 8));
    let block = |packets: &[(u32, [u32; 2])]| {
        let mut list = EventList::with_capacity(16);
        for &(offset, [first, second]) in packets {
            list.push(Event::new(offset, [first, second, 0, 0]));
        }
        list
    };
    let on = |offset, key: u32| (offset, [0x4090_0000 | key << 8, 0xFFFF_0000]);
    let off = |offset, key: u32| (offset, [0x4080_0000 | key << 8, 0x8000_0000]);
    let clock = |offset| (offset, [0x10F8_0000, 0]);
    // A SysEx's 6-byte start, its 2- or 3-byte end, and a whole one of 6.
    let start = |offset| (offset, [0x3016_0102, 0x0304_0506]);
    let end = |offset, length: u32| (offset, [0x3030_0708 | length << 16, 0x0900_0000]);
    let whole = |offset| (offset, [0x3006_0102, 0x0304_0506]);
    let blocks = [
        // Six notes, past the four held.
        block(&(0..6).map(|key| on(key, 60 + key)).collect::<Vec<_>>()),
        // Eight clocks, past the packets' room.
        block(&(0..8).map(clock).collect::<Vec<_>>()),
        // Five notes on one key and the note-off that ends the four held,
        // past the messages' room.
        block(&[
            on(0, 70),
            on(1, 70),
            on(2, 70),
            on(3, 70),
            on(4, 70),
            off(5, 70),
        ]),
        // A SysEx of 8 bytes, which the join holds, then one of 9.
        block(&[start(0), end(1, 2), start(2), end(3, 3)]),
        // Three of 6 bytes, past the block's 16.
        block(&[whole(0), whole(1), whole(2)]),
        // One begun at the block's end and ended in the next.
        block(&[start(15)]),
        block(&[end(0, 2)]),
        // The note-offs of the first six notes.
        block(&(0..6).map(|key| off(key, 60 + key)).collect::<Vec<_>>()),
        // Two notes, and All Notes Off, which ends both.
        block(&[on(0, 80), on(1, 81), (2, [0x40B0_7B00, 0])]),
    ];
    // Each block's messages and packets, then its drops: messages, SysEx
    // and notes.
    let mut seen = [[0; 5]; 9];
    assert_no_allocations("a small list and decoder run past every room", || {
        for _ in 0..4 {
            for (block, seen) in blocks.iter().zip(&mut seen) {
                list.read(block, 16);
                let midi = list.midi();
                let dropped = midi.dropped();
                *seen = [
                    midi.len() as u64,
                    midi.packets().len() as u64,
                    dropped.messages,
                    dropped.sysex,
                    dropped.notes,
                ];
            }
        }
    });
    assert_eq!(
        seen,
        [
            [6, 6, 0, 0, 2],
            [0, 6, 2, 0, 0],
            [6, 6, 3, 0, 5],
            [1, 4, 0, 1, 0],
            [2, 3, 0, 1, 0],
            [0, 1, 0, 0, 0],
            [1, 1, 0, 0, 0],
            [6, 6, 0, 0, 0],
            [3, 3, 0, 0, 0],
        ]
    );
}
