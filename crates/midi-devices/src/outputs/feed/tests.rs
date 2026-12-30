//! Tests what an output's thread sends from its ring, with a device that
//! records what it takes, so no system device is needed. The app's own
//! endpoint gets MIDI 2.0 alone, with MIDI 1.0 upgraded and no utility or UMP
//! Stream message.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use hapto_ump::{SysEx7, SysExForm};

use super::*;
use crate::id::Direction;
use crate::ring::{Producer, ring};

const START: Instant = Instant::from_nanos(1_000_000_000);

/// Returns the id of a device that no other test has, because what a device
/// still holds is kept by its id for the whole process.
fn any_device() -> DeviceId {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let place = NEXT.fetch_add(1, Ordering::Relaxed);
    DeviceId::new(Direction::Output, "test", place)
}

/// A device that takes every message, and records each as its bytes.
#[derive(Default)]
struct Device {
    sent: Vec<Vec<u8>>,
    /// How many more messages other than a SysEx it refuses.
    refuses: usize,
    /// Whether it was unplugged.
    left: bool,
}

impl ByteSink for Device {
    fn short(&mut self, bytes: &[u8]) -> bool {
        if self.refuses > 0 {
            self.refuses -= 1;
            return false;
        }
        self.sent.push(bytes.to_vec());
        true
    }

    fn sysex(&mut self, bytes: &mut Vec<u8>) -> bool {
        self.sent.push(bytes.clone());
        true
    }

    fn has_left(&self) -> bool {
        self.left
    }
}

/// A UMP device that takes every packet, and records each, and each SysEx
/// with its group.
#[derive(Default)]
struct Packets {
    sent: Vec<[u32; 4]>,
    sysex: Vec<(u8, Vec<u8>)>,
}

impl Sink for Packets {
    fn packet(&mut self, words: [u32; 4]) -> bool {
        self.sent.push(words);
        true
    }

    fn sysex(&mut self, group: u8, bytes: &mut Vec<u8>) -> bool {
        self.sysex.push((group, bytes.clone()));
        true
    }

    fn has_left(&self) -> bool {
        false
    }
}

/// Runs the feed until it waits, as its thread does once a block wakes it.
fn run(feed: &mut Feed, ring: &mut Consumer, now: Instant, device: &mut impl Sink) -> Next {
    loop {
        match feed.step(ring, now, device) {
            Next::Now => {}
            next => return next,
        }
    }
}

fn note_on(note: u32) -> [u32; 4] {
    [0x4090_0000 | note << 8, 0xFFFF_0000, 0, 0]
}

fn note_off(note: u32) -> [u32; 4] {
    [0x4080_0000 | note << 8, 0, 0, 0]
}

fn damper(value: u32) -> [u32; 4] {
    [0x40B0_4000, value, 0, 0]
}

fn sysex(form: SysExForm, data: &[u8]) -> [u32; 4] {
    SysEx7::new(0, form, data).words()
}

fn rig(room: usize) -> (Producer, Consumer, Feed, Device) {
    let (producer, consumer) = ring(room);
    (
        producer,
        consumer,
        Feed::new(any_device(), Takes::Midi1),
        Device::default(),
    )
}

#[test]
fn each_event_goes_out_as_midi_1_at_its_time_and_a_late_one_at_once() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    producer.push(START, note_on(60));
    producer.push(START.after(Duration::from_millis(10)), note_off(60));
    assert_eq!(
        run(&mut feed, &mut ring, START, &mut device),
        Next::After(Duration::from_millis(10))
    );
    assert_eq!(device.sent, [vec![0x90, 60, 0x7F]]);
    // Long past its time, it goes at once and is not dropped.
    let late = START.after(Duration::from_secs(5));
    assert_eq!(run(&mut feed, &mut ring, late, &mut device), Next::Signal);
    assert_eq!(device.sent.len(), 2);
    assert_eq!(ring.dropped(), 0);
}

#[test]
fn a_registered_controller_goes_out_as_its_four_and_a_sysex_whole() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    // A pitch bend range of 12 semitones, then a SysEx of eight bytes.
    let range = hapto_ump::scale::extend_14_to_32(12 << 7);
    producer.push(START, [0x4020_0000, range, 0, 0]);
    producer.push(START, sysex(SysExForm::Start, &[1, 2, 3, 4, 5, 6]));
    producer.push(START, sysex(SysExForm::End, &[7, 8]));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(
        device.sent,
        [
            vec![0xB0, 101, 0],
            vec![0xB0, 100, 0],
            vec![0xB0, 6, 12],
            vec![0xB0, 38, 0],
            vec![0xF0, 1, 2, 3, 4, 5, 6, 7, 8, 0xF7],
        ]
    );
}

#[test]
fn what_midi_1_has_no_message_for_is_counted_and_not_sent() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    // A per-note pitch bend, then a utility message.
    producer.push(START, [0x4060_3C00, 0x8000_0000, 0, 0]);
    producer.push(START, [0, 0, 0, 0]);
    run(&mut feed, &mut ring, START, &mut device);
    assert!(device.sent.is_empty());
    assert_eq!((producer.untranslated(), ring.dropped()), (2, 0));
}

#[test]
fn a_close_ends_every_note_and_pedal_that_the_device_holds() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    producer.push(START, note_on(60));
    producer.push(START, damper(u32::MAX));
    producer.push(START, note_on(64));
    producer.push(START, note_off(64));
    run(&mut feed, &mut ring, START, &mut device);
    device.sent.clear();
    feed.close(&ring, &mut device);
    assert_eq!(device.sent, [vec![0x80, 60, 64], vec![0xB0, 64, 0]]);
    feed.close(&ring, &mut device);
    assert_eq!(device.sent.len(), 2, "a second close sends nothing more");
}

#[test]
fn a_note_off_that_the_device_refused_is_sent_again_at_the_close() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    producer.push(START, note_on(60));
    run(&mut feed, &mut ring, START, &mut device);
    device.refuses = usize::MAX;
    producer.push(START, note_off(60));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(ring.dropped(), 1, "the refusal is counted");
    device.refuses = 0;
    feed.close(&ring, &mut device);
    assert_eq!(device.sent, [vec![0x90, 60, 0x7F], vec![0x80, 60, 64]]);
}

#[test]
fn a_note_off_or_a_lifted_pedal_that_the_device_refused_goes_out_once_it_takes_one() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    for words in [note_on(60), note_on(64), damper(u32::MAX)] {
        producer.push(START, words);
    }
    run(&mut feed, &mut ring, START, &mut device);
    device.sent.clear();
    device.refuses = usize::MAX;
    producer.push(START, note_off(60));
    producer.push(START, damper(0));
    // The thread looks again soon, though no event waits.
    let next = run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(next, Next::After(AGAIN));
    device.refuses = 0;
    producer.push(START, note_on(60));
    let next = run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(next, Next::Signal, "nothing is left to send");
    assert_eq!(
        device.sent,
        [
            vec![0x80, 60, 64],
            vec![0xB0, 64, 0],
            // The key that is struck again, after its last note ended.
            vec![0x90, 60, 0x7F],
        ],
        "and 64 plays on"
    );
}

#[test]
fn a_refused_note_off_that_goes_out_again_leaves_the_pedal_down() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    producer.push(START, note_on(60));
    producer.push(START, damper(u32::MAX));
    run(&mut feed, &mut ring, START, &mut device);
    device.sent.clear();
    device.refuses = 1;
    producer.push(START, note_off(60));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(device.sent, [vec![0x80, 60, 64]]);
}

#[test]
fn a_loss_while_the_device_is_busy_ends_its_notes_once_it_takes_one() {
    let (mut producer, mut ring, mut feed, mut device) = rig(2);
    producer.push(START, note_on(60));
    producer.push(START, note_on(64));
    run(&mut feed, &mut ring, START, &mut device);
    device.sent.clear();
    for _ in 0..3 {
        producer.push(START, note_on(67));
    }
    // The first note-off, then the two events that the ring had room for.
    device.refuses = 3;
    run(&mut feed, &mut ring, START, &mut device);
    run(&mut feed, &mut ring, START, &mut device);
    let ended: Vec<u8> = device.sent.iter().map(|sent| sent[1]).collect();
    assert_eq!(ended, [60, 64, 67], "and the key that it may still get");
}

#[test]
fn a_refused_note_or_pedal_that_the_device_may_still_get_ends_at_the_close() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    device.refuses = 2;
    producer.push(START, note_on(60));
    producer.push(START, damper(u32::MAX));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(device.sent, [[0; 0]; 0], "it plays on for the player");
    feed.close(&ring, &mut device);
    assert_eq!(device.sent, [vec![0x80, 60, 64], vec![0xB0, 64, 0]]);
}

#[test]
fn a_step_that_sent_something_has_the_thread_look_again_before_it_waits() {
    // A send may wait for the device, and take the signal of an event or a
    // stop that came meanwhile.
    let (mut producer, mut ring, mut feed, mut device) = rig(1);
    producer.push(START, note_on(60));
    producer.push(START, note_on(62));
    assert_eq!(feed.step(&mut ring, START, &mut device), Next::Now);
    device.refuses = 1;
    let after_a_loss = feed.step(&mut ring, START, &mut device);
    assert_eq!(after_a_loss, Next::Now, "the loss of key 62");
    let after_the_note_off = feed.step(&mut ring, START, &mut device);
    assert_eq!(device.sent, [vec![0x90, 60, 127], vec![0x80, 60, 0x40]]);
    assert_eq!(after_the_note_off, Next::Now);
    assert_eq!(feed.step(&mut ring, START, &mut device), Next::Signal);
}

#[test]
fn a_close_tries_a_busy_device_again_and_one_that_left_no_more() {
    // The device that stays busy gives in at last, so a close that never gives
    // up fails this test and doesn't hang it.
    for (refuses, left, ended, waited) in [
        (5, false, 2, 5 * AGAIN),
        (1_000, false, 0, CLOSE_TRIES),
        (usize::MAX, true, 0, Duration::ZERO),
    ] {
        let (mut producer, mut ring, mut feed, mut device) = rig(8);
        producer.push(START, note_on(60));
        producer.push(START, note_on(64));
        run(&mut feed, &mut ring, START, &mut device);
        device.sent.clear();
        (device.refuses, device.left) = (refuses, left);
        // A slow machine can take longer over the sleeps than the close goes on
        // trying, so the time here moves only as the close sleeps.
        let clock = Cell::new(START);
        let sleep = |wait| clock.set(clock.get().after(wait));
        feed.close_by(&ring, &mut device, || clock.get(), sleep);
        assert_eq!(device.sent.len(), ended);
        assert_eq!(ring.dropped(), 2 - ended as u64, "what stays on counts");
        assert_eq!(clock.get().since(START), waited);
    }
}

#[test]
fn what_a_device_still_held_ends_as_an_output_opens_on_it_again() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    producer.push(START, note_on(60));
    producer.push(START, damper(u32::MAX));
    run(&mut feed, &mut ring, START, &mut device);
    // An interface that is unplugged, and later back. Its synth plays on. The
    // system still answers that each message was sent.
    device.left = true;
    feed.close(&ring, &mut device);
    let mut back = Device::default();
    let mut open = |id: DeviceId| {
        run(
            &mut Feed::new(id, Takes::Midi1),
            &mut ring,
            START,
            &mut back,
        );
        std::mem::take(&mut back.sent)
    };
    assert_eq!(open(any_device()), [[0; 0]; 0], "another device");
    let endings = [vec![0x80, 60, 64], vec![0xB0, 64, 0]];
    assert_eq!(open(feed.device.clone()), endings);
    assert_eq!(open(feed.device.clone()), [[0; 0]; 0], "they ended once");
}

#[test]
fn a_loss_ends_the_devices_notes_before_the_event_after_it() {
    let (mut producer, mut ring, mut feed, mut device) = rig(2);
    // A block pushes all of its events before the thread wakes, so the
    // note-off finds no room.
    producer.push(START, note_on(60));
    producer.push(START, note_on(62));
    producer.push(START, note_off(60));
    assert_eq!(feed.step(&mut ring, START, &mut device), Next::Now);
    producer.push(START, note_off(62));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(
        device.sent,
        [
            vec![0x90, 60, 0x7F],
            vec![0x90, 62, 0x7F],
            // The loss, before 62's own note-off.
            vec![0x80, 60, 64],
            vec![0x80, 62, 64],
            vec![0x80, 62, 0],
        ]
    );
}

#[test]
fn a_loss_that_nothing_came_after_ends_the_devices_notes() {
    let (mut producer, mut ring, mut feed, mut device) = rig(1);
    producer.push(START, note_on(60));
    producer.push(START, note_off(60));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(device.sent, [vec![0x90, 60, 0x7F], vec![0x80, 60, 64]]);
}

#[test]
fn a_sysex_that_lost_packets_before_the_thread_read_its_start_is_not_sent() {
    let (mut producer, mut ring, mut feed, mut device) = rig(4);
    // A block's SysEx is pushed whole before the thread wakes, so the ring
    // has dropped two of its packets before the thread reads its start.
    producer.push(START, sysex(SysExForm::Start, &[1; 6]));
    for _ in 0..5 {
        producer.push(START, sysex(SysExForm::Continue, &[2; 6]));
    }
    for _ in 0..2 {
        assert_eq!(feed.step(&mut ring, START, &mut device), Next::Now);
    }
    // The next block brings the rest, after the hole.
    producer.push(START, sysex(SysExForm::Continue, &[3; 6]));
    producer.push(START, sysex(SysExForm::End, &[4]));
    run(&mut feed, &mut ring, START, &mut device);
    assert!(device.sent.is_empty(), "{:?}", device.sent);
    // The SysEx that comes next is whole.
    producer.push(START, sysex(SysExForm::Complete, &[9]));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(device.sent, [vec![0xF0, 9, 0xF7]]);
}

#[test]
fn a_message_on_its_group_ends_a_sysex_under_way_which_is_counted_once() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    producer.push(START, sysex(SysExForm::Start, &[1; 6]));
    producer.push(START, note_on(60));
    producer.push(START, sysex(SysExForm::End, &[2]));
    run(&mut feed, &mut ring, START, &mut device);
    assert_eq!(device.sent, [vec![0x90, 60, 0x7F]]);
    assert_eq!(ring.dropped(), 1, "the cut SysEx, and not its stray end");
}

/// A MIDI 2.0 note-on on group 4, at full velocity.
const NOTE_ON_GROUP_4: [u32; 4] = [0x4390_3C00, 0xFFFF_0000, 0, 0];

#[test]
fn a_byte_device_counts_every_groups_notes_on_one_set_of_channels() {
    let (mut producer, mut ring, mut feed, mut device) = rig(8);
    // A note on group 4, and a note-off for its key on group 1, which are
    // the same channel and key once they are bytes.
    producer.push(START, NOTE_ON_GROUP_4);
    producer.push(START, note_off(60));
    run(&mut feed, &mut ring, START, &mut device);
    feed.close(&ring, &mut device);
    // The note-off ended the note, so the close sends nothing more.
    assert_eq!(device.sent, [vec![0x90, 60, 127], vec![0x80, 60, 0]]);
}

#[test]
fn a_midi_2_device_gets_each_packet_as_it_came_and_its_notes_end_on_their_group() {
    let (mut producer, mut ring) = ring(8);
    let (mut feed, mut device) = (Feed::new(any_device(), Takes::Midi2), Packets::default());
    producer.push(START, NOTE_ON_GROUP_4);
    // A per-note pitch bend, which MIDI 1.0 has no message for.
    let bend = [0x4360_3C00, 0x8000_0000, 0, 0];
    producer.push(START, bend);
    run(&mut feed, &mut ring, START, &mut device);
    feed.close(&ring, &mut device);
    // The close's note-off is MIDI 2.0's, on the note's group.
    let note_off = [0x4380_3C00, 0x8000_0000, 0, 0];
    assert_eq!(device.sent, [NOTE_ON_GROUP_4, bend, note_off]);
    assert_eq!(producer.untranslated(), 0);
}

#[test]
fn a_midi_1_packet_device_gets_the_downgrade_on_each_messages_group() {
    let (mut producer, mut ring) = ring(8);
    let (mut feed, mut device) = (
        Feed::new(any_device(), Takes::Midi1Packets),
        Packets::default(),
    );
    producer.push(START, NOTE_ON_GROUP_4);
    run(&mut feed, &mut ring, START, &mut device);
    feed.close(&ring, &mut device);
    assert_eq!(
        device.sent,
        [[0x2390_3C7F, 0, 0, 0], [0x2380_3C40, 0, 0, 0]],
        "MIDI 1.0's note-on and note-off, on group 4"
    );
}

#[test]
fn a_packet_device_gets_a_sysex_whole_with_its_group() {
    let (mut producer, mut ring) = ring(8);
    let (mut feed, mut device) = (Feed::new(any_device(), Takes::Midi2), Packets::default());
    producer.push(
        START,
        SysEx7::new(2, SysExForm::Start, &[1, 2, 3, 4, 5, 6]).words(),
    );
    producer.push(START, SysEx7::new(2, SysExForm::End, &[7]).words());
    run(&mut feed, &mut ring, START, &mut device);
    assert!(device.sent.is_empty());
    assert_eq!(device.sysex, [(2, vec![0xF0, 1, 2, 3, 4, 5, 6, 7, 0xF7])]);
}

#[test]
fn a_feed_set_to_other_midi_sends_the_next_event_and_its_endings_in_it() {
    let (mut producer, mut ring) = ring(8);
    let (mut feed, mut device) = (Feed::new(any_device(), Takes::Midi2), Packets::default());
    producer.push(START, NOTE_ON_GROUP_4);
    run(&mut feed, &mut ring, START, &mut device);
    feed.set_takes(Takes::Midi1Packets);
    producer.push(START, NOTE_ON_GROUP_4);
    run(&mut feed, &mut ring, START, &mut device);
    feed.close(&ring, &mut device);
    // The note that the device still holds ends on its group, in the MIDI
    // that the device now takes.
    assert_eq!(
        device.sent,
        [
            NOTE_ON_GROUP_4,
            [0x2390_3C7F, 0, 0, 0],
            [0x2380_3C40, 0, 0, 0]
        ]
    );
}

#[test]
fn the_apps_own_endpoint_gets_midi_1_upgraded_and_no_utility_or_stream_message() {
    let (mut producer, mut ring) = ring(8);
    let (mut feed, mut device) = (
        Feed::new(any_device(), Takes::Midi2Only),
        Packets::default(),
    );
    // A MIDI 1.0 note-on at velocity 100, a JR Timestamp and an Endpoint
    // Info Notification, as a plugin may send them.
    producer.push(START, [0x2090_3C64, 0, 0, 0]);
    producer.push(START, [0x0020_1234, 0, 0, 0]);
    producer.push(START, [0xF001_0101, 0x8100_0300, 0, 0]);
    run(&mut feed, &mut ring, START, &mut device);
    feed.close(&ring, &mut device);
    // The note goes out as MIDI 2.0's, and the close ends it so.
    assert_eq!(
        device.sent,
        [
            [0x4090_3C00, 0xC924_0000, 0, 0],
            [0x4080_3C00, 0x8000_0000, 0, 0]
        ]
    );
    assert_eq!(ring.dropped(), 2, "the utility and the stream message");
}
