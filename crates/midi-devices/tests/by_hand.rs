//! By-hand tests of the computer's own MIDI devices, ignored because each
//! needs a device and a person.
//!
//! Run them with `cargo test -p hapto-midi-devices --test by_hand --
//! --ignored --nocapture --test-threads 1`, with a test's name after
//! `--ignored` to run only that one.
//!
//! The replug and unplug tests use the device whose name contains
//! `HAPTO_DEVICE`, or if that is unset, the first that is not the system's
//! synth.
//!
//! The tests that read back what they sent need a loopback port, which
//! brings what is sent to its output back in at an input. The output's name
//! starts with `HAPTO_LOOPBACK`, or if that is unset, with `loopMIDI` on
//! Windows, a port loopMIDI adds, with `IAC Driver` on macOS, a bus that a
//! person turns on in Audio MIDI Setup, and with `Midi Through` on Linux, the
//! kernel's own. The input's starts with `HAPTO_LOOPBACK_IN`, or with the
//! output's if that is unset. For Windows MIDI Services' own pair, they are
//! `Default App Loopback (A)` and `Default App Loopback (B)`. These tests make
//! no sound and need no person, so they can run on any machine that has the
//! port.
//!
//! The endpoint test stands in for a DAW on another app's MIDI 2.0 endpoint,
//! whose name is `HAPTO_ENDPOINT`, or `Hapto MIDI Probe` if that is unset. It
//! prints the endpoint's UMP Stream notifications and the plugin's MIDI-CI
//! replies, and checks that a Profile Inquiry lists a profile.

use std::thread;
use std::time::Duration;

use hapto_midi_devices::{
    Changes, Device, Devices, Direction, Inputs, Instant, MAX_INPUTS, MAX_OUTPUTS, Outputs, inputs,
    outputs,
};
use hapto_ump::{ChannelMessage, Event, EventList, SysEx7, SysExJoin};

/// Returns whether `device` is Windows' own synth, which plays what it is
/// sent through the speakers. WinMM and Windows MIDI Services name it
/// differently.
fn is_synth(device: &Device) -> bool {
    matches!(
        device.name(),
        "Microsoft GS Wavetable Synth" | "General MIDI Synth"
    )
}

/// The start of a loopback port's name, which `HAPTO_LOOPBACK` overrides.
const LOOPBACK: &str = if cfg!(windows) {
    "loopMIDI"
} else if cfg!(target_os = "macos") {
    "IAC Driver"
} else {
    "Midi Through"
};

#[test]
#[ignore = "by hand: lists the computer's MIDI devices"]
fn every_device_the_system_lists_shows_its_name_and_direction() {
    for device in Devices::new().all() {
        println!(
            "{:?}: {} ({})",
            device.direction(),
            device.name(),
            device.id().as_str()
        );
    }
}

#[test]
#[ignore = "by hand: lists each input with the output that pairs with it"]
fn every_input_shows_the_output_that_pairs_with_it() {
    let devices = Devices::new();
    let named = |device: &Device| format!("{} ({})", device.name(), device.id());
    for input in devices.inputs() {
        match input.pair_among(devices.all()) {
            Some(output) => println!("{} pairs with {}", named(input), named(output)),
            None => println!("{} pairs with no output", named(input)),
        }
    }
}

#[test]
#[ignore = "by hand: plays a chord on the system's synth, through the speakers"]
fn a_chord_and_a_sysex_go_out_each_at_its_time() {
    let devices = Devices::new();
    let synth = devices.outputs().find(|device| is_synth(device));
    let pair = loopback(&devices);
    if synth.is_none() && pair.is_none() {
        println!("no synth and no loopback port here");
        return;
    }
    let (mut inputs, mut reader) = inputs(1024);
    let (mut outputs, mut writer) = outputs(64);
    for device in synth.into_iter().chain(pair.map(|(out, _)| out)) {
        outputs.open(device).expect("the output opens");
    }
    if let Some((_, back)) = pair {
        inputs.open(back).expect("the loopback's input opens");
    }
    // General MIDI on, then C, E and G a quarter second apart, held until one
    // second, in one second-long block at 1 kHz, written the moment the
    // outputs opened.
    let on = |frame: u32, key: u32| Event::new(frame, [0x4090_0000 | key << 8, 0xC000_0000, 0, 0]);
    let off = |frame: u32, key: u32| Event::new(frame, [0x4080_0000 | key << 8, 0, 0, 0]);
    let block = [
        Event::new(0, [0x3004_7E7F, 0x0901_0000, 0, 0]),
        on(0, 60),
        on(250, 64),
        on(500, 67),
        off(1000, 60),
        off(1000, 64),
        off(1000, 67),
    ];
    let started = Instant::now();
    writer.write(started, 1_000.0, &block);
    let came = read_for(&mut reader, Duration::from_millis(1300));
    assert_eq!((writer.dropped(), writer.untranslated()), (0, 0));
    if pair.is_none() {
        println!("no loopback port here, so only the speakers tell");
        return;
    }
    // What came back, each note-on and note-off by when it came, the SysEx
    // first.
    let notes: Vec<(u64, &str, u8)> = came
        .iter()
        .filter_map(|(at, event)| {
            let millis = at.since(started).as_millis() as u64;
            match event.channel_voice()?.message {
                ChannelMessage::NoteOn { note, .. } => Some((millis, "on", note)),
                ChannelMessage::NoteOff { note, .. } => Some((millis, "off", note)),
                _ => None,
            }
        })
        .collect();
    println!("came back: {notes:?}");
    assert!(
        came.first()
            .is_some_and(|(_, event)| event.sysex7().is_some()),
        "the SysEx first"
    );
    let expected = [
        (0, "on", 60),
        (250, "on", 64),
        (500, "on", 67),
        (1000, "off", 60),
        (1000, "off", 64),
        (1000, "off", 67),
    ];
    assert_eq!(notes.len(), expected.len(), "{notes:?}");
    for (&(millis, kind, note), (due, want_kind, want_note)) in notes.iter().zip(expected) {
        assert_eq!((kind, note), (want_kind, want_note));
        // A block late on the way back in, at most.
        assert!(
            millis.abs_diff(due) <= 60,
            "{kind} {note} at {millis} ms, due {due}"
        );
    }
    assert!(outputs.close(pair.map(|(out, _)| out.id()).expect("a loopback")));
}

#[test]
#[ignore = "by hand: opens every output and tells it to stop every note"]
fn every_output_opens_takes_all_notes_off_and_closes() {
    let devices = Devices::new();
    let (mut outputs, mut writer) = outputs(64);
    for device in devices.outputs() {
        match outputs.open(device) {
            Ok(()) => println!("sending to {}", device.name()),
            Err(why) => println!("{}: {why}", device.name()),
        }
    }
    let (mut inputs, mut reader) = inputs(1024);
    let pair = loopback(&devices);
    if let Some((_, back)) = pair {
        inputs.open(back).expect("the loopback's input opens");
    }
    // All notes off (controller 123) on the first channel, written the moment
    // the outputs opened.
    writer.write(
        Instant::now(),
        48_000.0,
        &[Event::new(0, [0x40B0_7B00, 0, 0, 0])],
    );
    let came = read_for(&mut reader, Duration::from_millis(100));
    assert_eq!((writer.dropped(), writer.untranslated()), (0, 0));
    if pair.is_some() {
        let all_notes_off = came.iter().filter(|(_, event)| {
            matches!(
                event.channel_voice().map(|voice| voice.message),
                Some(ChannelMessage::ControlChange {
                    controller: 123,
                    ..
                })
            )
        });
        assert_eq!(
            all_notes_off.count(),
            1,
            "it came back through the loopback"
        );
    } else {
        println!("no loopback port here, so nothing tells that it arrived");
    }
    let open: Vec<_> = outputs
        .devices()
        .map(|device| device.id().clone())
        .collect();
    for id in &open {
        assert!(outputs.close(id));
    }
    assert_eq!(outputs.devices().count(), 0);
}

#[test]
#[ignore = "by hand: play keys on a keyboard within five seconds"]
fn what_is_played_on_every_input_reaches_a_block() {
    let devices = Devices::new();
    let (mut inputs, mut reader) = inputs(1024);
    for device in devices.inputs() {
        match inputs.open(device) {
            Ok(()) => println!("reading {}", device.name()),
            Err(why) => println!("{}: {why}", device.name()),
        }
    }
    println!("play a few keys now");
    let mut heard = Vec::new();
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(100));
        let mut block = EventList::with_capacity(256);
        reader.read(Instant::now(), 4800, &mut block);
        heard.extend(block.as_slice().iter().map(|event| event.words[0]));
    }
    for words in &heard {
        println!("{words:08X}");
    }
    assert_eq!(reader.dropped(), 0);
}

/// Returns the loopback port's output and its input, if the computer has
/// them, as the file's doc names them.
fn loopback(devices: &Devices) -> Option<(&Device, &Device)> {
    let out_name = std::env::var("HAPTO_LOOPBACK").unwrap_or_else(|_| LOOPBACK.to_owned());
    let in_name = std::env::var("HAPTO_LOOPBACK_IN").unwrap_or_else(|_| out_name.clone());
    let out = devices
        .outputs()
        .find(|device| device.name().starts_with(&out_name))?;
    let back = devices
        .inputs()
        .find(|device| device.name().starts_with(&in_name))?;
    Some((out, back))
}

/// Reads blocks of 10 ms from `reader` for `time`, as an audio thread
/// would, and returns each message with when its block ended.
fn read_for(
    reader: &mut hapto_midi_devices::InputsReader,
    time: Duration,
) -> Vec<(Instant, Event)> {
    let mut came = Vec::new();
    let mut block = EventList::with_capacity(8192);
    for _ in 0..time.as_millis().div_ceil(10) {
        thread::sleep(Duration::from_millis(10));
        let now = Instant::now();
        block.clear();
        reader.read(now, 480, &mut block);
        // A message at frame f of 480 came f / 48 ms before the block's end.
        came.extend(block.as_slice().iter().map(|event| {
            let back = Duration::from_micros(u64::from(480 - event.offset.min(480)) * 1000 / 48);
            (
                Instant::from_nanos(now.nanos().saturating_sub(back.as_nanos() as u64)),
                *event,
            )
        }));
    }
    came
}

/// Returns the device in `listed` whose name contains `HAPTO_DEVICE`, or if
/// that is unset, the first that is not the system's synth.
fn chosen<'a>(mut listed: impl Iterator<Item = &'a Device>) -> Option<&'a Device> {
    match std::env::var("HAPTO_DEVICE") {
        Ok(part) => listed.find(|device| device.name().contains(&part)),
        Err(_) => listed.find(|device| !is_synth(device)),
    }
}

/// Returns `length` bytes of SysEx with the non-commercial id (0x7D), which
/// belongs to no manufacturer, and its packets as events at frame 0.
fn long_sysex(length: usize) -> (Vec<u8>, Vec<Event>) {
    let data: Vec<u8> = std::iter::once(0x7D)
        .chain((1..length).map(|index| (index % 0x7F) as u8))
        .collect();
    let mut events = Vec::new();
    SysEx7::packets(0, &data, |words| events.push(Event::new(0, words)));
    (data, events)
}

/// Ticks the list about 60 times a second, as an app's main thread does,
/// and passes the changes to `each` until it returns `true`.
///
/// # Panics
///
/// After `limit`, naming `waiting_for`.
fn tick_until(
    devices: &mut Devices,
    limit: Duration,
    waiting_for: &str,
    mut each: impl FnMut(&Changes) -> bool,
) {
    let start = std::time::Instant::now();
    loop {
        if each(&devices.tick()) {
            return;
        }
        assert!(start.elapsed() < limit, "no {waiting_for} within {limit:?}");
        thread::sleep(Duration::from_millis(16));
    }
}

/// Opens the device called `name` in every direction that the list has.
fn open_both(devices: &Devices, name: &str, inputs: &mut Inputs, outputs: &mut Outputs) {
    for device in devices.all().iter().filter(|device| device.name() == name) {
        let opened = match device.direction() {
            Direction::Input => inputs.open(device),
            Direction::Output => outputs.open(device),
        };
        assert_eq!(opened, Ok(()), "{name} opens");
    }
}

#[test]
#[ignore = "by hand: unplug and plug in a USB MIDI device 17 times, then play a few keys"]
fn a_device_replugged_past_the_slots_opens_every_time_and_still_reads() {
    let mut devices = Devices::new();
    let Some(name) = chosen(devices.inputs()).map(|device| device.name().to_owned()) else {
        println!("no input to replug here");
        return;
    };
    let (mut inputs, mut reader) = inputs(1024);
    let (mut outputs, _writer) = outputs(64);
    open_both(&devices, &name, &mut inputs, &mut outputs);
    // One more replug than there are slots, so each takes a slot that a device
    // left.
    let replugs = MAX_INPUTS.max(MAX_OUTPUTS) + 1;
    for round in 1..=replugs {
        println!("{round} of {replugs}: unplug {name}");
        tick_until(&mut devices, Duration::from_secs(60), "unplug", |changes| {
            for device in &changes.removed {
                inputs.close(device.id());
                outputs.close(device.id());
            }
            // A device found gone while it was read is closed here too.
            inputs.tick();
            outputs.tick();
            changes.removed.iter().any(|device| device.name() == name)
        });
        assert_eq!(inputs.devices().count(), 0, "nothing open once it went");
        println!("  and plug it back in");
        tick_until(
            &mut devices,
            Duration::from_secs(60),
            "plug-in",
            |changes| changes.added.iter().any(|device| device.name() == name),
        );
        open_both(&devices, &name, &mut inputs, &mut outputs);
    }
    println!("play a few keys on {name} now");
    let mut heard = 0;
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(100));
        let mut block = EventList::with_capacity(256);
        reader.read(Instant::now(), 4800, &mut block);
        heard += block.as_slice().len();
    }
    assert!(
        heard > 0,
        "the keys reached a block after {replugs} replugs"
    );
    assert_eq!(reader.dropped(), 0);
}

#[test]
#[ignore = "by hand: needs a loopback port, which brings a SysEx sent to it back in"]
fn a_sysex_that_the_inputs_room_holds_comes_in_whole() {
    let devices = Devices::new();
    let Some((out, back)) = loopback(&devices) else {
        println!("no loopback port here: add one, or name Windows MIDI Services' pair");
        return;
    };
    // Room for 1024 packets, six bytes each, holds the 4 KiB SysEx whole,
    // with room to spare for a device's next buffer of it, so it waits for
    // its end and comes in as one message.
    let (mut inputs, mut reader) = inputs(1024);
    let (mut outputs, mut writer) = outputs(2 * 2048);
    inputs.open(back).expect("the loopback's input opens");
    outputs.open(out).expect("the loopback's output opens");
    let (sent, events) = long_sysex(4 * 1024);
    writer.write(Instant::now(), 48_000.0, &events);
    // Reads blocks of 10 ms, as an audio thread does, for up to 10 s. On
    // Linux the SysEx goes out at a MIDI cable's pace, which takes under a
    // second for this one.
    let mut join = SysExJoin::with_room(64 * 1024);
    let mut came = None;
    for _ in 0..1000 {
        thread::sleep(Duration::from_millis(10));
        let mut block = EventList::with_capacity(8192);
        reader.read(Instant::now(), 480, &mut block);
        for event in block.as_slice() {
            let joined = join.push(event);
            assert_eq!(joined.dropped, 0, "no part of it dropped");
            if let Some(whole) = joined.whole {
                came = Some(whole.data().to_vec());
            }
        }
        if came.is_some() {
            break;
        }
    }
    let came = came.expect("the SysEx came back within ten seconds");
    assert_eq!(came.len(), sent.len());
    assert!(came == sent, "byte for byte");
    assert_eq!(
        (reader.dropped(), writer.dropped(), writer.untranslated()),
        (0, 0, 0)
    );
}

#[test]
#[ignore = "by hand: needs a loopback port, which brings what is sent to it back in"]
fn an_outputs_close_ends_the_notes_it_held_at_its_device() {
    let devices = Devices::new();
    let Some((out, back)) = loopback(&devices) else {
        println!("no loopback port here: add one, or name Windows MIDI Services' pair");
        return;
    };
    let (mut inputs, mut reader) = inputs(1024);
    let (mut outputs, mut writer) = outputs(2 * 2048);
    inputs.open(back).expect("the loopback's input opens");
    outputs.open(out).expect("the loopback's output opens");
    // A note and the damper, held down as the output closes.
    let held = [
        Event::new(0, [0x4090_3C00, 0xC000_0000, 0, 0]),
        Event::new(0, [0x40B0_4000, u32::MAX, 0, 0]),
    ];
    writer.write(Instant::now(), 48_000.0, &held);
    let mut came = read_for(&mut reader, Duration::from_millis(100));
    assert!(outputs.close(out.id()));
    came.extend(read_for(&mut reader, Duration::from_millis(100)));
    let messages: Vec<String> = came
        .iter()
        .filter_map(|(_, event)| match event.channel_voice()?.message {
            ChannelMessage::NoteOn { note, .. } => Some(format!("on {note}")),
            ChannelMessage::NoteOff { note, .. } => Some(format!("off {note}")),
            ChannelMessage::ControlChange { controller, value } => Some(format!(
                "cc {controller} {}",
                if value > 0 { "down" } else { "up" }
            )),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["on 60", "cc 64 down", "off 60", "cc 64 up"]);
}

#[test]
#[ignore = "by hand: needs a loopback port, which brings what is sent to it back in"]
fn an_inputs_close_ends_the_notes_that_its_device_held() {
    let devices = Devices::new();
    let Some((out, back)) = loopback(&devices) else {
        println!("no loopback port here: add one, or name Windows MIDI Services' pair");
        return;
    };
    let (mut inputs, mut reader) = inputs(1024);
    let (mut outputs, mut writer) = outputs(2 * 2048);
    inputs.open(back).expect("the loopback's input opens");
    outputs.open(out).expect("the loopback's output opens");
    // A key held at the input's device as the input closes, as a keyboard
    // unplugged with a key down.
    writer.write(
        Instant::now(),
        48_000.0,
        &[Event::new(0, [0x4090_3E00, 0xC000_0000, 0, 0])],
    );
    let mut came = read_for(&mut reader, Duration::from_millis(100));
    assert!(inputs.close(back.id()));
    came.extend(read_for(&mut reader, Duration::from_millis(50)));
    let notes: Vec<(bool, u8)> = came
        .iter()
        .filter_map(|(_, event)| match event.channel_voice()?.message {
            ChannelMessage::NoteOn { note, .. } => Some((true, note)),
            ChannelMessage::NoteOff { note, .. } => Some((false, note)),
            _ => None,
        })
        .collect();
    assert_eq!(notes, [(true, 62), (false, 62)], "the close ended the note");
    assert!(outputs.close(out.id()));
}

#[test]
#[ignore = "by hand: needs a loopback port, which brings what is sent to it back in, and another output"]
fn a_packet_names_its_input_and_a_send_to_one_slot_reaches_that_output_alone() {
    let devices = Devices::new();
    let Some((out, back)) = loopback(&devices) else {
        println!("no loopback port here: add one, or name Windows MIDI Services' pair");
        return;
    };
    let (mut inputs, mut reader) = inputs(1024);
    let (mut outputs, mut writer) = outputs(2 * 2048);
    inputs.open(back).expect("the loopback's input opens");
    outputs.open(out).expect("the loopback's output opens");
    // Another output, which the loopback doesn't bring back.
    let other = devices
        .outputs()
        .filter(|device| device.id() != out.id())
        .find(|device| outputs.open(device).is_ok());
    // A song select, which no synth plays, for each output, the other's
    // first.
    let song = |number: u32| [Event::new(0, [0x10F3_0000 | number << 8, 0, 0, 0])];
    if let Some(other) = other {
        let slot = outputs.slot(other.id()).expect("open");
        writer.write_to(slot, Instant::now(), 48_000.0, &song(1));
    }
    let slot = outputs.slot(out.id()).expect("open");
    writer.write_to(slot, Instant::now(), 48_000.0, &song(2));
    let mut came = Vec::new();
    let mut block = EventList::with_capacity(8192);
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(10));
        block.clear();
        let mut runs = Vec::new();
        reader.read_with_slots(Instant::now(), 480, &mut block, |slot, count| {
            runs.push((slot, count));
        });
        let mut events = block.as_slice().iter();
        for (slot, count) in runs {
            came.extend(
                events
                    .by_ref()
                    .take(count)
                    .map(|event| (slot, event.words[0])),
            );
        }
    }
    let input = inputs.slot(back.id()).expect("open");
    match other {
        Some(other) => println!("the other output: {}", other.name()),
        None => println!(
            "skipped in part: no other output opens here, so only the slot of \
             what came back is checked, not that a send to one slot reaches \
             that output alone"
        ),
    }
    assert_eq!(came, [(input, 0x10F3_0200)], "the loopback's song alone");
}

/// Returns a note-on and a note-off for each of the eight keys from middle C
/// up, at frame 0.
fn notes() -> Vec<Event> {
    (60..68)
        .flat_map(|key: u32| {
            [
                Event::new(0, [0x4090_0000 | key << 8, 0x8000_0000, 0, 0]),
                Event::new(0, [0x4080_0000 | key << 8, 0, 0, 0]),
            ]
        })
        .collect()
}

/// Sends notes, not SysEx, while the device leaves, because short messages
/// are safe.
///
/// With Windows 10's WDM driver, unplugging a device during a long SysEx
/// leaves the send stuck in the driver, and the next read of the device
/// list waits a second behind it, as the open note on `Outputs` says.
#[test]
#[ignore = "by hand: unplug a USB MIDI device while notes go out to it, then plug it in"]
fn a_device_unplugged_while_notes_go_out_closes_at_once_and_opens_again() {
    let mut devices = Devices::new();
    let Some(device) = chosen(devices.outputs()).cloned() else {
        println!("no output to unplug here");
        return;
    };
    let name = device.name().to_owned();
    let (mut outputs, mut writer) = outputs(16384);
    outputs.open(&device).expect("it opens");
    let notes = notes();
    println!("unplug {name} within twenty seconds: notes go out to it meanwhile");
    let mut closed_in = None;
    tick_until(&mut devices, Duration::from_secs(20), "unplug", |changes| {
        writer.write(Instant::now(), 48_000.0, &notes);
        let closing = std::time::Instant::now();
        let left = !outputs.tick().is_empty();
        let removed = changes.removed.iter().any(|gone| gone.id() == device.id());
        if removed {
            outputs.close(device.id());
        }
        if left || removed {
            closed_in = Some(closing.elapsed());
        }
        left || removed
    });
    let closed_in = closed_in.expect("it closed");
    println!("closed in {closed_in:?}");
    assert!(closed_in < Duration::from_secs(2), "a close does not wait");
    assert_eq!(outputs.devices().count(), 0);
    println!("now plug {name} back in");
    tick_until(
        &mut devices,
        Duration::from_secs(60),
        "plug-in",
        |changes| changes.added.iter().any(|came| came.name() == name),
    );
    let again = devices
        .outputs()
        .find(|came| came.name() == name)
        .expect("listed again");
    assert_eq!(outputs.open(again), Ok(()), "it opens again");
    let dropped = writer.dropped();
    writer.write(Instant::now(), 48_000.0, &notes);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(writer.dropped(), dropped, "notes go out again");
    assert!(outputs.close(again.id()));
}

/// Returns a line for the UMP Stream message `words`, or `None` for any other
/// message: the notifications that an endpoint sends, decoded, and the rest
/// as words.
fn stream_line(words: [u32; 4]) -> Option<String> {
    let [first, second, third, fourth] = words;
    if first >> 28 != 0xF {
        return None;
    }
    let status = first >> 16 & 0x3FF;
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_be_bytes()).collect();
    let text = |from: usize| -> String {
        String::from_utf8_lossy(&bytes[from..])
            .trim_end_matches('\0')
            .to_owned()
    };
    Some(match status {
        0x001 => format!(
            "endpoint info: UMP {}.{}, {} function blocks{}, MIDI 2.0 {}, MIDI 1.0 {}",
            first >> 8 & 0xFF,
            first & 0xFF,
            second >> 24 & 0x7F,
            if second >> 31 == 1 { ", static" } else { "" },
            second >> 9 & 1 == 1,
            second >> 8 & 1 == 1,
        ),
        0x002 => format!(
            "device identity: manufacturer {:06X}, family {:02X} {:02X}, model {:02X} {:02X}, \
             revision {fourth:08X}",
            second & 0x00FF_FFFF,
            third >> 24,
            third >> 16 & 0xFF,
            third >> 8 & 0xFF,
            third & 0xFF,
        ),
        0x003 => format!("name, part: {:?}", text(2)),
        0x004 => format!("product instance id, part: {:?}", text(2)),
        0x006 => format!(
            "stream configuration: protocol {}, timestamps {}",
            first >> 8 & 0xFF,
            first & 0b11
        ),
        0x011 => format!(
            "function block {}: active {}, direction {}, first group {}, {} groups, MIDI-CI \
             version {}",
            first >> 8 & 0x7F,
            first >> 15 & 1 == 1,
            first & 0b11,
            (second >> 24) + 1,
            second >> 16 & 0xFF,
            second >> 8 & 0xFF,
        ),
        0x012 => format!(
            "function block {} name, part: {:?}",
            first >> 8 & 0xFF,
            text(3)
        ),
        _ => format!("stream message {words:08X?}"),
    })
}

#[test]
#[ignore = "by hand: needs another app's MIDI 2.0 endpoint, such as the MIDI probe's, named in HAPTO_ENDPOINT"]
fn another_apps_endpoint_declares_itself_and_lists_its_profiles() {
    use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};

    let name = std::env::var("HAPTO_ENDPOINT").unwrap_or_else(|_| "Hapto MIDI Probe".to_owned());
    // Through Windows MIDI Services on Windows, because WinMM carries no UMP
    // Stream message.
    let devices = if cfg!(windows) {
        Devices::with_api(hapto_midi_devices::MidiApi::WindowsMidiServices)
            .expect("Windows MIDI Services opens")
    } else {
        Devices::new()
    };
    let (mut ins, mut reader) = inputs(4096);
    let (mut outs, mut writer) = outputs(4096);
    open_both(&devices, &name, &mut ins, &mut outs);
    assert_eq!(ins.devices().count(), 1, "{name} is listed as an input");
    assert_eq!(outs.devices().count(), 1, "{name} is listed as an output");
    let send = |writer: &mut hapto_midi_devices::OutputsWriter, events: &[Event]| {
        writer.write(Instant::now(), 48_000.0, events);
    };
    // Every notification of an Endpoint Discovery and of every block. The
    // crate's outputs send MIDI 1.0 on macOS, which carries no UMP Stream
    // message, so they go out there through a MIDI 2.0 port of the test's
    // own.
    let discoveries = [[0xF000_0101, 0x1F, 0, 0], [0xF010_FF03, 0, 0, 0]];
    #[cfg(target_os = "macos")]
    {
        let ump = ump_out::UmpOut::to(&name);
        for words in discoveries {
            ump.send(&words);
        }
    }
    #[cfg(not(target_os = "macos"))]
    send(&mut writer, &discoveries.map(|words| Event::new(0, words)));
    let stream: Vec<String> = read_for(&mut reader, Duration::from_secs(1))
        .into_iter()
        .filter_map(|(_, event)| stream_line(event.words))
        .collect();
    for line in &stream {
        println!("{line}");
    }
    assert!(
        stream.iter().any(|line| line.starts_with("endpoint info")),
        "{name} replies to an Endpoint Discovery"
    );
    // MIDI-CI: a Discovery, then a Profile Inquiry for the whole block.
    let me = Muid::new(0x0012_3456).expect("28 bits");
    let packets = |to: Muid, address: Address, body: Body<'_>| {
        let mut bytes = Vec::new();
        Message::new(0, address, me, to, body)
            .write(&mut bytes)
            .expect("a message");
        let mut events = Vec::new();
        SysEx7::packets(0, &bytes, |words| events.push(Event::new(0, words)));
        events
    };
    let mut join = SysExJoin::with_room(4096);
    let mut replies = |reader: &mut hapto_midi_devices::InputsReader| -> Vec<Vec<u8>> {
        read_for(reader, Duration::from_secs(1))
            .into_iter()
            .filter_map(|(_, event)| join.push(&event).whole.map(|whole| whole.data().to_vec()))
            .collect()
    };
    let discovery = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    send(
        &mut writer,
        &packets(
            Muid::BROADCAST,
            Address::FunctionBlock,
            Body::Discovery(discovery),
        ),
    );
    let mut found = None;
    for bytes in replies(&mut reader) {
        if let Ok(message) = Message::read(0, &bytes) {
            println!("MIDI-CI: {message:?}");
            if matches!(message.body, Body::DiscoveryReply { .. }) && message.destination == me {
                found = Some(message.source);
            }
        }
    }
    let plugin = found.expect("a reply to the Discovery");
    send(
        &mut writer,
        &packets(plugin, Address::FunctionBlock, Body::ProfileInquiry),
    );
    let mut profiles = 0;
    for bytes in replies(&mut reader) {
        if let Ok(message) = Message::read(0, &bytes)
            && let Body::ProfileReply { enabled, disabled } = message.body
        {
            for profile in enabled.iter() {
                println!("profile on at {:?}: {profile:?}", message.address);
                profiles += 1;
            }
            for profile in disabled.iter() {
                println!("profile off at {:?}: {profile:?}", message.address);
                profiles += 1;
            }
        }
    }
    assert!(profiles > 0, "{name} lists a profile");
}

/// A MIDI 2.0 output of the test's own on CoreMIDI, which sends UMP as it
/// is, UMP Stream messages included.
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "CoreMIDI's C API, whose every call is unsafe, for what the crate's outputs don't send on macOS"
)]
mod ump_out {
    use std::ptr::{self, NonNull};

    use objc2_core_foundation::{CFRetained, CFString};
    use objc2_core_midi::{
        MIDIClientCreateWithBlock, MIDIClientRef, MIDIEndpointRef, MIDIGetDestination,
        MIDIGetNumberOfDestinations, MIDIObjectGetStringProperty, MIDIOutputPortCreate,
        MIDIPortRef, MIDIProtocolID, MIDISendEventList, kMIDIPropertyDisplayName,
        kMIDIPropertyName,
    };

    /// A port of a client of the test's own, and the destination that it
    /// sends to.
    pub(super) struct UmpOut {
        port: MIDIPortRef,
        destination: MIDIEndpointRef,
    }

    impl UmpOut {
        /// Returns an output to the destination named `name`. The crate's
        /// own client must come first, as the test's list makes it.
        pub(super) fn to(name: &str) -> UmpOut {
            let mut client: MIDIClientRef = 0;
            // SAFETY: the name lives through the call, no block is given, and
            // `client` is a place for the result.
            let status = unsafe {
                MIDIClientCreateWithBlock(
                    &CFString::from_str("Hapto by-hand initiator"),
                    NonNull::from(&mut client),
                    ptr::null_mut(),
                )
            };
            assert_eq!(status, 0, "a CoreMIDI client");
            let mut port: MIDIPortRef = 0;
            // SAFETY: the client is the test's own, the name lives through
            // the call, and `port` is a place for the result.
            let status = unsafe {
                MIDIOutputPortCreate(
                    client,
                    &CFString::from_str("UMP out"),
                    NonNull::from(&mut port),
                )
            };
            assert_eq!(status, 0, "a CoreMIDI output port");
            // SAFETY: the call takes nothing.
            let count = unsafe { MIDIGetNumberOfDestinations() };
            let destination = (0..count)
                // SAFETY: the call takes an index, and one whose destination
                // went since the count returns 0.
                .map(|index| unsafe { MIDIGetDestination(index) })
                .find(|&destination| named(destination).iter().any(|named| named == name))
                .unwrap_or_else(|| panic!("CoreMIDI lists no destination named {name}"));
            UmpOut { port, destination }
        }

        /// Sends `words`, one whole message, now, in a MIDI 2.0 list.
        pub(super) fn send(&self, words: &[u32]) {
            // The list's protocol and its one packet, whose stamp of two
            // words is 0, which is now, and its count of words.
            let mut list = vec![
                MIDIProtocolID::Protocol_2_0.0.cast_unsigned(),
                1,
                0,
                0,
                u32::try_from(words.len()).expect("a short message"),
            ];
            list.extend_from_slice(words);
            // SAFETY: the list is whole, laid out as CoreMIDI's packed list
            // of four-byte words, and lives through the call, which reads it
            // and keeps no pointer to it.
            let status = unsafe {
                MIDISendEventList(
                    self.port,
                    self.destination,
                    NonNull::from(&mut list[0]).cast(),
                )
            };
            assert_eq!(status, 0, "CoreMIDI sends the message");
        }
    }

    /// Returns the display name and the name of `endpoint`, as far as
    /// CoreMIDI has them.
    fn named(endpoint: MIDIEndpointRef) -> Vec<String> {
        // SAFETY: CoreMIDI defines both keys, which never change.
        let keys = unsafe { [kMIDIPropertyDisplayName, kMIDIPropertyName] };
        keys.into_iter()
            .filter_map(|key| {
                let mut value: *const CFString = ptr::null();
                // SAFETY: the key is CoreMIDI's, and `value` is a place for
                // the result, which lives through the call.
                let status = unsafe {
                    MIDIObjectGetStringProperty(endpoint, key, NonNull::from(&mut value))
                };
                let value = NonNull::new(value.cast_mut()).filter(|_| status == 0)?;
                // SAFETY: CoreMIDI returns a string that the caller owns, which
                // `CFRetained` releases when it drops.
                Some(unsafe { CFRetained::from_raw(value) }.to_string())
            })
            .collect()
    }
}
