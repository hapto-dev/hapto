//! Tests the backend against CoreMIDI itself, with virtual sources and
//! destinations that the tests make. The list shows them as it shows a
//! keyboard or a synth. Besides what each device plays and takes, they
//! check that each packet names the slot of its input, that a send to one
//! slot reaches that destination alone, and that a virtual endpoint and the
//! device listed for it belong to no entity, so it pairs by its name. A read
//! of the list while endpoints come and go holds every endpoint that stays
//! and none that has gone, and a live endpoint whose name is gone is listed
//! with an empty name. A port or a client that CoreMIDI doesn't know, as
//! after its server restarted, counts as a device that left, and the next
//! open makes another client.
//!
//! They need CoreMIDI's server, which every Mac runs, but no hardware. One
//! test, ignored, needs a device or an IAC bus. It checks each listed
//! device's entity against what CoreMIDI says, and that a source whose
//! entity has a listed destination pairs with the destination at its index.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use block2::RcBlock;
use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, EventList, Packets};
use objc2_core_foundation::CFString;
use objc2_core_midi::{
    MIDIDestinationCreateWithProtocol, MIDIEndpointDispose, MIDIEndpointGetEntity, MIDIEndpointRef,
    MIDIEntityGetDestination, MIDIEntityGetNumberOfDestinations, MIDIEntityGetNumberOfSources,
    MIDIEntityGetSource, MIDIEntityRef, MIDIEventList, MIDIObjectGetIntegerProperty, MIDIObjectRef,
    MIDIObjectRemoveProperty, MIDIReceivedEventList, MIDISourceCreateWithProtocol, MIDITimeStamp,
    kMIDIInvalidClient, kMIDIInvalidPort, kMIDIPropertyName, kMIDIPropertyUniqueID,
};

use super::endpoint::{Endpoint, Protocol};
use super::events::{self, Outgoing};
use super::{client, time};
use crate::backend_tests::{frame, joined, listed, packets, read_slots_until, read_until, sysex};
use crate::error::OpenError;
use crate::id::Entity;
use crate::{Device, Devices, Direction, Instant, inputs, outputs};

/// A virtual source of the tests' own, which sends what a test plays, and
/// leaves when it drops.
pub(super) struct Keys {
    pub(super) source: MIDIEndpointRef,
    protocol: Protocol,
}

impl Keys {
    pub(super) fn new(name: &str, protocol: Protocol) -> Keys {
        let mut source = 0;
        // SAFETY: the name lives through the call, and `source` is a place
        // for the result.
        let status = unsafe {
            MIDISourceCreateWithProtocol(
                client::for_tests(),
                &CFString::from_str(name),
                protocol.id(),
                NonNull::from(&mut source),
            )
        };
        assert_eq!(status, 0, "a virtual source");
        Keys { source, protocol }
    }

    /// Sends `words`, a stream of UMP, stamped now.
    fn play(&self, words: &[u32]) {
        self.play_at(time::host_now(), words);
    }

    /// Sends `words`, a stream of UMP, stamped `stamp`.
    fn play_at(&self, stamp: MIDITimeStamp, words: &[u32]) {
        let mut list = Outgoing::new(self.protocol);
        for event in Packets::new(words, 0).map(|packet| packet.expect("whole")) {
            let length = event.message_type().words();
            assert!(list.has_room(length), "room");
            list.push(stamp, &event.words[..length]);
        }
        // SAFETY: the source is the test's own, and the list is whole and
        // lives through the call.
        let status = unsafe { MIDIReceivedEventList(self.source, list.as_list()) };
        assert_eq!(status, 0, "CoreMIDI takes it");
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // SAFETY: the source is the test's own, disposed of once.
        unsafe { MIDIEndpointDispose(self.source) };
    }
}

/// A virtual MIDI 1.0 destination of the tests' own, which keeps the words
/// it hears, and leaves when it drops.
struct Synth {
    destination: MIDIEndpointRef,
    heard: Arc<Mutex<Vec<u32>>>,
}

impl Synth {
    fn new(name: &str) -> Synth {
        let heard = Arc::<Mutex<Vec<u32>>>::default();
        let hearing = Arc::clone(&heard);
        let block = RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
            let mut heard = hearing.lock().unwrap_or_else(PoisonError::into_inner);
            // SAFETY: CoreMIDI hands the block a whole list that lives
            // through the call.
            unsafe {
                events::for_each_packet(list, |_, words| heard.extend_from_slice(words));
            }
        });
        let mut destination = 0;
        // SAFETY: the name and the block live through the call, CoreMIDI
        // keeps its own copy of the block, and `destination` is a place for
        // the result.
        let status = unsafe {
            MIDIDestinationCreateWithProtocol(
                client::for_tests(),
                &CFString::from_str(name),
                Protocol::Midi1.id(),
                NonNull::from(&mut destination),
                RcBlock::as_ptr(&block),
            )
        };
        assert_eq!(status, 0, "a virtual destination");
        Synth { destination, heard }
    }

    /// Returns the words heard since the last call, once `done` accepts
    /// them.
    fn heard(&self, done: impl Fn(&[u32]) -> bool) -> Vec<u32> {
        let mut words = Vec::new();
        wait_until("the test's synth to hear it", || {
            words.extend(self.taken());
            done(&words)
        });
        words
    }

    /// Returns the words heard since the last call.
    fn taken(&self) -> Vec<u32> {
        std::mem::take(&mut *self.heard.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Drop for Synth {
    fn drop(&mut self) {
        // SAFETY: the destination is the test's own, disposed of once.
        unsafe { MIDIEndpointDispose(self.destination) };
    }
}

/// Returns `events` as the stream of words that a list carries.
fn stream(events: &[Event]) -> Vec<u32> {
    events
        .iter()
        .flat_map(|event| event.words[..event.message_type().words()].to_vec())
        .collect()
}

#[test]
fn a_virtual_endpoint_is_listed_by_its_name_in_its_direction_and_in_no_entity() {
    let keys = Keys::new("listed keys", Protocol::Midi1);
    let synth = Synth::new("listed synth");
    // A virtual endpoint belongs to no entity, so it pairs by its name.
    assert_eq!(Endpoint(keys.source).entity(Direction::Input), None);
    assert_eq!(Endpoint(synth.destination).entity(Direction::Output), None);
    let keys = listed("listed keys", Direction::Input);
    assert_eq!(keys.id().as_str(), "in:virtual:listed keys#0");
    assert_eq!(keys.entity(), None);
    assert_eq!(listed("listed synth", Direction::Output).entity(), None);
    let devices = Devices::new();
    assert!(
        devices
            .outputs()
            .all(|device| device.name() != "listed keys")
    );
    assert!(
        devices
            .inputs()
            .all(|device| device.name() != "listed synth")
    );
}

#[test]
fn what_a_midi_1_source_plays_reaches_the_block_upgraded_on_group_1() {
    let keys = Keys::new("upgraded keys", Protocol::Midi1);
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("upgraded keys", Direction::Input))
        .expect("the test's keys open");
    // A note-on on group 4, which merges onto group 1.
    keys.play(&[0x2390_3C64]);
    let read = read_until(&mut reader, |read| !read.is_empty());
    let [note] = read.as_slice() else {
        panic!("one note: {read:?}")
    };
    // A MIDI 2.0 note-on on group 1, channel 1, key 60, attribute none.
    assert_eq!(note.words[0], 0x4090_3C00);
    // Velocity 100 at 16 bits, by the Default Translation.
    assert_eq!(note.words[1] >> 16, 0xC924);
}

#[test]
fn a_midi_2_sources_packets_reach_the_block_unchanged_on_their_groups() {
    let keys = Keys::new("midi 2 keys", Protocol::Midi2);
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("midi 2 keys", Direction::Input))
        .expect("the test's keys open");
    // MIDI 2.0 note-ons on group 4, keys 60 to 62, velocity 0xC800.
    let notes: Vec<[u32; 4]> = (0..3)
        .map(|key| [0x4390_3C00 + (key << 8), 0xC800_0000, 0, 0])
        .collect();
    let words: Vec<u32> = notes.iter().flat_map(|note| note[..2].to_vec()).collect();
    keys.play(&words);
    let read = read_until(&mut reader, |read| read.len() >= notes.len());
    assert_eq!(
        read.iter().map(|event| event.words).collect::<Vec<_>>(),
        notes
    );
}

#[test]
fn a_long_sysex_reaches_the_block_whole() {
    let keys = Keys::new("sysex keys", Protocol::Midi1);
    // Room for the whole SysEx, because CoreMIDI hands it over at once.
    let (mut inputs, mut reader) = inputs(8192);
    inputs
        .open(&listed("sysex keys", Direction::Input))
        .expect("the test's keys open");
    let sent = sysex(20_000);
    keys.play(&stream(&packets(0, &sent)));
    let read = read_until(&mut reader, |read| joined(read).is_some());
    assert_eq!(joined(&read), Some(sent));
}

#[test]
fn a_message_keeps_the_time_its_source_stamped_it_with() {
    let keys = Keys::new("stamped keys", Protocol::Midi1);
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("stamped keys", Direction::Input))
        .expect("the test's keys open");
    let mut block = EventList::with_capacity(64);
    let start = Instant::now();
    reader.read(start, 1000, &mut block);
    std::thread::sleep(Duration::from_millis(100));
    // A note stamped 50 ms before it is sent.
    let sent = Instant::now();
    let stamped = Instant::from_nanos(sent.nanos() - 50_000_000);
    keys.play_at(
        time::host_now() - time::ticks_in(Duration::from_millis(50)),
        &[0x2090_3C64],
    );
    std::thread::sleep(Duration::from_millis(200));
    let end = Instant::now();
    reader.read(end, 1000, &mut block);
    let [note] = block.as_slice() else {
        panic!("one note: {:?}", block.as_slice())
    };
    // The note lands where its stamp puts it, 50 ms before where its send
    // would.
    let (stamped, sent) = (frame(stamped, start, end), frame(sent, start, end));
    assert!(
        note.offset.abs_diff(stamped) < 30,
        "at {} with its stamp at {stamped} and its send at {sent}",
        note.offset
    );
}

#[test]
fn a_source_that_leaves_is_closed_at_the_tick() {
    let keys = Keys::new("leaving keys", Protocol::Midi1);
    let device = listed("leaving keys", Direction::Input);
    let (mut inputs, _reader) = inputs(64);
    inputs.open(&device).expect("the test's keys open");
    drop(keys);
    let mut left = Vec::new();
    wait_until("a tick to close the device that left", || {
        left = inputs.tick();
        !left.is_empty()
    });
    assert_eq!(left, std::slice::from_ref(&device));
    assert!(!inputs.is_open(device.id()));
}

#[test]
fn a_source_keeps_its_id_when_another_with_its_name_leaves() {
    let first = Keys::new("twin keys", Protocol::Midi1);
    let second = Keys::new("twin keys", Protocol::Midi1);
    let mut devices = Devices::new();
    let twins = |devices: &Devices| -> Vec<Device> {
        let named = |device: &&Device| device.name() == "twin keys";
        devices.inputs().filter(named).cloned().collect()
    };
    let before = twins(&devices);
    assert_eq!(before.len(), 2);
    let (mut inputs, mut reader) = inputs(64);
    inputs.open(&before[1]).expect("the second keys open");
    drop(first);
    wait_until("the first keys to leave the list", || {
        devices.rescan();
        twins(&devices).len() == 1
    });
    assert_eq!(twins(&devices), before[1..], "the second stays");
    second.play(&[0x2090_3C64]);
    read_until(&mut reader, |read| !read.is_empty());
}

#[test]
fn a_client_or_a_port_that_coremidi_does_not_know_left_and_a_new_client_is_made() {
    let made = client::get().expect("the app's client");
    let gone = Err(OpenError::Gone);
    assert_eq!(client::check_with(made, kMIDIInvalidPort), gone);
    assert_eq!(client::get(), Ok(made), "a port's error keeps the client");
    assert_eq!(client::check_with(made, kMIDIInvalidClient), gone);
    let again = client::get().expect("another client");
    assert_ne!(again, made);
    // A late call with the old client must not end the new one.
    assert_eq!(client::check_with(made, kMIDIInvalidClient), gone);
    assert_eq!(client::get(), Ok(again));
}

#[test]
fn a_source_that_comes_is_added_at_a_tick() {
    let mut devices = Devices::new();
    let _keys = Keys::new("coming keys", Protocol::Midi1);
    wait_until("a tick to add the device that came", || {
        devices
            .tick()
            .added
            .iter()
            .any(|device| device.name() == "coming keys")
    });
}

#[test]
fn an_output_sends_a_long_sysex_whole_and_every_message_on_group_1() {
    let synth = Synth::new("played synth");
    let device = listed("played synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("the test's synth opens");
    let long = sysex(1000);
    // A note-on on group 3, then the SysEx on group 3.
    let mut sent = vec![Event::new(0, [0x2290_3C64, 0, 0, 0])];
    sent.extend(packets(2, &long));
    writer.write(Instant::now(), 48_000.0, &sent);
    let mut expected = vec![0x2090_3C64];
    expected.extend(stream(&packets(0, &long)));
    let heard = synth.heard(|heard| heard.len() >= expected.len());
    assert_eq!(heard, expected);
    assert!(outputs.close(device.id()));
}

#[test]
fn a_sysex_longer_than_one_list_goes_out_whole_across_lists() {
    let synth = Synth::new("long synth");
    let device = listed("long synth", Direction::Output);
    // Room for every packet of the SysEx.
    let (mut outputs, mut writer) = outputs(16_384);
    outputs.open(&device).expect("the test's synth opens");
    // 60,000 bytes take 20,000 words of SysEx7 packets, more than the 16,384
    // words of one 64 KiB list.
    let long = sysex(60_000);
    writer.write(Instant::now(), 48_000.0, &packets(0, &long));
    let expected = stream(&packets(0, &long));
    let heard = synth.heard(|heard| heard.len() >= expected.len());
    assert!(heard == expected, "the SysEx, word for word");
    assert_eq!(writer.dropped(), 0);
}

#[test]
fn a_message_goes_at_its_frames_time_and_a_close_ends_its_note_and_drops_a_later_one() {
    let synth = Synth::new("timed synth");
    let device = listed("timed synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(64);
    outputs.open(&device).expect("the test's synth opens");
    // At frame 4,800 of a block at 48 kHz, a tenth of a second on.
    let start = Instant::now();
    writer.write(start, 48_000.0, &[Event::new(4800, [0x2090_3C64, 0, 0, 0])]);
    assert_eq!(synth.heard(|heard| !heard.is_empty()), [0x2090_3C64]);
    let waited = Instant::now().since(start);
    assert!(waited >= Duration::from_millis(90), "{waited:?}");
    // A note due in a second, then the close, which ends key 60 with a
    // note-off at half velocity and drops the note not yet due.
    writer.write(
        Instant::now(),
        48_000.0,
        &[Event::new(48_000, [0x2090_3D64, 0, 0, 0])],
    );
    assert!(outputs.close(device.id()));
    assert_eq!(synth.heard(|heard| !heard.is_empty()), [0x2080_3C40]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(synth.taken(), Vec::<u32>::new());
}

#[test]
fn a_message_on_a_sysexs_group_drops_the_sysex_as_on_windows() {
    let synth = Synth::new("cut synth");
    let device = listed("cut synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("the test's synth opens");
    // A SysEx's start, a note on its group, then its end.
    let mut sent = packets(0, &sysex(12));
    sent.insert(1, Event::new(0, [0x2090_3C64, 0, 0, 0]));
    writer.write(Instant::now(), 48_000.0, &sent);
    assert_eq!(synth.heard(|heard| !heard.is_empty()), [0x2090_3C64]);
    wait_until("the SysEx to be dropped", || writer.dropped() > 0);
    assert_eq!(writer.dropped(), 1, "the SysEx, dropped and counted");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(synth.taken(), Vec::<u32>::new(), "none of it went out");
}

#[test]
fn each_packet_names_the_slot_of_the_source_that_it_came_from() {
    let first = Keys::new("first slot keys", Protocol::Midi1);
    let second = Keys::new("second slot keys", Protocol::Midi1);
    let devices = [
        listed("first slot keys", Direction::Input),
        listed("second slot keys", Direction::Input),
    ];
    let (mut inputs, mut reader) = inputs(1024);
    for device in &devices {
        inputs.open(device).expect("the test's keys open");
    }
    // Key 60 from the first source and key 62 from the second.
    first.play(&[0x2090_3C64]);
    second.play(&[0x2090_3E64]);
    let read = read_slots_until(&mut reader, |read| read.len() >= 2);
    for (device, key) in devices.iter().zip([0x3C, 0x3E]) {
        let slot = inputs.slot(device.id()).expect("open");
        assert_eq!(inputs.device(slot), Some(device));
        let notes: Vec<u32> = read
            .iter()
            .filter(|(from, _)| *from == slot)
            .map(|(_, event)| event.words[0] >> 8 & 0x7F)
            .collect();
        assert_eq!(notes, [key], "{}", device.name());
    }
}

#[test]
fn a_send_to_one_slot_reaches_that_destination_alone() {
    let first = Synth::new("first slot synth");
    let second = Synth::new("second slot synth");
    let (mut outputs, mut writer) = outputs(1024);
    let devices = [
        listed("first slot synth", Direction::Output),
        listed("second slot synth", Direction::Output),
    ];
    for device in &devices {
        outputs.open(device).expect("the test's synth opens");
    }
    let slot = outputs.slot(devices[1].id()).expect("open");
    assert_eq!(outputs.device(slot), Some(&devices[1]));
    let note = |key: u32| Event::new(0, [0x2090_0064 | key << 8, 0, 0, 0]);
    writer.write_to(slot, Instant::now(), 48_000.0, &[note(0x3C)]);
    assert_eq!(second.heard(|heard| !heard.is_empty()), [0x2090_3C64]);
    // Then a note to every destination. An output sends in order, so the
    // first destination would take key 60 before key 62 if key 60 had gone
    // to it.
    writer.write(Instant::now(), 48_000.0, &[note(0x3E)]);
    assert_eq!(first.heard(|heard| !heard.is_empty()), [0x2090_3E64]);
    assert_eq!(second.heard(|heard| !heard.is_empty()), [0x2090_3E64]);
}

#[test]
fn a_list_read_while_endpoints_come_and_go_lists_none_that_has_gone() {
    // The app's client comes before the first read, as the list makes it,
    // so CoreMIDI sends its notifications to the client's thread.
    client::for_tests();
    // Fifty virtual sources and destinations, each made and disposed of
    // while the list is read. Each is named, so one listed with no name had
    // gone when the list read it.
    let made = Arc::new(Mutex::new(Vec::new()));
    let churn = std::thread::spawn({
        let made = Arc::clone(&made);
        move || {
            for _ in 0..50 {
                let synth = Synth::new("churned synth");
                let keys = Keys::new("churned keys", Protocol::Midi1);
                let mut made = made.lock().unwrap_or_else(PoisonError::into_inner);
                made.extend([synth.destination, keys.source]);
            }
        }
    });
    let (mut reads, mut gone) = (0, 0);
    loop {
        let listed: Vec<_> = [Direction::Input, Direction::Output]
            .into_iter()
            .flat_map(Endpoint::listed)
            .collect();
        let made = made.lock().unwrap_or_else(PoisonError::into_inner);
        gone += listed
            .iter()
            .filter(|shown| shown.name.is_empty() && made.contains(&shown.endpoint.0))
            .count();
        reads += 1;
        if churn.is_finished() {
            break;
        }
    }
    churn.join().expect("the churn ends");
    assert_eq!(gone, 0, "endpoints listed once gone, in {reads} reads");
}

/// Returns the unique id of `object`, or `None` if CoreMIDI returns none.
fn unique_id(object: MIDIObjectRef) -> Option<i32> {
    let mut id = 0;
    // SAFETY: the key is CoreMIDI's, and `id` is a place for the result,
    // which lives through the call.
    let status = unsafe {
        MIDIObjectGetIntegerProperty(object, kMIDIPropertyUniqueID, NonNull::from(&mut id))
    };
    (status == 0).then_some(id)
}

/// Makes twenty virtual sources and destinations, then a source and a
/// destination after them named `name` and "keys" or "synth", which stay.
/// Disposes of the twenty on another thread while it calls `holds` with the
/// two that stay, and does that five times. Returns the calls, and those that
/// returned false.
fn reads_while_earlier_endpoints_go(name: &str, holds: impl Fn(&Keys, &Synth) -> bool) -> [u32; 2] {
    let [mut reads, mut missed] = [0, 0];
    for _ in 0..5 {
        let early: Vec<(Synth, Keys)> = (0..20)
            .map(|_| {
                (
                    Synth::new("early synth"),
                    Keys::new("early keys", Protocol::Midi1),
                )
            })
            .collect();
        let keys = Keys::new(&format!("{name} keys"), Protocol::Midi1);
        let synth = Synth::new(&format!("{name} synth"));
        listed(&format!("{name} keys"), Direction::Input);
        listed(&format!("{name} synth"), Direction::Output);
        // Each disposal moves the two that stay down a place in CoreMIDI's
        // list.
        let churn = std::thread::spawn(move || drop(early));
        loop {
            reads += 1;
            missed += u32::from(!holds(&keys, &synth));
            if churn.is_finished() {
                break;
            }
        }
        churn.join().expect("the churn ends");
    }
    [reads, missed]
}

#[test]
fn a_list_read_while_earlier_endpoints_go_holds_every_endpoint_that_stays() {
    let has = |list: &[Device], name: &str, direction: Direction| {
        list.iter()
            .any(|device| device.name() == name && device.direction() == direction)
    };
    let [reads, missed] = reads_while_earlier_endpoints_go("staying", |_, _| {
        let list = super::list();
        has(&list, "staying keys", Direction::Input)
            && has(&list, "staying synth", Direction::Output)
    });
    assert_eq!(missed, 0, "reads that missed an endpoint, of {reads}");
}

#[test]
fn each_read_of_coremidis_list_holds_every_endpoint_that_stays_while_earlier_ones_go() {
    // Endpoints alone, with no property read, so there are many reads while
    // the twenty go.
    let [reads, missed] = reads_while_earlier_endpoints_go("kept", |keys, synth| {
        Endpoint::all(Direction::Input).contains(&Endpoint(keys.source))
            && Endpoint::all(Direction::Output).contains(&Endpoint(synth.destination))
    });
    assert_eq!(missed, 0, "reads that missed an endpoint, of {reads}");
}

#[test]
fn a_live_endpoint_whose_name_is_gone_is_listed_with_an_empty_name() {
    let keys = Keys::new("nameless keys", Protocol::Midi1);
    listed("nameless keys", Direction::Input);
    // SAFETY: the source is the test's own, and the key is CoreMIDI's.
    let status = unsafe { MIDIObjectRemoveProperty(keys.source, kMIDIPropertyName) };
    assert_eq!(status, 0, "CoreMIDI removes the name");
    let name = || {
        let listed = Endpoint::listed(Direction::Input);
        let shown = listed
            .into_iter()
            .find(|shown| shown.endpoint == Endpoint(keys.source));
        shown.map(|shown| shown.name)
    };
    wait_until("the name to be gone", || {
        name().is_none_or(|name| name.is_empty())
    });
    assert_eq!(name(), Some(String::new()));
}

/// What CoreMIDI says of an endpoint's entity, read apart from the backend.
struct EntityOf {
    /// The entity's unique id.
    id: i32,
    /// The endpoint's index among the entity's endpoints of its direction.
    index: usize,
    /// The entity's endpoints of the other direction, in its order.
    others: Vec<MIDIEndpointRef>,
}

impl EntityOf {
    /// Returns what CoreMIDI says of the entity of `endpoint`, of
    /// `direction`, or `None` for an endpoint that belongs to no entity.
    fn read(endpoint: MIDIEndpointRef, direction: Direction) -> Option<EntityOf> {
        let mut entity: MIDIEntityRef = 0;
        // SAFETY: `entity` is a place for the result, which lives through
        // the call.
        let status = unsafe { MIDIEndpointGetEntity(endpoint, &raw mut entity) };
        if status != 0 || entity == 0 {
            return None;
        }
        let id = unique_id(entity).expect("an entity's unique id");
        let index = endpoints_of(entity, direction)
            .iter()
            .position(|&own| own == endpoint)?;
        let others = endpoints_of(entity, direction.other());
        Some(EntityOf { id, index, others })
    }
}

/// Returns the endpoints of `direction` that `entity` holds, in its order.
fn endpoints_of(entity: MIDIEntityRef, direction: Direction) -> Vec<MIDIEndpointRef> {
    // SAFETY: each call takes an entity, and an index below its count.
    unsafe {
        match direction {
            Direction::Input => (0..MIDIEntityGetNumberOfSources(entity))
                .map(|index| MIDIEntityGetSource(entity, index))
                .collect(),
            Direction::Output => (0..MIDIEntityGetNumberOfDestinations(entity))
                .map(|index| MIDIEntityGetDestination(entity, index))
                .collect(),
        }
    }
}

#[test]
#[ignore = "by hand: needs a device, or an IAC bus that a person turns on"]
fn each_device_keeps_its_entity_and_a_source_pairs_with_its_entitys_destination() {
    let devices = Devices::new();
    let endpoint = |device: &Device| {
        let found = super::find(device.direction(), device.id());
        found.expect("still listed").0
    };
    let mut paired = 0;
    for device in devices.all() {
        let read = EntityOf::read(endpoint(device), device.direction());
        let expected = read.as_ref().map(|read| Entity {
            id: read.id,
            index: read.index,
            others: read.others.len(),
        });
        assert_eq!(device.entity(), expected, "{}", device.id());
        let output = device.pair_among(devices.all());
        println!(
            "{} ({}) {expected:?} pairs with {:?} {:?}",
            device.name(),
            device.id(),
            output.map(Device::id),
            output.and_then(Device::entity),
        );
        let Some(read) =
            read.filter(|read| device.direction() == Direction::Input && !read.others.is_empty())
        else {
            continue;
        };
        // The source pairs with the destination at its index, or with the
        // last for a source past it, and with nothing when that destination
        // isn't listed.
        let partner = read.others[read.index.min(read.others.len() - 1)];
        let listed = devices.outputs().any(|output| endpoint(output) == partner);
        let expected = listed.then_some(partner);
        assert_eq!(output.map(endpoint), expected, "{}", device.id());
        paired += usize::from(listed);
    }
    assert!(paired > 0, "no source's partner in its entity is listed");
}
