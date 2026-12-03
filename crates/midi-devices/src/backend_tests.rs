//! Helpers that the ALSA and CoreMIDI backends' tests share. Those tests run
//! against the system's own MIDI service, with devices of their own.

use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, EventList, SysEx7, SysExJoin};

use crate::{Device, Direction, InputsReader, Instant, backend};

/// Waits until the list holds the device called `name` in `direction`, and
/// returns it.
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

/// Returns a framed SysEx of `length` data bytes.
pub(crate) fn sysex(length: usize) -> Vec<u8> {
    let data = (0..length).map(|place| (place % 0x80) as u8);
    [0xF0].into_iter().chain(data).chain([0xF7]).collect()
}

/// Returns the framed SysEx that `events` join into.
pub(crate) fn joined(events: &[Event]) -> Option<Vec<u8>> {
    let mut join = SysExJoin::with_room(64 * 1024);
    events
        .iter()
        .find_map(|event| join.push(event).whole.map(|whole| whole.framed().to_vec()))
}

/// Returns the SysEx7 packets on `group` that carry `framed`.
pub(crate) fn packets(group: u8, framed: &[u8]) -> Vec<Event> {
    let data = framed.get(1..framed.len().saturating_sub(1)).unwrap_or(&[]);
    let mut events = Vec::new();
    SysEx7::packets(group, data, |words| events.push(Event::new(0, words)));
    events
}
