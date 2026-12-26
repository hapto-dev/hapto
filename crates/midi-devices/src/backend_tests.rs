//! Helpers that the ALSA, CoreMIDI and Windows MIDI Services backends' tests
//! share. Those tests run against the system's own MIDI service, with devices
//! of their own.

use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, EventList, SysEx7, SysExJoin};

#[cfg(not(windows))]
use crate::{Device, Direction, backend};
use crate::{InputSlot, InputsReader, Instant};

/// Waits until the list holds the device called `name` in `direction`, and
/// returns it.
#[cfg(not(windows))]
pub(crate) fn listed(name: &str, direction: Direction) -> Device {
    let mut found = None;
    wait_until(&format!("{name} to be listed"), || {
        found = backend::list()
            .into_iter()
            .find(|device| device.name() == name && device.direction() == direction);
        found.is_some()
    });
    found.expect("listed")
}

/// Returns the MIDI read into blocks of 512 frames, once `done` accepts it.
pub(crate) fn read_until(reader: &mut InputsReader, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
    let mut read = Vec::new();
    wait_until("the input to read it", || {
        let mut block = EventList::with_capacity(8192);
        reader.read(Instant::now(), 512, &mut block);
        read.extend_from_slice(block.as_slice());
        done(&read)
    });
    read
}

/// Returns the MIDI read into blocks of 512 frames, each packet with the
/// slot of the input that it came from, once `done` accepts it.
pub(crate) fn read_slots_until(
    reader: &mut InputsReader,
    done: impl Fn(&[(InputSlot, Event)]) -> bool,
) -> Vec<(InputSlot, Event)> {
    let mut read = Vec::new();
    wait_until("the inputs to read it", || {
        let mut block = EventList::with_capacity(8192);
        let mut runs = Vec::new();
        reader.read_with_slots(Instant::now(), 512, &mut block, |slot, count| {
            runs.push((slot, count));
        });
        let mut events = block.as_slice().iter();
        for (slot, count) in runs {
            read.extend(events.by_ref().take(count).map(|event| (slot, *event)));
        }
        done(&read)
    });
    read
}

/// Returns the frame where `at` falls in a block of 1,000 frames that runs
/// from `start` to `end`.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn frame(at: Instant, start: Instant, end: Instant) -> u32 {
    (at.since(start).as_nanos() * 1000 / end.since(start).as_nanos()) as u32
}

/// Returns a framed SysEx of `length` data bytes.
pub(crate) fn sysex(length: usize) -> Vec<u8> {
    let data = (0..length).map(|place| (place % 0x80) as u8);
    [0xF0].into_iter().chain(data).chain([0xF7]).collect()
}

/// Returns the framed SysEx that `events` join into.
pub(crate) fn joined(events: &[Event]) -> Option<Vec<u8>> {
    let (_, framed) = all_joined(events).into_iter().next()?;
    Some(framed)
}

/// Returns each framed SysEx that `events` join into, with its group.
fn all_joined(events: &[Event]) -> Vec<(u8, Vec<u8>)> {
    let mut join = SysExJoin::with_room(64 * 1024);
    events
        .iter()
        .filter_map(|event| {
            let whole = join.push(event).whole?;
            Some((whole.group, whole.framed().to_vec()))
        })
        .collect()
}

/// Checks that a MIDI 2.0 device's SysEx on groups 1 and 6 at once each
/// reach `reader`'s blocks whole, the shorter one first, because its end
/// comes first. `send` sends the packets from the device.
pub(crate) fn check_sysex_on_two_groups(reader: &mut InputsReader, send: impl FnOnce(&[Event])) {
    let (long, short) = (sysex(300), sysex(200));
    // A packet of each in turn, until the shorter one ends.
    let (one, other) = (packets(0, &long), packets(5, &short));
    let mut mixed: Vec<Event> = one.iter().zip(&other).flat_map(|(&a, &b)| [a, b]).collect();
    mixed.extend_from_slice(&one[other.len()..]);
    send(&mixed);
    let read = read_until(reader, |read| all_joined(read).len() >= 2);
    assert_eq!(all_joined(&read), [(5, short), (0, long)]);
}

/// Returns the SysEx7 packets on `group` that carry `framed`.
pub(crate) fn packets(group: u8, framed: &[u8]) -> Vec<Event> {
    let data = framed.get(1..framed.len().saturating_sub(1)).unwrap_or(&[]);
    let mut events = Vec::new();
    SysEx7::packets(group, data, |words| events.push(Event::new(0, words)));
    events
}
