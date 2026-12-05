//! The backend's tests that need the Windows MIDI service.
//! `scripts/run-midi-services-tests.sh` runs them on a PC with Windows 11
//! 25H2 or later, each from a folder with Microsoft's
//! `Windows.Devices.Midi2.dll` or from one without it.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, EventList};
use windows_core::{GUID, Interface};

use super::bindings::{
    IMidiEndpointConnectionSource, MidiDeclaredEndpointInfo, MidiEndpointConnection,
    MidiFunctionBlock, MidiFunctionBlockDirection, MidiGroup, MidiMessageProcessingPluginAddResult,
    MidiSession, MidiVirtualDevice, MidiVirtualDeviceCreationConfig,
};
use super::detect::{Detected, detect};
use super::time::ticks_in;
use super::watch;
use super::worker::{self, ServiceState};
use crate::backend_tests::{frame, joined, packets, read_until, sysex};
use crate::{ApiError, Device, Devices, Direction, Inputs, InputsReader, Instant, MidiApi, inputs};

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
    let mut services = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    assert_eq!(services.api(), Some(MidiApi::WindowsMidiServices));
    assert_eq!(worker::service(SERVICE_START), ServiceState::Running);
    // A new list stays on WinMM until the backend opens devices.
    assert_eq!(Devices::new().api(), Some(MidiApi::Winmm));
    let winmm = Devices::with_api(MidiApi::Winmm).expect("every Windows has WinMM");
    assert_eq!(winmm.api(), Some(MidiApi::Winmm));
    // Every PC with the service has its General MIDI Synth, which takes MIDI,
    // so the list holds it as an output.
    listed(&mut services, "General MIDI Synth", Direction::Output);
    // For the person who runs the test, who can check the rest by eye.
    for device in services.all() {
        println!(
            "{:?}: {} ({})",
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
    assert_eq!(worker::service(SERVICE_START), ServiceState::Running);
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
        info.SetProductInstanceId(&format!("hapto{}", std::process::id()));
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
    assert_eq!(worker::service(SERVICE_START), ServiceState::Running);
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
    sender: Sender,
    /// The loopback, which drops after the input and the sender have closed.
    loopback: Loopback,
}

impl Pair {
    fn new(a: &str, b: &str) -> Pair {
        let detected = detect().expect("this PC can use Windows MIDI Services");
        let mut devices =
            Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
        assert_eq!(worker::service(SERVICE_START), ServiceState::Running);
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
