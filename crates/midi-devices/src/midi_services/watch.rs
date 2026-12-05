//! The endpoint watcher and the MIDI 1.0 port watcher, whose handlers keep
//! what the list reads and mark every list when what it reads changes.
//!
//! The API calls the handlers on thread-pool threads of the app's own
//! process, so what they keep is behind a lock. Microsoft advises taking the
//! MIDI 1.0 ports from their own watcher, because the service makes them as
//! separate devices whose notifications aren't ordered with the endpoint's.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows_core::EventRevoker;

use super::bindings::{
    Midi1PortFlow, MidiEndpointDeviceInformation, MidiEndpointDeviceWatcher,
    MidiEndpointNativeDataFormat, MidiFunctionBlockDirection, MidiGroup,
    MidiGroupTerminalBlockDirection, MidiLegacyPortDeviceInformation, MidiLegacyPortDeviceWatcher,
};
use super::detect::Detected;
use super::endpoints::{Cable, Endpoint, Flow, Found, Kind, Place, Port};
use super::guarded;
use super::worker::{self, ServiceState};
use crate::id::{Device, DeviceId, Direction};
use crate::marks::{Mark, Marks};

/// What the watchers have found.
static FOUND: Mutex<Found> = Mutex::new(Found::new());

/// The lists that read what the watchers found.
static LISTS: Marks = Marks::new();

/// Returns the devices that the endpoints give.
pub(super) fn devices() -> Vec<Device> {
    found().devices()
}

/// Returns where the device `id` is in the service, if the list holds it.
pub(super) fn place(id: &DeviceId) -> Option<Place> {
    found().place(id)
}

/// Returns whether more than one app can have the endpoint `id` open at once,
/// or `None` if the list no longer holds it.
pub(super) fn is_multi_client(id: &str) -> Option<bool> {
    found()
        .endpoints
        .get(id)
        .map(|endpoint| endpoint.multi_client)
}

/// Returns a mark that sets `marked` whenever what the list reads changes,
/// until it drops.
pub(super) fn mark(marked: Arc<AtomicBool>) -> Mark {
    LISTS.add(marked)
}

/// The running watchers, and their handlers, which stay registered while
/// they live.
pub(super) struct Watchers {
    _endpoints: MidiEndpointDeviceWatcher,
    _ports: MidiLegacyPortDeviceWatcher,
    _handlers: [EventRevoker; 8],
}

/// Starts both watchers, which find everything that is there now and then
/// follow the changes, or returns `None` if either can't start.
pub(super) fn start(detected: Detected) -> Option<Watchers> {
    let endpoints = detected.endpoint_watcher()?;
    let ports = detected.port_watcher()?;
    let handlers = [
        endpoints
            .Added(|_, args| {
                guarded(|| {
                    if let Some(info) = args.as_ref().and_then(|args| args.AddedDevice()) {
                        static ARRIVALS: AtomicU64 = AtomicU64::new(0);
                        let arrival = ARRIVALS.fetch_add(1, Ordering::Relaxed);
                        let endpoint = read(&info, format(&info), arrival);
                        change(|found| found.endpoints.add(endpoint));
                    }
                });
            })
            .ok()?,
        endpoints
            .Updated(|_, args| {
                guarded(|| {
                    if let Some(info) = args.as_ref().and_then(|args| args.UpdatedDevice()) {
                        update(&info);
                    }
                });
            })
            .ok()?,
        endpoints
            .Removed(|_, args| {
                guarded(|| {
                    if let Some(info) = args.as_ref().and_then(|args| args.RemovedDevice()) {
                        change(|found| found.endpoints.remove(&info.EndpointDeviceId()));
                    }
                });
            })
            .ok()?,
        endpoints.Stopped(|_, _| stopped()).ok()?,
        ports
            .Added(|_, args| {
                guarded(|| {
                    if let Some(info) = args.as_ref().and_then(|args| args.AddedDevice()) {
                        change(|found| found.ports.add(port(&info)));
                    }
                });
            })
            .ok()?,
        ports
            .Updated(|_, args| {
                guarded(|| {
                    if let Some(info) = args.as_ref().and_then(|args| args.UpdatedDevice()) {
                        change(|found| found.ports.update(port(&info)));
                    }
                });
            })
            .ok()?,
        ports
            .Removed(|_, args| {
                guarded(|| {
                    if let Some(info) = args.as_ref().and_then(|args| args.RemovedDevice()) {
                        change(|found| found.ports.remove(&info.PortDeviceId()));
                    }
                });
            })
            .ok()?,
        ports.Stopped(|_, _| stopped()).ok()?,
    ];
    endpoints.Start();
    ports.Start();
    Some(Watchers {
        _endpoints: endpoints,
        _ports: ports,
        _handlers: handlers,
    })
}

fn found() -> MutexGuard<'static, Found> {
    FOUND.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Applies `edit` to what the watchers found, and marks every list if it
/// changed what the list reads.
fn change(edit: impl FnOnce(&mut Found) -> bool) {
    let changed = edit(&mut found());
    if changed {
        LISTS.mark_all();
    }
}

/// Keeps what the service now says of the endpoint `info`, if it is still
/// kept. Its format and arrival are kept from when it was found, because the
/// transport that sets the format doesn't change.
fn update(info: &MidiEndpointDeviceInformation) {
    let id = info.EndpointDeviceId();
    let Some((format, arrival)) = found()
        .endpoints
        .get(&id)
        .map(|kept| (Format::of(&kept.kind), kept.arrival))
    else {
        return;
    };
    let endpoint = read(info, format, arrival);
    change(|found| found.endpoints.update(endpoint));
}

/// Marks the backend unavailable when a watcher stops, which it does only if
/// Windows' device enumeration fails, so a later list reads through WinMM.
fn stopped() {
    guarded(|| worker::report(ServiceState::Unavailable));
}

/// Whether an endpoint carries MIDI 1.0 bytes or UMP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Midi1,
    Midi2,
}

impl Format {
    fn of(kind: &Kind) -> Format {
        match kind {
            Kind::Midi1(_) => Format::Midi1,
            Kind::Midi2(_) => Format::Midi2,
        }
    }
}

/// Returns what the transport of the endpoint `info` carries. An endpoint
/// whose transport doesn't say is taken as UMP, as Microsoft's own filter
/// takes it.
fn format(info: &MidiEndpointDeviceInformation) -> Format {
    match info
        .GetTransportSuppliedInfo()
        .map(|transport| transport.NativeDataFormat())
    {
        Some(MidiEndpointNativeDataFormat::Midi1ByteFormat) => Format::Midi1,
        _ => Format::Midi2,
    }
}

/// Returns what the list needs to know of the endpoint `info`, read as
/// `format`, which the watcher added as `arrival`. An endpoint without the
/// transport's information is taken to allow more than one app.
fn read(info: &MidiEndpointDeviceInformation, format: Format, arrival: u64) -> Endpoint {
    Endpoint {
        id: info.EndpointDeviceId(),
        name: info.Name(),
        kind: match format {
            Format::Midi1 => Kind::Midi1(cables(info)),
            Format::Midi2 => Kind::Midi2(flow(info)),
        },
        multi_client: info
            .GetTransportSuppliedInfo()
            .is_none_or(|transport| transport.SupportsMultiClient()),
        arrival,
    }
}

/// Returns a MIDI 1.0 endpoint's cables, one for each group terminal block.
fn cables(info: &MidiEndpointDeviceInformation) -> Vec<Cable> {
    info.GetGroupTerminalBlocks()
        .iter()
        .flatten()
        .map(|block| Cable {
            name: block.Name(),
            group: index(block.FirstGroup()),
            flow: block.Direction().into(),
        })
        .collect()
}

/// Returns the way that a MIDI 2.0 endpoint carries messages.
///
/// The service adds the function blocks one at a time as the device
/// describes them, so they count only once every block that the endpoint
/// declares has come, and the group terminal blocks count until then. A
/// function block that is inactive, or whose direction isn't set, doesn't
/// count.
fn flow(info: &MidiEndpointDeviceInformation) -> Flow {
    let declared = info
        .GetDeclaredEndpointInfo()
        .map_or(0, |declared| declared.DeclaredFunctionBlockCount());
    let blocks: Vec<_> = info.GetDeclaredFunctionBlocks().iter().flatten().collect();
    if declared > 0 && blocks.len() == usize::from(declared) {
        return Flow::of(
            blocks
                .iter()
                .filter(|block| block.IsActive())
                .filter_map(|block| function_flow(block.Direction())),
        );
    }
    Flow::of(
        info.GetGroupTerminalBlocks()
            .iter()
            .flatten()
            .map(|block| block.Direction().into()),
    )
}

/// Returns what the list needs to know of the MIDI 1.0 port `info`.
fn port(info: &MidiLegacyPortDeviceInformation) -> Port {
    Port {
        id: info.PortDeviceId(),
        endpoint: info.AssociatedEndpointDeviceId(),
        group: index(info.Group()),
        direction: if info.Flow() == Midi1PortFlow::MidiMessageSource {
            Direction::Input
        } else {
            Direction::Output
        },
        name: info.Name(),
    }
}

/// Returns the index of `group`, from 0.
fn index(group: Option<MidiGroup>) -> u8 {
    group.map_or(0, |group| group.Index())
}

/// Returns the flow of a function block whose direction is `direction`, or
/// `None` if it isn't set.
fn function_flow(direction: MidiFunctionBlockDirection) -> Option<Flow> {
    match direction {
        MidiFunctionBlockDirection::BlockOutput => Some(Flow::In),
        MidiFunctionBlockDirection::BlockInput => Some(Flow::Out),
        MidiFunctionBlockDirection::Bidirectional => Some(Flow::Both),
        _ => None,
    }
}

impl From<MidiGroupTerminalBlockDirection> for Flow {
    fn from(direction: MidiGroupTerminalBlockDirection) -> Flow {
        match direction {
            MidiGroupTerminalBlockDirection::BlockOutput => Flow::In,
            MidiGroupTerminalBlockDirection::BlockInput => Flow::Out,
            _ => Flow::Both,
        }
    }
}
