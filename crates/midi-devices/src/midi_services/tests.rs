//! The backend's tests that need the Windows MIDI service.
//! `scripts/run-midi-services-tests.sh` runs them on a PC with Windows 11
//! 25H2 or later, each from a folder with Microsoft's
//! `Windows.Devices.Midi2.dll` or from one without it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::time::Duration;

use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, EventList};
use windows_core::{EventRevoker, GUID, Interface};

use super::bindings::{
    IMidiEndpointConnectionSource, IMidiMessageReceivedEventSource, MidiDeclaredEndpointInfo,
    MidiEndpointConnection, MidiFunctionBlock, MidiFunctionBlockDirection, MidiGroup,
    MidiMessageProcessingPluginAddResult, MidiSession, MidiVirtualDevice,
    MidiVirtualDeviceCreationConfig,
};
use super::connections::Share;
use super::detect::{Detected, detect};
use super::time::ticks_in;
use super::{own, watch};
use crate::backend_tests::{frame, joined, packets, read_slots_until, read_until, sysex};
use crate::{
    ApiError, Device, Devices, Direction, Inputs, InputsReader, Instant, MidiApi, inputs, outputs,
};

/// How long the service may take to start.
const SERVICE_START: Duration = Duration::from_secs(30);

/// How long the by-hand test waits for a person to unplug a device and plug
/// it in again.
const REPLUG: Duration = Duration::from_secs(300);

/// Waits until `devices` lists the device called `name` in `direction`, and
/// returns it.
fn listed(devices: &mut Devices, name: &str, direction: Direction) -> Device {
    let mut found = None;
    wait_until(&format!("{name} to be listed"), || {
        devices.tick();
        found = devices
            .all()
            .iter()
            .find(|device| device.name() == name && device.direction() == direction)
            .cloned();
        found.is_some()
    });
    found.expect("listed")
}

/// Returns the directions in which `devices` lists a device called `name`,
/// inputs first.
fn directions(devices: &Devices, name: &str) -> Vec<Direction> {
    let mut directions: Vec<Direction> = devices
        .all()
        .iter()
        .filter(|device| device.name() == name)
        .map(Device::direction)
        .collect();
    directions.sort();
    directions
}

/// Returns a MIDI 2.0 volume change (controller 7) on group 1 and channel 1,
/// whose `value` tells one message from another. Unlike a note, it leaves
/// nothing held that a close would end.
fn volume(value: u32) -> [u32; 4] {
    [0x40B0_0700, value, 0, 0]
}

/// Returns whether `read` holds the volume change of `value`.
fn has_volume(read: &[Event], value: u32) -> bool {
    read.iter().any(|event| event.words == volume(value))
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn with_the_api_a_list_reads_through_windows_midi_services() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    println!(
        "Windows' own copy of the API: {}",
        detected.is_system_copy()
    );
    println!("Hybrid mode: {}", detected.is_hybrid());
    let services = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    assert_eq!(services.api(), Some(MidiApi::WindowsMidiServices));
    // Every PC with the service has its General MIDI Synth, which takes MIDI.
    // The first list waits for the service to list its devices, so it holds
    // the synth as an output as soon as it is made.
    assert!(
        services
            .outputs()
            .any(|device| device.name() == "General MIDI Synth"),
        "the new list holds the General MIDI Synth"
    );
    // A list that names no API reads through Windows MIDI Services too,
    // except in its Hybrid mode.
    let new = if detected.is_hybrid() {
        MidiApi::Winmm
    } else {
        MidiApi::WindowsMidiServices
    };
    assert_eq!(Devices::new().api(), Some(new));
    let winmm = Devices::with_api(MidiApi::Winmm).expect("every Windows has WinMM");
    assert_eq!(winmm.api(), Some(MidiApi::Winmm));
    // For the person who runs the test, who can check the rest by eye.
    for device in services.all() {
        let place = watch::place(device.id());
        let takes = place.and_then(|place| watch::takes(&place.endpoint));
        println!(
            "{:?}: {} ({}), takes {takes:?}",
            device.direction(),
            device.name(),
            device.id()
        );
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, without Windows MIDI Services' API"]
fn without_the_api_a_list_reads_through_winmm() {
    assert_eq!(detect().err(), Some(ApiError::NoApi));
    let services = Devices::with_api(MidiApi::WindowsMidiServices);
    assert_eq!(services.err(), Some(ApiError::NoApi));
    assert_eq!(Devices::new().api(), Some(MidiApi::Winmm));
}

#[test]
#[ignore = "by hand: needs the API, and a person to unplug a USB MIDI device and plug it into another socket"]
fn a_device_that_goes_and_comes_back_keeps_its_id() {
    let mut devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let start = std::time::Instant::now();
    let mut gone: Vec<Device> = Vec::new();
    loop {
        let changes = devices.tick();
        for device in &changes.removed {
            println!(
                "went: {:?} {} ({})",
                device.direction(),
                device.name(),
                device.id()
            );
        }
        for device in &changes.added {
            println!(
                "came: {:?} {} ({})",
                device.direction(),
                device.name(),
                device.id()
            );
        }
        gone.extend(changes.removed);
        let came_back = |device: &Device| gone.iter().any(|went| went.id() == device.id());
        if changes.added.iter().any(came_back) {
            break;
        }
        assert!(
            start.elapsed() < REPLUG,
            "no device came back with the id it went with"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A MIDI 2.0 loopback pair that a test makes, which the service removes as
/// it drops.
struct Loopback {
    detected: Detected,
    association: GUID,
}

impl Loopback {
    fn new(detected: Detected, a: &str, b: &str) -> Loopback {
        // The service refuses a loopback for a short time after it restarts,
        // so a refusal is tried again.
        let start = std::time::Instant::now();
        let mut made = detected.create_loopback(a, b);
        while made.is_err() && start.elapsed() < SERVICE_START {
            std::thread::sleep(Duration::from_millis(100));
            made = detected.create_loopback(a, b);
        }
        let association =
            made.unwrap_or_else(|why| panic!("the service makes the loopback: {why}"));
        Loopback {
            detected,
            association,
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.detected.remove_loopback(self.association);
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_midi_2_loopback_pair_is_listed_whole_once_in_each_direction() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let mut devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let names = ["Hapto Loop A", "Hapto Loop B"];
    let loopback = Loopback::new(detected, names[0], names[1]);
    let both = [Direction::Input, Direction::Output];
    wait_until("the watchers to list the loopback", || {
        devices.tick();
        names.iter().all(|name| directions(&devices, name) == both)
    });
    // Each side is a UMP endpoint, listed whole, so its key is the endpoint's
    // id with no cable's group after it.
    for device in devices.all().iter().filter(|d| names.contains(&d.name())) {
        println!(
            "{:?}: {} ({})",
            device.direction(),
            device.name(),
            device.id()
        );
        assert!(!device.id().as_str().contains("}:"), "{}", device.id());
    }
    drop(loopback);
    wait_until("the watchers to drop the loopback", || {
        devices.tick();
        names
            .iter()
            .all(|name| directions(&devices, name).is_empty())
    });
}

/// A virtual MIDI 2.0 device that a test makes, which lasts until it drops.
///
/// Its first function block sends on group 1, and its second takes group 2
/// but starts inactive.
struct Virtual {
    device: MidiVirtualDevice,
    /// The test's own session, which holds the connection to the device's
    /// side.
    session: MidiSession,
    /// The id of that connection, which `drop` disconnects.
    connection: GUID,
}

impl Virtual {
    fn new(detected: Detected, name: &str) -> Virtual {
        let info = MidiDeclaredEndpointInfo::new().expect("the endpoint's info");
        info.SetName(name);
        // The same in every run, as a loopback's id is. The service ends when
        // it is asked for an id that a device has.
        let id = "hapto-virtual";
        wait_until("the last run's device to go", || !own::is_held(id));
        let _turn = own::Turn::take().expect("the turn to make a device");
        info.SetProductInstanceId(id);
        info.SetSupportsMidi10Protocol(true);
        info.SetSupportsMidi20Protocol(true);
        info.SetHasStaticFunctionBlocks(false);
        info.SetSpecificationVersionMajor(1);
        info.SetSpecificationVersionMinor(1);
        let config = MidiVirtualDeviceCreationConfig::CreateInstance(name, name, "Hapto", &info)
            .expect("the device's configuration");
        config.SetCreateOnlyUmpEndpoints(true);
        let blocks = config.FunctionBlocks().expect("the configuration's blocks");
        for block in [
            function_block(0, MidiFunctionBlockDirection::BlockOutput, true),
            function_block(1, MidiFunctionBlockDirection::BlockInput, false),
        ] {
            blocks.Append(&block).expect("the block is added");
        }
        let device = detected
            .create_virtual_device(&config)
            .expect("the service makes the device");
        let session = detected.session("Hapto's tests").expect("a session");
        let connection = session
            .CreateEndpointConnection(&device.DeviceEndpointDeviceId())
            .expect("a connection to the device's own side");
        assert_eq!(
            connection.AddMessageProcessingPlugin(&device),
            MidiMessageProcessingPluginAddResult::Succeeded
        );
        // Once the device's side opens, other apps can see the device.
        assert!(connection.Open(), "the device's side opens");
        let connection = connection
            .cast::<IMidiEndpointConnectionSource>()
            .expect("a connection's source")
            .ConnectionId();
        Virtual {
            device,
            session,
            connection,
        }
    }
}

impl Drop for Virtual {
    fn drop(&mut self) {
        // The service removes the device once its side closes.
        self.session.DisconnectEndpointConnection(self.connection);
    }
}

/// Returns function block `number`, on the group of the same number.
fn function_block(
    number: u8,
    direction: MidiFunctionBlockDirection,
    active: bool,
) -> MidiFunctionBlock {
    let block = MidiFunctionBlock::new().expect("a function block");
    block.SetNumber(number);
    block.SetName(&format!("Block {number}"));
    block.SetIsActive(active);
    block.SetDirection(direction);
    block.SetFirstGroup(&MidiGroup::CreateInstance(number).expect("a group"));
    block.SetGroupCount(1);
    block
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_virtual_midi_2_device_is_listed_by_its_active_blocks_and_follows_its_changes() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let mut devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let name = "Hapto Virtual";
    let virtual_device = Virtual::new(detected, name);
    // Only the first block is active, and it sends, so once the blocks have
    // come, the list holds the device as an input alone.
    wait_until("the watchers to list the device by its blocks", || {
        devices.tick();
        directions(&devices, name) == [Direction::Input]
    });
    // Turning on the second block, which takes MIDI, lists the device as an
    // output too.
    let second = function_block(1, MidiFunctionBlockDirection::BlockInput, true);
    assert!(
        virtual_device.device.UpdateFunctionBlock(&second),
        "the block changes"
    );
    let both = [Direction::Input, Direction::Output];
    wait_until("the list to add the output", || {
        devices.tick();
        directions(&devices, name) == both
    });
    // A new name for the endpoint is a new name for both of its devices.
    let renamed = "Hapto Virtual Renamed";
    assert!(
        virtual_device.device.UpdateEndpointName(renamed),
        "the name changes"
    );
    wait_until("the list to rename the device", || {
        devices.tick();
        directions(&devices, renamed) == both
    });
    drop(virtual_device);
    wait_until("the list to drop the device", || {
        devices.tick();
        directions(&devices, renamed).is_empty()
    });
}

/// A connection of the test's own to an endpoint, which sends to it as
/// another app would, in a session of its own.
struct Sender {
    connection: MidiEndpointConnection,
    detected: Detected,
    /// The session that holds the connection, which drops after it.
    _session: MidiSession,
}

impl Sender {
    fn new(detected: Detected, endpoint: &str) -> Sender {
        let session = detected.session("Hapto's tests").expect("a session");
        let connection = session
            .CreateEndpointConnection(endpoint)
            .expect("a connection");
        assert!(connection.Open(), "the connection opens");
        Sender {
            connection,
            detected,
            _session: session,
        }
    }

    /// Sends `words`, a stream of whole messages, stamped `stamp`.
    fn send_at(&self, stamp: u64, words: &[u32]) {
        let count = u32::try_from(words.len()).expect("a short stream");
        let sent = self
            .connection
            .SendMultipleMessagesWordArray(stamp, 0, count, words);
        assert!(
            MidiEndpointConnection::SendMessageSucceeded(sent),
            "{sent:?}"
        );
    }

    /// Sends `words`, a stream of whole messages, now.
    fn send(&self, words: &[u32]) {
        self.send_at(self.detected.clock_now(), words);
    }

    /// Sends `events` now, in as few sends as the connection's limit on the
    /// words of one send allows.
    fn send_events(&self, events: &[Event]) {
        let limit = self.connection.GetSupportedMaxMidiWordsPerTransmission() as usize;
        let mut words: Vec<u32> = Vec::new();
        for event in events {
            let message = &event.words[..event.message_type().words()];
            if words.len() + message.len() > limit {
                self.send(&words);
                words.clear();
            }
            words.extend_from_slice(message);
        }
        if !words.is_empty() {
            self.send(&words);
        }
    }
}

/// A loopback pair made for one test, with side B open as an input, and a
/// sender on side A.
struct Pair {
    inputs: Inputs,
    reader: InputsReader,
    input: Device,
    /// Side A, which an output can open.
    output: Device,
    sender: Sender,
    /// The loopback, which drops after the input and the sender have closed.
    loopback: Loopback,
}

impl Pair {
    fn new(a: &str, b: &str) -> Pair {
        let detected = detect().expect("this PC can use Windows MIDI Services");
        let mut devices =
            Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
        let loopback = Loopback::new(detected, a, b);
        let output = listed(&mut devices, a, Direction::Output);
        let input = listed(&mut devices, b, Direction::Input);
        let endpoint = watch::place(output.id()).expect("side A's place").endpoint;
        let (mut inputs, reader) = inputs(16_384);
        inputs.open(&input).expect("side B opens");
        Pair {
            inputs,
            reader,
            input,
            output,
            sender: Sender::new(detected, &endpoint),
            loopback,
        }
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_note_sent_into_a_loopback_reaches_an_input_on_the_other_side_on_its_group() {
    let mut pair = Pair::new("Hapto Note A", "Hapto Note B");
    // A MIDI 2.0 note-on on group 4, which keeps its group.
    let note = [0x4390_3C00, 0xC800_0000, 0, 0];
    pair.sender.send(&note[..2]);
    let read = read_until(&mut pair.reader, |read| !read.is_empty());
    let [event] = read.as_slice() else {
        panic!("one note: {read:?}")
    };
    assert_eq!(event.words, note);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_long_sysex_sent_into_a_loopback_reaches_an_input_whole() {
    let mut pair = Pair::new("Hapto SysEx A", "Hapto SysEx B");
    // 2,000 bytes, in packets on group 3.
    let long = sysex(2000);
    pair.sender.send_events(&packets(2, &long));
    let read = read_until(&mut pair.reader, |read| joined(read).is_some());
    assert_eq!(joined(&read), Some(long));
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_message_lands_at_the_frame_of_its_stamp() {
    let mut pair = Pair::new("Hapto Stamp A", "Hapto Stamp B");
    let mut block = EventList::with_capacity(64);
    let start = Instant::now();
    pair.reader.read(start, 1000, &mut block);
    std::thread::sleep(Duration::from_millis(150));
    // A note stamped 80 ms before it is sent. The service passes it on at
    // once, with its stamp.
    let back = Duration::from_millis(80);
    let sent = Instant::now();
    let stamped = Instant::from_nanos(sent.nanos() - back.as_nanos() as u64);
    let detected = pair.sender.detected;
    pair.sender.send_at(
        detected.clock_now() - ticks_in(detected, back),
        &[0x2090_3C64],
    );
    std::thread::sleep(Duration::from_millis(150));
    let end = Instant::now();
    pair.reader.read(end, 1000, &mut block);
    let [note] = block.as_slice() else {
        panic!("one note: {:?}", block.as_slice())
    };
    // The note lands where its stamp puts it, about 270 frames before where
    // its send would.
    let (stamped, sent) = (frame(stamped, start, end), frame(sent, start, end));
    assert!(
        note.offset.abs_diff(stamped) < 30,
        "at {} with its stamp at {stamped} and its send at {sent}",
        note.offset
    );
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_input_closes_and_opens_again_while_messages_flow_into_it() {
    let mut pair = Pair::new("Hapto Flow A", "Hapto Flow B");
    let flowing = AtomicBool::new(true);
    let sent = AtomicU32::new(0);
    std::thread::scope(|scope| {
        let (sender, flowing, sent) = (&pair.sender, &flowing, &sent);
        scope.spawn(move || {
            while flowing.load(Ordering::Relaxed) {
                let count = sent.fetch_add(1, Ordering::Relaxed) + 1;
                sender.send(&volume(count)[..2]);
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        read_until(&mut pair.reader, |read| !read.is_empty());
        assert!(pair.inputs.close(pair.input.id()), "the input closes");
        // Only the input that opens next can read what is sent from here.
        let before = sent.load(Ordering::Relaxed);
        pair.inputs
            .open(&pair.input)
            .expect("the input opens again");
        read_until(&mut pair.reader, |read| {
            read.iter()
                .any(|event| event.words[0] == volume(0)[0] && event.words[1] > before)
        });
        flowing.store(false, Ordering::Relaxed);
    });
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn inputs_of_one_device_share_its_connection_until_the_last_closes() {
    let mut pair = Pair::new("Hapto Share A", "Hapto Share B");
    let (mut others, mut other) = inputs(16_384);
    others
        .open(&pair.input)
        .expect("a second input opens on the same device");
    pair.sender.send(&volume(1)[..2]);
    read_until(&mut pair.reader, |read| has_volume(read, 1));
    read_until(&mut other, |read| has_volume(read, 1));
    // Closing one input leaves the connection open for the other.
    assert!(pair.inputs.close(pair.input.id()));
    pair.sender.send(&volume(2)[..2]);
    read_until(&mut other, |read| has_volume(read, 2));
    // Closing the last closes the connection, and the next open opens a new
    // one.
    assert!(others.close(pair.input.id()));
    pair.inputs
        .open(&pair.input)
        .expect("the input opens again");
    pair.sender.send(&volume(3)[..2]);
    read_until(&mut pair.reader, |read| has_volume(read, 3));
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_input_whose_device_leaves_is_closed_at_the_tick() {
    let mut pair = Pair::new("Hapto Leave A", "Hapto Leave B");
    drop(pair.loopback);
    let mut closed = Vec::new();
    wait_until("the tick to close the input", || {
        closed = pair.inputs.tick();
        !closed.is_empty()
    });
    assert_eq!(closed, [pair.input]);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_winmm_input_whose_device_went_and_came_back_is_closed_at_the_tick() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let (a, b) = ("Hapto Back A", "Hapto Back B");
    let loopback = Loopback::new(detected, a, b);
    let mut devices = Devices::with_api(MidiApi::Winmm).expect("every Windows has WinMM");
    let device = listed(&mut devices, b, Direction::Input);
    let (mut inputs, _reader) = inputs(1024);
    inputs.open(&device).expect("side B opens");
    // The list has no look in between, so it never misses the device.
    drop(loopback);
    let _loopback = Loopback::new(detected, a, b);
    let mut closed = Vec::new();
    wait_until("the tick to close the input", || {
        closed = inputs.tick();
        !closed.is_empty()
    });
    assert_eq!(closed, std::slice::from_ref(&device));
    wait_until("the device to open again", || inputs.open(&device).is_ok());
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_winmm_output_that_sends_only_sysex_finds_its_device_gone() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let (a, b) = ("Hapto Editor A", "Hapto Editor B");
    let loopback = Loopback::new(detected, a, b);
    let mut devices = Devices::with_api(MidiApi::Winmm).expect("every Windows has WinMM");
    let device = listed(&mut devices, a, Direction::Output);
    let (mut outputs, mut writer) = outputs(1024);
    outputs.open(&device).expect("side A opens");
    drop(loopback);
    let mut closed = Vec::new();
    wait_until("the tick to close the output", || {
        write_now(&mut writer, &packets(0, &sysex(20)));
        closed = outputs.tick();
        !closed.is_empty()
    });
    assert_eq!(closed, [device]);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_open_device_leaves_the_app_in_its_priority_class_through_either_api() {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetPriorityClass};

    // SAFETY: the calling process's pseudo handle, which needs no closing.
    let class = || unsafe { GetPriorityClass(GetCurrentProcess()) };
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let (a, b) = ("Hapto Editor A", "Hapto Editor B");
    let _loopback = Loopback::new(detected, a, b);
    let before = class();
    for api in [MidiApi::WindowsMidiServices, MidiApi::Winmm] {
        let mut devices = Devices::with_api(api).expect("the backend opens");
        let device = listed(&mut devices, a, Direction::Input);
        let (mut inputs, _reader) = inputs(1024);
        inputs.open(&device).expect("side A opens");
        assert_eq!(class(), before, "{api:?}");
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_port_of_an_open_interface_closes_at_once_beside_a_device_that_closes_slowly() {
    let mut slow = Pair::new("Hapto Slow A", "Hapto Slow B");
    // Two shares of another device's connection, so the service has nothing
    // to do when one goes.
    let other = Pair::new("Hapto Beside A", "Hapto Beside B");
    let place = watch::place(other.output.id()).expect("its place");
    let detected = other.sender.detected;
    let share = || Share::new(detected, &place).expect("a share");
    let (_stays, goes) = (share(), share());
    let (flowing, closing) = (AtomicBool::new(true), AtomicBool::new(false));
    let (closed, beside) = std::thread::scope(|scope| {
        // A flood keeps the queue before the input full, and the service then
        // takes about a second to close it.
        scope.spawn(|| {
            let clocks = [0x1FF8_0000; 340];
            while flowing.load(Ordering::Relaxed) {
                let connection = &slow.sender.connection;
                connection.SendMultipleMessagesWordArray(0, 0, 340, &clocks);
            }
        });
        let close = scope.spawn(|| {
            std::thread::sleep(Duration::from_secs(1));
            closing.store(true, Ordering::Release);
            let start = std::time::Instant::now();
            assert!(slow.inputs.close(slow.input.id()));
            start.elapsed()
        });
        wait_until("the slow close to begin", || {
            closing.load(Ordering::Acquire)
        });
        std::thread::sleep(Duration::from_millis(30));
        let start = std::time::Instant::now();
        drop(goes);
        let beside = start.elapsed();
        let closed = close.join().expect("the input closes");
        flowing.store(false, Ordering::Relaxed);
        (closed, beside)
    });
    println!("the slow close took {closed:?}, and the one beside it {beside:?}");
    assert!(beside < Duration::from_millis(100), "{beside:?}");
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn each_packet_names_the_slot_of_the_input_that_it_came_from() {
    let mut first = Pair::new("Hapto Slot A", "Hapto Slot B");
    let second = Pair::new("Hapto Slot C", "Hapto Slot D");
    first
        .inputs
        .open(&second.input)
        .expect("the second pair's side D opens too");
    first.sender.send(&volume(1)[..2]);
    second.sender.send(&volume(2)[..2]);
    let read = read_slots_until(&mut first.reader, |read| read.len() >= 2);
    for (device, value) in [(&first.input, 1), (&second.input, 2)] {
        let slot = first.inputs.slot(device.id()).expect("open");
        assert_eq!(first.inputs.device(slot), Some(device));
        let came: Vec<[u32; 4]> = read
            .iter()
            .filter(|(from, _)| *from == slot)
            .map(|(_, event)| event.words)
            .collect();
        assert_eq!(came, [volume(value)], "{}", device.name());
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_send_to_one_slot_reaches_that_output_alone() {
    let mut first = Pair::new("Hapto To A", "Hapto To B");
    let mut second = Pair::new("Hapto To C", "Hapto To D");
    let (mut outputs, mut writer) = outputs(8192);
    for device in [&first.output, &second.output] {
        outputs.open(device).expect("side A opens as an output");
    }
    let slot = outputs.slot(second.output.id()).expect("open");
    assert_eq!(outputs.device(slot), Some(&second.output));
    writer.write_to(slot, Instant::now(), 48_000.0, &[Event::new(0, volume(1))]);
    read_until(&mut second.reader, |read| has_volume(read, 1));
    // Then a change to every output. An output sends in order, so the first
    // pair would read the change for the second before this one if that
    // change had gone to it.
    write_now(&mut writer, &[Event::new(0, volume(2))]);
    let read = read_until(&mut first.reader, |read| has_volume(read, 2));
    assert!(!has_volume(&read, 1), "{read:?}");
}

/// Hands `sent` to the outputs that `writer` writes to, due now.
fn write_now(writer: &mut crate::OutputsWriter, sent: &[Event]) {
    writer.write(Instant::now(), 48_000.0, sent);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn what_an_output_sends_into_a_loopback_reaches_the_other_side_as_midi_2_on_its_group() {
    let mut pair = Pair::new("Hapto Out A", "Hapto Out B");
    let (mut outputs, mut writer) = outputs(8192);
    outputs
        .open(&pair.output)
        .expect("side A opens as an output");
    // A MIDI 2.0 note-on on group 4, which the loopback takes as it is.
    let note = [0x4390_3C00, 0xC800_0000, 0, 0];
    write_now(&mut writer, &[Event::new(0, note)]);
    let read = read_until(&mut pair.reader, |read| !read.is_empty());
    let [event] = read.as_slice() else {
        panic!("one note: {read:?}")
    };
    assert_eq!(event.words, note);
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn a_sysex_longer_than_one_send_holds_reaches_the_other_side_whole() {
    let mut pair = Pair::new("Hapto Long A", "Hapto Long B");
    let limit = pair
        .sender
        .connection
        .GetSupportedMaxMidiWordsPerTransmission() as usize;
    // Twice the bytes that one send's packets hold, two words for each six
    // bytes.
    let long = sysex(limit / 2 * 6 * 2);
    println!(
        "a send holds {limit} words, and the SysEx is {} bytes",
        long.len()
    );
    let (mut outputs, mut writer) = outputs(16_384);
    outputs
        .open(&pair.output)
        .expect("side A opens as an output");
    write_now(&mut writer, &packets(2, &long));
    let read = read_until(&mut pair.reader, |read| joined(read).is_some());
    assert_eq!(joined(&read), Some(long));
    assert!(
        read.iter().all(|event| event.group() == 2),
        "every packet on group 3"
    );
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn closing_an_output_ends_its_notes_and_pedals_on_their_group() {
    let mut pair = Pair::new("Hapto Close A", "Hapto Close B");
    let (mut outputs, mut writer) = outputs(8192);
    outputs
        .open(&pair.output)
        .expect("side A opens as an output");
    // On group 4: a note-on and the damper pressed.
    let note = [0x4390_3C00, 0xC800_0000, 0, 0];
    let damper = [0x43B0_4000, u32::MAX, 0, 0];
    write_now(&mut writer, &[Event::new(0, note), Event::new(0, damper)]);
    read_until(&mut pair.reader, |read| read.len() >= 2);
    assert!(outputs.close(pair.output.id()), "the output closes");
    let read = read_until(&mut pair.reader, |read| read.len() >= 2);
    let words: Vec<[u32; 4]> = read.iter().map(|event| event.words).collect();
    // MIDI 2.0's note-off and the damper lifted, both on group 4.
    assert_eq!(
        words,
        [[0x4380_3C00, 0x8000_0000, 0, 0], [0x43B0_4000, 0, 0, 0]]
    );
}

/// Another app's synth on an endpoint, which counts the notes that are on and
/// can be slow.
struct Synth {
    /// How many note-ons less note-offs came.
    on: Arc<AtomicI32>,
    /// Whether it takes a millisecond over each message, as a synth on a DIN
    /// cable does.
    slow: Arc<AtomicBool>,
    session: MidiSession,
    connection: GUID,
}

impl Synth {
    fn new(detected: Detected, endpoint: &str) -> Synth {
        let session = detected.session("Hapto's synth").expect("a session");
        let connection = session
            .CreateEndpointConnection(endpoint)
            .expect("a connection");
        let on = Arc::<AtomicI32>::default();
        let slow = Arc::<AtomicBool>::default();
        let (counts, waits) = (Arc::clone(&on), Arc::clone(&slow));
        connection
            .cast::<IMidiMessageReceivedEventSource>()
            .expect("a source")
            .MessageReceived(move |_, args| {
                let mut words = [0; 4];
                if let Some(args) = args.as_ref() {
                    args.FillWordArray(0, &mut words);
                }
                // A sleep of a millisecond would last longer.
                let start = std::time::Instant::now();
                while waits.load(Ordering::Acquire) && start.elapsed() < Duration::from_millis(1) {
                    std::hint::spin_loop();
                }
                match words[0] >> 20 & 0xF {
                    0x9 => counts.fetch_add(1, Ordering::AcqRel),
                    0x8 => counts.fetch_sub(1, Ordering::AcqRel),
                    _ => 0,
                };
            })
            .map(EventRevoker::into_token)
            .expect("a handler");
        assert!(connection.Open(), "the synth opens");
        let connection = connection
            .cast::<IMidiEndpointConnectionSource>()
            .expect("a connection's source")
            .ConnectionId();
        Synth {
            on,
            slow,
            session,
            connection,
        }
    }

    fn on(&self) -> i32 {
        self.on.load(Ordering::Acquire)
    }
}

impl Drop for Synth {
    fn drop(&mut self) {
        self.session.DisconnectEndpointConnection(self.connection);
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_output_that_closes_ends_its_notes_on_a_synth_that_is_behind() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let mut devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let (a, b) = ("Hapto Behind A", "Hapto Behind B");
    let _loopback = Loopback::new(detected, a, b);
    let device = listed(&mut devices, a, Direction::Output);
    let far = listed(&mut devices, b, Direction::Input);
    let endpoint = |device: &Device| watch::place(device.id()).expect("its place").endpoint;
    let synth = Synth::new(detected, &endpoint(&far));
    let (mut outputs, mut writer) = outputs(1024);
    for round in 0..3 {
        outputs.open(&device).expect("side A opens");
        let chord: Vec<Event> = (60..70)
            .map(|key| Event::new(0, [0x4090_0000 | key << 8, 0xC800_0000, 0, 0]))
            .collect();
        write_now(&mut writer, &chord);
        wait_until("the chord", || synth.on() == 10);
        synth.slow.store(true, Ordering::Release);
        // Another app fills the queue before the synth and goes, so what the
        // output sends waits. A stamp of its own keeps each message apart.
        {
            let other = Sender::new(detected, &endpoint(&device));
            let now = detected.clock_now();
            for value in 0..4000_u32 {
                other.send_at(now + u64::from(value), &volume(value)[..2]);
            }
            std::thread::sleep(Duration::from_millis(60));
        }
        let wheel: Vec<Event> = (0..20).map(|v| Event::new(0, volume(v))).collect();
        write_now(&mut writer, &wheel);
        // The service has them by then, and they wait for the synth.
        std::thread::sleep(Duration::from_millis(5));
        assert!(outputs.close(device.id()), "side A closes");
        synth.slow.store(false, Ordering::Release);
        wait_until(&format!("the chord of round {round} to end"), || {
            synth.on() == 0
        });
    }
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_input_and_an_output_of_one_endpoint_share_its_connection_until_both_close() {
    let mut pair = Pair::new("Hapto Share A", "Hapto Share B");
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let mut devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let side_a = listed(&mut devices, "Hapto Share A", Direction::Input);
    let (mut outputs, mut writer) = outputs(8192);
    outputs
        .open(&pair.output)
        .expect("side A opens as an output");
    let (mut a_inputs, mut a_reader) = inputs(1024);
    // Side A's input closes while its output stays open, and the output
    // still sends through the connection.
    a_inputs.open(&side_a).expect("side A opens as an input");
    assert!(a_inputs.close(side_a.id()), "side A's input closes");
    write_now(&mut writer, &[Event::new(0, volume(1))]);
    read_until(&mut pair.reader, |read| has_volume(read, 1));
    // Side A's output closes while its input is open, and the input still
    // reads through the connection.
    a_inputs
        .open(&side_a)
        .expect("side A opens as an input again");
    assert!(outputs.close(pair.output.id()), "side A's output closes");
    let side_b = watch::place(pair.input.id()).expect("side B's place");
    Sender::new(detected, &side_b.endpoint).send(&volume(2)[..2]);
    read_until(&mut a_reader, |read| has_volume(read, 2));
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn an_endpoint_that_comes_back_opens_on_a_new_connection_while_an_old_one_is_held() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    let mut devices = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    let (a, b) = ("Hapto Back A", "Hapto Back B");
    let loopback = Loopback::new(detected, a, b);
    let went = listed(&mut devices, a, Direction::Output);
    // The output holds side A's connection, and isn't ticked, so it stays
    // open after side A goes.
    let (mut outputs, _writer) = outputs(64);
    outputs.open(&went).expect("side A opens as an output");
    drop(loopback);
    wait_until("side A to go", || {
        devices.tick();
        devices.get(went.id()).is_none()
    });
    let _loopback = Loopback::new(detected, a, b);
    let side_a = listed(&mut devices, a, Direction::Input);
    let side_b = listed(&mut devices, b, Direction::Output);
    assert_eq!(
        watch::place(side_a.id()).map(|place| place.endpoint),
        watch::place(went.id()).map(|place| place.endpoint),
        "side A came back with the id it went with"
    );
    // Side A's input reads on a new connection, and not on the one that
    // went, which would read nothing.
    let (mut inputs, mut reader) = inputs(1024);
    inputs.open(&side_a).expect("side A opens as an input");
    let side_b = watch::place(side_b.id()).expect("side B's place");
    Sender::new(detected, &side_b.endpoint).send(&volume(3)[..2]);
    read_until(&mut reader, |read| has_volume(read, 3));
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test, and an administrator, because it restarts the MIDI service"]
fn an_input_opens_and_reads_again_after_the_service_restarts() {
    let mut pair = Pair::new("Hapto Restart A", "Hapto Restart B");
    pair.sender.send(&volume(1)[..2]);
    read_until(&mut pair.reader, |read| has_volume(read, 1));
    let restarted = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Restart-Service midisrv -Force"])
        .status()
        .expect("PowerShell runs");
    assert!(restarted.success(), "the MIDI service restarts");
    // The restart removed the loopback, so the tick closes its input.
    wait_until("the tick to close the input", || {
        !pair.inputs.tick().is_empty()
    });
    drop(pair);
    // The service has forgotten the app's session, so this open needs a new
    // one.
    let mut pair = Pair::new("Hapto Restart C", "Hapto Restart D");
    pair.sender.send(&volume(2)[..2]);
    read_until(&mut pair.reader, |read| has_volume(read, 2));
}
