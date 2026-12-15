//! Whether this PC can use Windows MIDI Services, checked once per process.

use std::sync::OnceLock;

use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfigW,
    SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_DISABLED, SERVICE_QUERY_CONFIG, SERVICE_START_TYPE,
};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::core::{PCWSTR, w};

use super::bindings::{
    IMidiApiStatics, MidiApi as ServiceApi, MidiApiMode, MidiClock,
    MidiEndpointDeviceInformationFilters, MidiEndpointDeviceWatcher, MidiLegacyPortDeviceWatcher,
    MidiSession, MidiVirtualDevice, MidiVirtualDeviceCreationConfig, MidiVirtualDeviceManager,
};
#[cfg(test)]
use super::bindings::{
    IMidiApiStatics2, MidiLoopbackCreationConfig, MidiLoopbackEndpointDefinition,
    MidiLoopbackManager, MidiLoopbackRemovalConfig,
};
use crate::ApiError;

/// Windows 11 25H2's build, the first that Microsoft supports the API on.
/// Windows 11 24H2 runs the same code, so only the build tells them apart.
const FIRST_BUILD: u32 = 26200;

/// The Windows MIDI service's name.
const SERVICE: PCWSTR = w!("midisrv");

/// Proof that this PC can use Windows MIDI Services, which only [`detect`]
/// returns, and the calls into the API's static class, which need it.
///
/// It proves that the API's first interfaces loaded. An interface that a
/// later release added, whose name ends in a number, may be missing from an
/// older copy beside the app, so a call through one checks for it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Detected(());

impl Detected {
    /// Starts the service if it isn't running, which can take seconds, and
    /// returns whether it runs.
    pub(crate) fn ensure_service_available(self) -> bool {
        ServiceApi::EnsureServiceAvailable()
    }

    /// Opens a session named `name`, which the service shows beside the
    /// connections that the app opens.
    pub(crate) fn session(self, name: &str) -> Option<MidiSession> {
        MidiSession::Create(name)
    }

    /// Returns the service's clock now, in its ticks.
    pub(crate) fn clock_now(self) -> u64 {
        MidiClock::Now()
    }

    /// Returns how many ticks the service's clock counts in a second.
    pub(crate) fn clock_frequency(self) -> u64 {
        MidiClock::TimestampFrequency()
    }

    /// Returns the timestamp that has the service send a message at once.
    pub(crate) fn send_now(self) -> u64 {
        MidiClock::TimestampConstantSendImmediately()
    }

    /// Returns a watcher of the endpoints that an app can open, not started.
    /// It leaves out the service's diagnostics loopbacks.
    pub(crate) fn endpoint_watcher(self) -> Option<MidiEndpointDeviceWatcher> {
        MidiEndpointDeviceWatcher::Create2(
            MidiEndpointDeviceInformationFilters::AllStandardEndpoints,
        )
    }

    /// Returns a watcher of the MIDI 1.0 ports that the service makes for
    /// the endpoints, not started.
    pub(crate) fn port_watcher(self) -> Option<MidiLegacyPortDeviceWatcher> {
        MidiLegacyPortDeviceWatcher::Create()
    }

    /// Returns whether the API is Windows' own copy, and not one beside the
    /// app.
    #[cfg(test)]
    pub(crate) fn is_system_copy(self) -> bool {
        windows_core::factory::<ServiceApi, IMidiApiStatics2>().is_ok()
            && ServiceApi::IsSystemProvided()
    }

    /// Makes a MIDI 2.0 loopback pair whose endpoints are named `a` and `b`,
    /// and returns the pair's association id, which removes it, or the
    /// service's reason for refusing it.
    #[cfg(test)]
    pub(crate) fn create_loopback(self, a: &str, b: &str) -> Result<windows_core::GUID, String> {
        // The service keeps a loopback's unique id across its sides, puts it
        // in each side's endpoint id, and refuses a second loopback with an
        // id that one already has. So the id holds the test's process and a
        // hash of side A's name: two pairs in one test get two ids, and a
        // pair made again under the same names comes back with the same
        // endpoint ids.
        let hash = a.bytes().fold(0x811C_9DC5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        let unique = format!("hapto{}x{hash:08x}", std::process::id());
        let side =
            |name: &str| MidiLoopbackEndpointDefinition::CreateInstance3(name, name, &unique);
        let config = MidiLoopbackCreationConfig::CreateInstance(
            &side(a).map_err(|e| e.to_string())?,
            &side(b).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let response = MidiLoopbackManager::CreateTransientLoopback(&config)
            .ok_or("the service gave no response")?;
        if response.Success() {
            Ok(config.AssociationId())
        } else {
            Err(response.ErrorMessage())
        }
    }

    /// Removes the loopback pair whose association id is `association`, and
    /// returns whether the service removed it.
    #[cfg(test)]
    pub(crate) fn remove_loopback(self, association: windows_core::GUID) -> bool {
        MidiLoopbackRemovalConfig::CreateInstance(association)
            .ok()
            .and_then(|config| MidiLoopbackManager::RemoveTransientLoopback(&config))
            .is_some_and(|response| response.Success())
    }

    /// Makes a virtual device from `config`, or returns `None` if the service
    /// refuses it. The device lasts while a connection to its own side is
    /// open.
    ///
    /// The service refuses a device whose product instance id another has,
    /// and every device that the process makes after that refusal fails too.
    pub(crate) fn create_virtual_device(
        self,
        config: &MidiVirtualDeviceCreationConfig,
    ) -> Option<MidiVirtualDevice> {
        MidiVirtualDeviceManager::CreateVirtualDevice(config)
    }

    /// Returns whether the service has its transport for virtual devices,
    /// which makes the app's own endpoints.
    pub(crate) fn makes_virtual_devices(self) -> bool {
        MidiVirtualDeviceManager::IsTransportAvailable()
    }

    /// Returns the id of `device`'s client side, which other apps list, or
    /// an empty string while the service hasn't made it.
    pub(crate) fn client_side_of(self, device: &MidiVirtualDevice) -> String {
        MidiVirtualDeviceManager::GetAssociatedClientEndpointDeviceId(device.AssociationId())
    }

    /// Returns whether Windows MIDI Services is set to its Hybrid mode, in
    /// which devices on MIDI 1.0 drivers reach only WinMM.
    pub(crate) fn is_hybrid(self) -> bool {
        self.mode() == MidiApiMode::HybridLegacyMode
    }

    /// Returns the mode that Windows MIDI Services is set to, a registry
    /// value, so the service needn't run.
    fn mode(self) -> MidiApiMode {
        ServiceApi::GetCurrentlySelectedApiMode()
    }
}

/// Returns whether this PC can use Windows MIDI Services. The first call
/// checks, and later calls return its answer.
///
/// None of the checks waits for the service to start.
pub(crate) fn detect() -> Result<Detected, ApiError> {
    static DETECTED: OnceLock<Result<Detected, ApiError>> = OnceLock::new();
    *DETECTED.get_or_init(check)
}

fn check() -> Result<Detected, ApiError> {
    if !build().is_some_and(supported) {
        return Err(ApiError::OldWindows);
    }
    // A generated call panics when the API is missing, so this loads the API
    // first through a call that returns an error.
    windows_core::factory::<ServiceApi, IMidiApiStatics>().map_err(|_| ApiError::NoApi)?;
    let detected = Detected(());
    usable(detected.mode(), service_enabled())?;
    Ok(detected)
}

/// Returns whether Microsoft supports the API on Windows build `build`.
fn supported(build: u32) -> bool {
    build >= FIRST_BUILD
}

/// Returns why Windows MIDI Services can't be used in `mode` with its service
/// `enabled`, if it can't.
///
/// It can in Hybrid mode, where it reaches the devices on the service's own
/// driver, as Microsoft's own detection does.
fn usable(mode: MidiApiMode, enabled: bool) -> Result<(), ApiError> {
    if mode == MidiApiMode::LegacyMode {
        Err(ApiError::LegacyMode)
    } else if enabled {
        Ok(())
    } else {
        Err(ApiError::ServiceOff)
    }
}

/// Returns the Windows build, if it can be read.
///
/// It calls `RtlGetVersion`, because the version that `GetVersionExW`
/// returns depends on the EXE's manifest.
fn build() -> Option<u32> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: `info` is an OSVERSIONINFOW whose size field gives its size, as
    // the call requires, and it lives through the call.
    let status = unsafe { RtlGetVersion(&raw mut info) };
    status.is_ok().then_some(info.dwBuildNumber)
}

/// Returns whether the Windows MIDI service exists and isn't disabled.
///
/// It reads the service's configuration from the service manager, which
/// doesn't start the service.
fn service_enabled() -> bool {
    // SAFETY: the null names ask for this computer's service manager, and
    // the access asks only to connect.
    let manager = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) };
    let Ok(manager) = manager.map(Handle) else {
        return false;
    };
    // SAFETY: `manager` is open, and `SERVICE` is a name that ends in a NUL.
    let service = unsafe { OpenServiceW(manager.0, SERVICE, SERVICE_QUERY_CONFIG) };
    let Ok(service) = service.map(Handle) else {
        return false;
    };
    start_type(&service).is_some_and(|start| start != SERVICE_DISABLED)
}

/// Returns how the service starts, if its configuration can be read.
fn start_type(service: &Handle) -> Option<SERVICE_START_TYPE> {
    let mut needed = 0_u32;
    // SAFETY: no buffer and no bytes ask only for the size, which the call
    // writes to `needed`.
    let _ = unsafe { QueryServiceConfigW(service.0, None, 0, &raw mut needed) };
    if (needed as usize) < size_of::<QUERY_SERVICE_CONFIGW>() {
        return None;
    }
    // Words, so the configuration is aligned for the pointers it holds.
    let mut words = vec![0_u64; (needed as usize).div_ceil(size_of::<u64>())];
    let config = words.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    // SAFETY: `config` points at at least `needed` writable bytes, aligned to
    // 8, which outlive the call.
    unsafe { QueryServiceConfigW(service.0, Some(config), needed, &raw mut needed) }.ok()?;
    // SAFETY: the call succeeded, so it wrote a whole QUERY_SERVICE_CONFIGW at
    // `config`.
    Some(unsafe { (*config).dwStartType })
}

/// A handle from the service manager, closed when it drops.
struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and nothing uses it after this.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_api_is_supported_from_build_26200() {
        assert!(!supported(26100), "Windows 11 24H2");
        assert!(supported(26200), "Windows 11 25H2");
        assert!(supported(26300));
    }

    #[test]
    fn legacy_mode_and_a_disabled_service_rule_it_out_and_hybrid_mode_does_not() {
        use MidiApiMode as Mode;
        assert_eq!(usable(Mode::FullWindowsMidiServicesMode, true), Ok(()));
        assert_eq!(usable(Mode::HybridLegacyMode, true), Ok(()));
        assert_eq!(usable(Mode::LegacyMode, true), Err(ApiError::LegacyMode));
        let off = usable(Mode::FullWindowsMidiServicesMode, false);
        assert_eq!(off, Err(ApiError::ServiceOff));
    }

    #[test]
    fn detection_returns_on_any_pc_without_a_panic() {
        // On a PC that can't use the API, such as CI's Windows Server,
        // `detect` returns the reason from the first check that fails, and
        // makes no generated call.
        let _ = detect();
        let _ = service_enabled();
        assert!(build().is_some());
    }
}
