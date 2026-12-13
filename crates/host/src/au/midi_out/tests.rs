//! The lists that the component passes to a host's MIDI output callbacks:
//! an event list as the event list selector's reader reads it, a packet list
//! with each packet where `MIDIPacketNext` finds it, and a full list that
//! refuses the next message.

use super::*;
use crate::au::midi::read_event_list;
use crate::boundary::queue::Timed;

#[test]
fn an_event_list_reads_back_as_the_event_list_selector_reads_a_host_s() {
    let mut list = EventList::new();
    list.start(MidiProtocol::Midi2);
    assert!(list.is_empty());
    let note_on = [0x4090_3C00, 0x8001_0000];
    let sysex = [0x3016_0102, 0x0304_0506];
    assert!(list.push(3, &note_on));
    assert!(list.push(3, &[0x10F8_0000]));
    assert!(list.push(40, &sysex));
    assert_eq!(list.words.first(), Some(&2), "the protocol");
    let mut read = Vec::new();
    // SAFETY: a whole list, which lives through the call.
    unsafe { read_event_list(list.as_ptr().cast(), 0, |packet| read.push(packet)) };
    let at = |offset, words: &[u32]| {
        let mut packet = [0; 4];
        packet[..words.len()].copy_from_slice(words);
        Timed {
            offset,
            words: packet,
        }
    };
    assert_eq!(
        read,
        [at(3, &note_on), at(3, &[0x10F8_0000]), at(40, &sysex)]
    );

    list.start(MidiProtocol::Midi1);
    assert!(list.is_empty());
    assert_eq!(list.words.first(), Some(&1), "the protocol");
}

#[test]
fn a_packet_list_puts_each_packet_where_midi_packet_next_finds_it() {
    let mut list = PacketList::new();
    list.start();
    let messages: [&[u8]; 3] = [
        &[0x90, 60, 100],
        &[0xF8],
        &[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7],
    ];
    for (frame, bytes) in (0_u32..).zip(messages) {
        assert!(list.push(frame * 10, bytes));
    }
    let bytes: Vec<u8> = list
        .words
        .iter()
        .flat_map(|word| word.to_ne_bytes())
        .collect();
    assert_eq!(bytes[..4], 3_u32.to_ne_bytes(), "the packet count");
    let mut at = 4;
    for (frame, message) in (0_u64..).zip(messages) {
        // The address of the first packet's data plus its length, rounded up
        // to four bytes on Arm, as `MIDIPacketNext` finds the next one.
        let stamp = u64::from_ne_bytes(bytes[at..at + 8].try_into().expect("a stamp"));
        let length = u16::from_ne_bytes([bytes[at + 8], bytes[at + 9]]);
        assert_eq!((stamp, usize::from(length)), (frame * 10, message.len()));
        assert_eq!(&bytes[at + 10..at + 10 + message.len()], message);
        at += 10 + message.len();
        if ALIGNED {
            at = at.next_multiple_of(4);
        }
    }
}

#[test]
fn a_full_list_refuses_the_next_message_and_an_empty_one_takes_it() {
    let mut list = EventList::new();
    list.start(MidiProtocol::Midi1);
    let mut pushed = 0;
    while list.push(0, &[0x2090_3C64]) {
        pushed += 1;
    }
    // Each packet takes its time stamp, its count and its word.
    assert_eq!(pushed, (LIST_BYTES / 4 - EVENT_LIST_HEAD) / 4);
    list.start(MidiProtocol::Midi1);
    assert!(list.push(0, &[0x2090_3C64]));

    let mut list = PacketList::new();
    list.start();
    let long = [0_u8; 8194];
    let mut pushed = 0;
    while list.push(0, &long) {
        pushed += 1;
    }
    assert_eq!(pushed, 7, "seven of the longest SysEx fit 64 KiB");
    list.start();
    assert!(list.push(0, &long));
}

#[test]
fn the_order_is_by_frame_and_then_by_the_order_sent() {
    let mut lists = Lists::new(4);
    let sent = [9, 2, 5, 5].map(|frame| Event::new(frame, [0x10F8_0000, 0, 0, 0]));
    lists.sort(&sent);
    assert_eq!(lists.order, [(2, 1), (5, 2), (5, 3), (9, 0)]);
    assert_eq!(
        lists.order.capacity(),
        4,
        "within the room made at the start"
    );
}
