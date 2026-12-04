//! The backend's tests that need the Windows MIDI service.
//! `scripts/run-midi-services-tests.sh` runs them on a PC with Windows 11
//! 25H2 or later, each from a folder with Microsoft's
//! `Windows.Devices.Midi2.dll` or from one without it.

use std::time::Duration;

use hapto_testkit::sync::wait_until;

use super::detect::{Detected, detect};
use super::worker::{self, ServiceState};
use crate::{ApiError, Device, Devices, Direction, MidiApi};

/// How long the service may take to start.
const SERVICE_START: Duration = Duration::from_secs(30);

/// How long the by-hand test waits for a person to unplug a device and plug
/// it in again.
const REPLUG: Duration = Duration::from_secs(300);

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
    let synth = |device: &Device| {
        device.name() == "General MIDI Synth" && device.direction() == Direction::Output
    };
    wait_until("the watchers to list the synth", || {
        services.tick();
        services.all().iter().any(synth)
    });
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
    association: windows_core::GUID,
}

impl Loopback {
    fn new(detected: Detected, a: &str, b: &str) -> Loopback {
        let association = detected
            .create_loopback(a, b)
            .unwrap_or_else(|why| panic!("the service makes the loopback: {why}"));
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
    let sides = |devices: &Devices| -> Vec<Device> {
        let mut sides: Vec<Device> = devices
            .all()
            .iter()
            .filter(|device| names.contains(&device.name()))
            .cloned()
            .collect();
        sides.sort_by(|one, other| {
            (one.name(), one.direction()).cmp(&(other.name(), other.direction()))
        });
        sides
    };
    wait_until("the watchers to list the loopback", || {
        devices.tick();
        sides(&devices).len() == 4
    });
    let found = sides(&devices);
    let listed: Vec<(&str, Direction)> = found
        .iter()
        .map(|device| (device.name(), device.direction()))
        .collect();
    assert_eq!(
        listed,
        [
            (names[0], Direction::Input),
            (names[0], Direction::Output),
            (names[1], Direction::Input),
            (names[1], Direction::Output),
        ]
    );
    // Each side is a UMP endpoint, listed whole, so its key is the endpoint's
    // id with no cable's group after it.
    for device in &found {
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
        sides(&devices).is_empty()
    });
}
