//! Tests the backend against the sequencer itself, with clients of the
//! tests' own whose ports any app may subscribe to, as a keyboard's or a
//! synth's are.
//!
//! They need the sequencer, `/dev/snd/seq`, but no hardware. The USB card
//! test reads a sysfs tree that it writes itself. Besides what each device
//! plays and takes, they check that each packet names the slot of its
//! input, and that a send to one slot reaches that port alone.

use std::time::Duration;

use hapto_testkit::sync::wait_until;
use hapto_ump::Event;

use super::seq::{ANNOUNCE, Caps, Client, Incoming, Parser, Streams, Version};
use crate::backend_tests::{joined, listed, packets, read_slots_until, read_until, sysex};
use crate::{Device, Devices, Direction, Instant, inputs, outputs};

/// A test's own device, a client with one port that any app may subscribe
/// to, which leaves when it drops.
struct Fake {
    client: Client,
    parser: Parser,
    port: u8,
}

impl Fake {
    fn open(name: &str, caps: Caps, version: Version) -> Option<Fake> {
        let client = match Client::open(Streams::Duplex, version) {
            Ok(client) => client,
            Err(why) if version == Version::Legacy => {
                panic!("these tests need the ALSA sequencer, /dev/snd/seq: {why}")
            }
            Err(_) => return None,
        };
        let port = client.port(name, caps).expect("a port of the test's own");
        Some(Fake {
            client,
            parser: Parser::new().expect("a parser"),
            port,
        })
    }

    /// Opens a keyboard, whose port sends.
    fn keys(name: &str) -> Fake {
        Fake::open(name, Caps::READ | Caps::SUBS_READ, Version::Legacy).expect("a MIDI 1.0 client")
    }

    /// Opens a synth, whose port receives.
    fn synth(name: &str) -> Fake {
        Fake::open(name, Caps::WRITE | Caps::SUBS_WRITE, Version::Legacy)
            .expect("a MIDI 1.0 client")
    }

    /// Opens a MIDI 2.0 keyboard, if alsa-lib and the kernel speak UMP.
    fn midi2_keys(name: &str) -> Option<Fake> {
        Fake::open(name, Caps::READ | Caps::SUBS_READ, Version::UmpMidi2)
    }

    /// Sends `bytes`, splitting a SysEx into pieces as a card's port does.
    fn play(&mut self, bytes: &[u8]) {
        if bytes.first() == Some(&0xF0) {
            for piece in bytes.chunks(256) {
                self.client
                    .send_sysex(self.port, piece)
                    .expect("the sequencer takes it");
            }
        } else {
            self.client
                .send(&mut self.parser, self.port, bytes)
                .expect("the sequencer takes it");
        }
    }

    /// Returns the bytes that the port took, once `done` accepts them.
    fn heard(&mut self, done: impl Fn(&[u8]) -> bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        wait_until("the test's synth to hear it", || {
            bytes.extend(self.taken());
            done(&bytes)
        });
        bytes
    }

    /// Returns the bytes that the port took since the last call.
    fn taken(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.client.read(&mut self.parser, |incoming| {
            if let Incoming::Bytes(heard) = incoming {
                bytes.extend_from_slice(heard);
            }
        });
        bytes
    }
}

#[test]
fn a_subscribable_port_is_listed_in_each_direction_it_allows() {
    let _keys = Fake::keys("listed keys");
    let _synth = Fake::synth("listed synth");
    let keys = listed("listed keys", Direction::Input);
    assert!(keys.id().as_str().starts_with("in:"));
    assert!(keys.id().as_str().contains("listed keys"));
    listed("listed synth", Direction::Output);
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
fn the_apps_own_ports_are_never_listed() {
    let _keys = Fake::keys("hidden keys");
    let (mut inputs, _reader) = inputs(64);
    inputs
        .open(&listed("hidden keys", Direction::Input))
        .expect("the test's keys open");
    let devices = Devices::new();
    assert!(
        devices
            .all()
            .iter()
            .all(|device| !device.name().starts_with("in: ")),
        "{:?}",
        devices.all()
    );
}

#[test]
fn what_a_midi_1_device_plays_reaches_the_block_upgraded_on_group_1() {
    let mut keys = Fake::keys("upgraded keys");
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("upgraded keys", Direction::Input))
        .expect("the test's keys open");
    keys.play(&[0x90, 0x3C, 100]);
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
fn a_sysex_longer_than_a_page_reaches_the_block_whole() {
    let mut keys = Fake::keys("sysex keys");
    let (mut inputs, mut reader) = inputs(4096);
    inputs
        .open(&listed("sysex keys", Direction::Input))
        .expect("the test's keys open");
    let sent = sysex(6000);
    keys.play(&sent);
    let read = read_until(&mut reader, |read| joined(read).is_some());
    assert_eq!(joined(&read), Some(sent));
}

#[test]
fn a_sysex_sent_as_one_event_reaches_the_block_whole() {
    // As RtMidi and midir send one, however long.
    let mut keys = Fake::keys("one event keys");
    let (mut inputs, mut reader) = inputs(8192);
    inputs
        .open(&listed("one event keys", Direction::Input))
        .expect("the test's keys open");
    let sent = sysex(20_000);
    keys.client
        .send_sysex(keys.port, &sent)
        .expect("the sequencer takes it");
    let read = read_until(&mut reader, |read| joined(read).is_some());
    assert_eq!(joined(&read), Some(sent));
}

#[test]
fn only_its_device_reaches_an_input() {
    let mut keys = Fake::keys("guarded keys");
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("guarded keys", Direction::Input))
        .expect("the test's keys open");
    let mut other = Fake::keys("other keys");
    // The input's own port, which no list holds.
    let input = other
        .client
        .ports()
        .into_iter()
        .find(|entry| entry.name == "in: guarded keys")
        .expect("the input's port")
        .address;
    assert!(
        other.client.connect_to(other.port, input).is_err(),
        "no other app subscribes to it"
    );
    other
        .client
        .send_to(&mut other.parser, other.port, input, &[0x90, 0x40, 100])
        .expect("the sequencer takes it");
    keys.play(&[0x90, 0x3C, 100]);
    let key_60 = |event: &Event| event.words[0] == 0x4090_3C00;
    let read = read_until(&mut reader, |read| read.iter().any(key_60));
    assert!(read.iter().all(key_60), "{read:?}");
}

#[test]
fn a_midi_2_devices_packets_reach_the_block_unchanged_on_their_groups() {
    let Some(mut keys) = Fake::midi2_keys("midi 2 keys") else {
        eprintln!("skipped: this alsa-lib or kernel has no UMP");
        return;
    };
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("midi 2 keys", Direction::Input))
        .expect("the test's keys open");
    // MIDI 2.0 note-ons on group 4, keys 60 to 62, velocity 0xC800, sent at
    // once so the input reads them in one wake.
    let notes: Vec<[u32; 4]> = (0..3)
        .map(|key| [0x4390_3C00 + (key << 8), 0xC800_0000, 0, 0])
        .collect();
    for &words in &notes {
        keys.client
            .send_packet(keys.port, words)
            .expect("the sequencer takes it");
    }
    let read = read_until(&mut reader, |read| read.len() >= notes.len());
    assert_eq!(
        read.iter().map(|event| event.words).collect::<Vec<_>>(),
        notes
    );
}

#[test]
fn a_midi_2_device_is_heard_from_the_port_of_each_group() {
    // Its client has a port for the whole endpoint, which is the one listed,
    // and one for each group, which what comes on the group comes from.
    let endpoint = Caps::READ | Caps::SUBS_READ | Caps::UMP_ENDPOINT;
    let Some(keys) = Fake::open("MIDI 2.0", endpoint, Version::UmpMidi2) else {
        eprintln!("skipped: this alsa-lib or kernel has no UMP");
        return;
    };
    let mut keys = keys;
    let group = keys
        .client
        .port("Group 1", Caps::READ | Caps::SUBS_READ)
        .expect("a port of the test's own");
    let (mut inputs, mut reader) = inputs(1024);
    let name = super::seq::client_name().to_string_lossy();
    inputs
        .open(&listed(&name, Direction::Input))
        .expect("the test's keys open");
    let note = [0x4090_3C00, 0xC800_0000, 0, 0];
    keys.client
        .send_packet(group, note)
        .expect("the sequencer takes it");
    let read = read_until(&mut reader, |read| !read.is_empty());
    assert_eq!(read[0].words, note);
}

#[test]
fn a_midi_1_note_on_at_velocity_0_from_a_midi_2_app_ends_the_note() {
    let Some(mut keys) = Fake::midi2_keys("velocity 0 keys") else {
        eprintln!("skipped: this alsa-lib or kernel has no UMP");
        return;
    };
    let (mut inputs, mut reader) = inputs(1024);
    inputs
        .open(&listed("velocity 0 keys", Direction::Input))
        .expect("the test's keys open");
    // MIDI 1.0 in UMP: key 60 on, then on again at velocity 0.
    for note in [0x2090_3C64, 0x2090_3C00] {
        keys.client
            .send_packet(keys.port, [note, 0, 0, 0])
            .expect("the sequencer takes it");
    }
    let read = read_until(&mut reader, |read| read.len() >= 2);
    let statuses: Vec<u32> = read.iter().map(|event| event.words[0] >> 16).collect();
    assert_eq!(statuses, [0x4090, 0x4080], "a note-on, then a note-off");
}

#[test]
fn a_device_that_leaves_is_closed_at_the_tick() {
    let keys = Fake::keys("leaving keys");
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
fn a_key_that_is_down_as_its_keyboard_leaves_ends_without_a_tick() {
    let mut keys = Fake::keys("unplugged keys");
    let device = listed("unplugged keys", Direction::Input);
    let (mut inputs, mut reader) = inputs(64);
    inputs.open(&device).expect("the test's keys open");
    keys.play(&[0x90, 0x3C, 100]);
    read_until(&mut reader, |read| !read.is_empty());
    drop(keys);
    let read = read_until(&mut reader, |read| !read.is_empty());
    assert_eq!(read[0].words[0], 0x4080_3C00, "the note-off");
    assert_eq!(
        reader.dropped(),
        0,
        "the keyboard sent nothing that was lost"
    );
}

#[test]
fn a_key_whose_end_was_lost_ends_with_the_loss() {
    let mut keys = Fake::keys("overrun keys");
    let device = listed("overrun keys", Direction::Input);
    let (mut inputs, mut reader) = inputs(64);
    inputs.open(&device).expect("the test's keys open");
    keys.play(&[0x90, 0x3C, 100]);
    read_until(&mut reader, |read| !read.is_empty());
    // One event that is longer than the input's room, so the kernel drops
    // it and all that waits by the thread's next read, the note-off too.
    assert!(keys.client.send_sysex(keys.port, &sysex(60_000)).is_err());
    keys.play(&[0x80, 0x3C, 64]);
    let read = read_until(&mut reader, |read| !read.is_empty());
    assert_eq!(read[0].words[0], 0x4080_3C00, "the note-off");
    assert_eq!(reader.dropped(), 1);
}

#[test]
fn a_device_that_came_back_behind_an_overrun_counts_as_left() {
    let mut keys = Fake::keys("replugged keys");
    let device = keys
        .client
        .ports()
        .into_iter()
        .find(|entry| entry.name == "replugged keys")
        .expect("the test's keys")
        .address;

    let input = Client::open(Streams::Input, Version::Legacy).expect("a client");
    let own = input.port("in", Caps::WRITE | Caps::NO_EXPORT);
    let own = own.expect("a port of the test's own");
    let mut input = input.for_device(own, device);
    input.connect_from(own, ANNOUNCE).expect("the news");
    input.connect_from(own, device).expect("the keys");
    let mut parser = Parser::new().expect("a parser");
    let mut read = || {
        let (mut overran, mut left) = (false, false);
        input.read(&mut parser, |incoming| match incoming {
            Incoming::Overrun => overran = true,
            Incoming::Announced(change) => left |= change.ends(device),
            _ => {}
        });
        (overran, left)
    };
    // One event that is longer than the input's room.
    let mut overrun = || keys.client.send_sysex(keys.port, &[1; 60_000]).is_err();
    assert!(overrun());
    assert_eq!(read(), (true, false), "the keys are still connected");
    assert!(overrun());
    keys.client.delete_port(keys.port).expect("the keys leave");
    let back = keys
        .client
        .port("replugged keys", Caps::READ | Caps::SUBS_READ)
        .expect("a port of the test's own");
    assert_eq!(back, keys.port, "it comes back at the same address");
    assert_eq!(read(), (true, true));
}

#[test]
fn a_port_keeps_its_id_when_another_with_its_names_leaves() {
    // As two copies of one synth, or two keyboards of one serial number.
    let first = Fake::keys("twin keys");
    let mut second = Fake::keys("twin keys");
    let mut devices = Devices::new();
    let twins = |devices: &Devices| -> Vec<Device> {
        let twins = devices
            .inputs()
            .filter(|device| device.name() == "twin keys");
        twins.cloned().collect()
    };
    let before = twins(&devices);
    assert_eq!(before.len(), 2);
    let (mut inputs, mut reader) = inputs(64);
    inputs.open(&before[1]).expect("the second keys open");
    drop(first);
    devices.rescan();
    assert_eq!(twins(&devices), before[1..], "the second stays");
    second.play(&[0x90, 0x3C, 100]);
    read_until(&mut reader, |read| !read.is_empty());
    // The next one takes the place that is free.
    let _third = Fake::keys("twin keys");
    devices.rescan();
    let mut after = twins(&devices);
    after.sort_by(|a, b| a.id().cmp(b.id()));
    assert_eq!(after, before);
}

#[test]
fn a_device_that_comes_is_added_at_a_tick() {
    let mut devices = Devices::new();
    let _keys = Fake::keys("coming keys");
    wait_until("a tick to add the device that came", || {
        devices
            .tick()
            .added
            .iter()
            .any(|device| device.name() == "coming keys")
    });
}

#[test]
fn an_output_sends_a_long_sysex_whole_and_its_close_ends_the_note_it_left_on() {
    let mut synth = Fake::synth("played synth");
    let device = listed("played synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("the test's synth opens");
    let long = sysex(1000);
    let mut sent = vec![Event::new(0, [0x2090_3C64, 0, 0, 0])];
    sent.extend(packets(0, &long));
    writer.write(Instant::now(), 48_000.0, &sent);
    let expected: Vec<u8> = [0x90, 0x3C, 0x64].into_iter().chain(long).collect();
    let heard = synth.heard(|heard| heard.len() >= expected.len());
    assert_eq!(heard, expected);
    // The close ends key 60, which the output left on, with a note-off at
    // half velocity, and sends nothing else.
    assert!(outputs.close(device.id()));
    assert_eq!(synth.heard(|heard| heard.len() >= 3), [0x80, 0x3C, 0x40]);
    assert_eq!(synth.taken(), Vec::<u8>::new());
}

#[test]
fn a_burst_of_note_offs_reaches_a_synth_whose_room_is_the_kernels_own() {
    // Three times the 200 events that the kernel holds for an app that asks
    // for no more, past which it drops all that the app hasn't read.
    let mut synth = Fake::synth("burst synth");
    let device = listed("burst synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("the test's synth opens");
    let note_offs: Vec<Event> = (0..600)
        .map(|at| Event::new(0, [0x2080_0040 | (at % 128) << 8, 0, 0, 0]))
        .collect();
    writer.write(Instant::now(), 48_000.0, &note_offs);
    let heard = synth.heard(|heard| heard.len() >= 600 * 3);
    let keys: Vec<u8> = heard.chunks(3).map(|message| message[1]).collect();
    assert!(keys.iter().copied().eq((0..600).map(|at| (at % 128) as u8)));
}

#[test]
fn an_app_that_reads_ten_times_a_second_gets_every_message() {
    // Between two reads, each of these is more than the 200 events that the
    // kernel holds for the app.
    let mut synth = Fake::synth("slow synth");
    let device = listed("slow synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(4096);
    outputs.open(&device).expect("the test's synth opens");
    let notes: Vec<Event> = (0..300)
        .map(|at| Event::new(0, [0x2090_0040 | (at % 128) << 8, 0, 0, 0]))
        .collect();
    let long = packets(0, &sysex(12_000));
    let short: Vec<Event> = (0..150).flat_map(|_| packets(0, &sysex(8))).collect();
    for (events, bytes) in [(notes, 900), (long, 12_002), (short, 150 * 10)] {
        writer.write(Instant::now(), 48_000.0, &events);
        let mut heard = 0;
        let started = Instant::now();
        while heard < bytes && Instant::now().since(started) < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
            heard += synth.taken().len();
        }
        assert_eq!(heard, bytes);
    }
}

#[test]
fn a_dense_stream_reaches_an_app_on_time() {
    // A second of 3,000 messages a second, three times what a cable carries,
    // as ten fingers of MPE send.
    let mut synth = Fake::synth("dense synth");
    let device = listed("dense synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(4096);
    outputs.open(&device).expect("the test's synth opens");
    let bends: Vec<Event> = (0..3000)
        .map(|at| Event::new(at * 16, [0x20E0_0040, 0, 0, 0]))
        .collect();
    let start = Instant::now();
    writer.write(start, 48_000.0, &bends);
    synth.heard(|heard| heard.len() >= 3000 * 3);
    let took = Instant::now().since(start);
    assert!(took < std::time::Duration::from_millis(1500), "{took:?}");
}

#[test]
fn a_patch_of_4_000_bytes_reaches_an_app_as_one_event() {
    // A synth that takes each event for a whole SysEx needs it in one.
    let mut synth = Fake::synth("patched synth");
    let device = listed("patched synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("the test's synth opens");
    let patch = sysex(3998);
    writer.write(Instant::now(), 48_000.0, &packets(0, &patch));
    let mut events: Vec<Vec<u8>> = Vec::new();
    wait_until("the patch's end", || {
        synth.client.read(&mut synth.parser, |incoming| {
            if let Incoming::Bytes(bytes) = incoming {
                events.push(bytes.to_vec());
            }
        });
        events.iter().flatten().count() >= patch.len()
    });
    assert_eq!(events, [patch]);
}

#[test]
fn outputs_that_all_hang_close_in_the_time_of_one() {
    // Three programs that have hung and read nothing.
    let hung = [0, 1, 2].map(|at| Fake::synth(&format!("hung synth {at}")));
    let (mut outputs, mut writer) = outputs(1024);
    for at in 0..hung.len() {
        let device = listed(&format!("hung synth {at}"), Direction::Output);
        outputs.open(&device).expect("the test's synth opens");
    }
    // More than each has room for, so its close waits a second for some.
    let notes = [Event::new(0, [0x2090_3C64, 0, 0, 0]); 250];
    writer.write(Instant::now(), 48_000.0, &notes);
    std::thread::sleep(Duration::from_millis(200));
    let start = std::time::Instant::now();
    drop(outputs);
    let took = start.elapsed();
    assert!(took >= Duration::from_millis(900), "none hung: {took:?}");
    assert!(
        took < Duration::from_millis(1900),
        "one after another: {took:?}"
    );
}

#[test]
fn a_device_that_leaves_as_it_opens_does_not_open() {
    let keys = Fake::keys("restarting keys");
    let device = listed("restarting keys", Direction::Input);
    let synth = Fake::synth("restarting synth");
    let taker = listed("restarting synth", Direction::Output);
    let look = |device: &Device| super::find(device.direction(), device.id());
    let (keys_port, synth_port) = (look(&device), look(&taker));
    let (keys_port, synth_port) = (keys_port.expect("listed"), synth_port.expect("listed"));
    // Both quit after the look. The kernel gives a new client the lowest
    // free number, so the app's own often gets the number that it looks for,
    // and an input may subscribe to itself.
    drop((keys, synth));
    let opened = super::input::open_client(&keys_port, &device);
    assert!(opened.is_err());
    let opened = super::output::Line::open(&synth_port, &taker);
    assert!(opened.is_err());
}

#[test]
fn a_message_on_a_sysexs_group_drops_the_sysex_as_on_windows() {
    let mut synth = Fake::synth("cut synth");
    let device = listed("cut synth", Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("the test's synth opens");
    // A SysEx's start, a note on its group, then its end.
    let mut sent = packets(0, &sysex(12));
    sent.insert(1, Event::new(0, [0x2090_3C64, 0, 0, 0]));
    writer.write(Instant::now(), 48_000.0, &sent);
    assert_eq!(synth.heard(|heard| heard.len() >= 3), [0x90, 0x3C, 0x64]);
    wait_until("the SysEx to be dropped", || writer.dropped() > 0);
    assert_eq!(writer.dropped(), 1, "the SysEx, dropped and counted");
    assert_eq!(synth.taken(), Vec::<u8>::new(), "none of it went out");
}

#[test]
fn a_usb_card_is_keyed_by_its_serial_only_where_it_has_one() {
    let usb = std::env::temp_dir()
        .join("hapto-midi-devices-tests")
        .join(format!("usb-{}", std::process::id()))
        .join("1-2");
    let _ = std::fs::remove_dir_all(&usb);
    let interface = usb.join("1-2:1.0");
    std::fs::create_dir_all(&interface).expect("made");
    std::fs::write(usb.join("idVendor"), "258f\n").expect("written");
    std::fs::write(usb.join("idProduct"), "0b01\n").expect("written");
    assert_eq!(super::usb_key(&interface), None, "no serial");
    std::fs::write(usb.join("serial"), "\n").expect("written");
    assert_eq!(super::usb_key(&interface), None, "an empty serial");
    std::fs::write(usb.join("serial"), "109330573537\n").expect("written");
    assert_eq!(
        super::usb_key(&interface).as_deref(),
        Some("usb:258f:0b01:109330573537:1.0")
    );
    let _ = std::fs::remove_dir_all(&usb);
}

#[test]
fn a_key_holds_no_number_that_another_start_changes() {
    let names = "port:FLUID Synth (125):Synth input port (125:0)";
    assert_eq!(
        super::without_process(names, 125),
        "port:FLUID Synth (pid):Synth input port (pid:0)"
    );
    assert_eq!(
        super::without_process(names, 12),
        names,
        "a part of a number"
    );
    let path = |bus: &str| format!("/sys/devices/pci0/0000:00:14.0/usb{bus}/{bus}-1/{bus}-1.4:1.0");
    let [first, second] = ["1", "3"].map(|bus| super::without_bus(path(bus).as_ref()));
    assert_eq!(first, second, "another bus number");
    assert_eq!(first, "/sys/devices/pci0/0000:00:14.0/usb/1/1.4:1.0");
    let pci = "/sys/devices/pci0/0000:00:1b.0";
    assert_eq!(super::without_bus(pci.as_ref()), pci);
}

#[test]
fn each_packet_names_the_slot_of_the_device_that_it_came_from() {
    let mut first = Fake::keys("first slot keys");
    let mut second = Fake::keys("second slot keys");
    let devices = [
        listed("first slot keys", Direction::Input),
        listed("second slot keys", Direction::Input),
    ];
    let (mut inputs, mut reader) = inputs(1024);
    for device in &devices {
        inputs.open(device).expect("the test's keys open");
    }
    // Key 60 from the first device and key 62 from the second.
    first.play(&[0x90, 0x3C, 100]);
    second.play(&[0x90, 0x3E, 100]);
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
fn a_send_to_one_slot_reaches_that_port_alone() {
    let mut first = Fake::synth("first slot synth");
    let mut second = Fake::synth("second slot synth");
    let devices = [
        listed("first slot synth", Direction::Output),
        listed("second slot synth", Direction::Output),
    ];
    let (mut outputs, mut writer) = outputs(1024);
    for device in &devices {
        outputs.open(device).expect("the test's synth opens");
    }
    let slot = outputs.slot(devices[1].id()).expect("open");
    assert_eq!(outputs.device(slot), Some(&devices[1]));
    let note = |key: u32| Event::new(0, [0x2090_0064 | key << 8, 0, 0, 0]);
    writer.write_to(slot, Instant::now(), 48_000.0, &[note(0x3C)]);
    assert_eq!(second.heard(|heard| heard.len() >= 3), [0x90, 0x3C, 0x64]);
    // Then a note to every port. An output sends in order, so the first
    // port would take key 60 before key 62 if key 60 had gone to it.
    writer.write(Instant::now(), 48_000.0, &[note(0x3E)]);
    assert_eq!(first.heard(|heard| heard.len() >= 3), [0x90, 0x3E, 0x64]);
    assert_eq!(second.heard(|heard| heard.len() >= 3), [0x90, 0x3E, 0x64]);
}

#[test]
fn a_program_that_puts_its_process_in_its_names_keeps_its_id() {
    let process = std::process::id();
    // This test's thread opens the client, as a synth's MIDI thread does.
    let name = format!("Synth input port ({process}:0)");
    let _synth = Fake::synth(&name);
    let device = listed(&name, Direction::Output);
    let id = device.id().as_str();
    assert!(id.contains("(pid:0)"), "{id}");
    assert!(!id.contains(&process.to_string()), "{id}");
}

#[test]
fn a_synth_keeps_its_id_once_the_thread_that_opened_it_has_ended() {
    let name = format!("Worker synth ({}:0)", std::process::id());
    let (hand, handed) = std::sync::mpsc::channel();
    let (end, ends) = std::sync::mpsc::channel::<()>();
    let of = name.clone();
    let worker = std::thread::spawn(move || {
        // SAFETY: the call has no conditions.
        let number = unsafe { libc::gettid() };
        hand.send((Fake::synth(&of), number)).expect("the test");
        let _ = ends.recv();
    });
    let (_synth, number) = handed.recv().expect("the synth");
    let id = listed(&name, Direction::Output).id().clone();
    assert!(id.as_str().contains("(pid:0)"), "{id}");
    drop(end);
    worker.join().expect("the thread ends");
    wait_until("the thread's number to go", || {
        !std::path::Path::new(&format!("/proc/{number}/status")).exists()
    });
    assert_eq!(*listed(&name, Direction::Output).id(), id);
}
