//! The backend's tests that need the Windows MIDI service.
//! `scripts/run-midi-services-tests.sh` runs them on a PC with Windows 11
//! 25H2 or later, each from a folder with Microsoft's
//! `Windows.Devices.Midi2.dll` or from one without it.

use std::time::Duration;

use super::detect::detect;
use super::worker::{self, ServiceState};
use crate::{ApiError, Devices, MidiApi};

/// How long the service may take to start.
const SERVICE_START: Duration = Duration::from_secs(30);

#[test]
#[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
fn with_the_api_a_list_reads_through_windows_midi_services() {
    let detected = detect().expect("this PC can use Windows MIDI Services");
    println!(
        "Windows' own copy of the API: {}",
        detected.is_system_copy()
    );
    let services = Devices::with_api(MidiApi::WindowsMidiServices).expect("the backend opens");
    assert_eq!(services.api(), Some(MidiApi::WindowsMidiServices));
    assert_eq!(worker::service(SERVICE_START), ServiceState::Running);
    // The best API stays WinMM until the backend lists devices.
    assert_eq!(Devices::new().api(), Some(MidiApi::Winmm));
    let winmm = Devices::with_api(MidiApi::Winmm).expect("every Windows has WinMM");
    assert_eq!(winmm.api(), Some(MidiApi::Winmm));
}

#[test]
#[ignore = "needs Windows 11 25H2 or later, without Windows MIDI Services' API"]
fn without_the_api_a_list_reads_through_winmm() {
    assert_eq!(detect().err(), Some(ApiError::NoApi));
    let services = Devices::with_api(MidiApi::WindowsMidiServices);
    assert_eq!(services.err(), Some(ApiError::NoApi));
    assert_eq!(Devices::new().api(), Some(MidiApi::Winmm));
}
