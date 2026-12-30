//! The CoreMIDI backend, which opens a Mac's MIDI devices.
//!
//! CoreMIDI shares each device with every app that connects to it, and it
//! carries MIDI 1.0 and MIDI 2.0 alike. The app has one CoreMIDI client,
//! which `client` makes. Each open input is an input port of that client,
//! connected to the device's source. Each open output is an output port,
//! with a thread that hands the device's destination what the audio thread
//! sends.
//!
//! The app's own endpoints, which `own` makes, are UMP endpoints of
//! CoreMIDI's on macOS 15 and later, which the list leaves out.
//!
//! The `unsafe` calls are into CoreMIDI, its Objective-C classes and the
//! system's clock, and each has a `SAFETY` comment that says why it is
//! sound.

mod client;
mod endpoint;
mod events;
mod input;
mod output;
mod own;
mod signal;
#[cfg(test)]
mod tests;
mod time;
mod watch;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use endpoint::{Endpoint, Shown};
pub(crate) use input::Input;
pub(crate) use output::Output;
pub(crate) use own::Endpoint as OwnEndpoint;
pub(crate) use signal::Signal;
use watch::Watch;

use crate::id::{Device, DeviceId, Direction, Places};
use crate::{ApiError, MidiApi};

/// CoreMIDI's list, and the watch that marks it when it may have changed.
#[derive(Debug)]
pub(crate) struct Reader {
    /// Marks the list at each of CoreMIDI's change notifications.
    _watch: Watch,
}

impl Reader {
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Option<Reader> {
        Some(Reader {
            _watch: Watch::new(marked),
        })
    }

    pub(crate) fn with_api(api: MidiApi, marked: Arc<AtomicBool>) -> Result<Reader, ApiError> {
        match api {
            MidiApi::CoreMidi => Ok(Reader {
                _watch: Watch::new(marked),
            }),
            _ => Err(ApiError::NotOnThisSystem),
        }
    }

    pub(crate) fn api(&self) -> MidiApi {
        MidiApi::CoreMidi
    }

    pub(crate) fn list(&self) -> Vec<Device> {
        watch::looked();
        list()
    }

    /// Returns `false`, because CoreMIDI's notifications may never come, as
    /// `watch` says.
    pub(crate) fn is_watched(&self) -> bool {
        false
    }
}

/// Returns every device, inputs first, each in CoreMIDI's order.
pub(crate) fn list() -> Vec<Device> {
    [Direction::Input, Direction::Output]
        .into_iter()
        .flat_map(devices_of)
        .map(|(device, _)| device)
        .collect()
}

/// Returns the endpoint that `id` names in `direction` now, if the list has
/// it. The app's own endpoints aren't in the list, and their devices for
/// other apps, which only a test opens, are found by ids of their own.
fn find(direction: Direction, id: &DeviceId) -> Option<Endpoint> {
    devices_of(direction)
        .into_iter()
        .find(|(device, _)| device.id() == id)
        .map(|(_, endpoint)| endpoint)
        .or_else(|| own::others_side(direction, id))
}

/// Returns the devices of `direction`, each with its endpoint, without the
/// app's own endpoints.
fn devices_of(direction: Direction) -> Vec<(Device, Endpoint)> {
    static INPUTS: Mutex<Places<Endpoint>> = Mutex::new(Places::new());
    static OUTPUTS: Mutex<Places<Endpoint>> = Mutex::new(Places::new());
    // The app's client is made before the list is read, in case CoreMIDI
    // ties its notifications to the thread of the process's first call of
    // any kind, not only of its first client's. Without one no device opens,
    // and the calls below may hang where the server didn't answer.
    if client::get().is_err() {
        return Vec::new();
    }
    let places = match direction {
        Direction::Input => &INPUTS,
        Direction::Output => &OUTPUTS,
    };
    // Taken before the list is read, so an older read never frees the place of
    // an endpoint that came after it.
    let mut places = places.lock().unwrap_or_else(PoisonError::into_inner);
    let listed: Vec<(String, Shown)> = Endpoint::listed(direction)
        .into_iter()
        .filter(|shown| !own::holds(shown.endpoint))
        .map(|shown| (shown.endpoint.key(shown.id, &shown.name), shown))
        .collect();
    places.keep(|key, endpoint| {
        let mut listed = listed.iter();
        listed.any(|(of, shown)| of == key && shown.endpoint == *endpoint)
    });
    listed
        .into_iter()
        .map(|(key, Shown { endpoint, name, .. })| {
            let id = DeviceId::new(direction, &key, places.place(&key, endpoint));
            let device = Device::new(id, name, direction);
            (device.with_entity(endpoint.entity(direction)), endpoint)
        })
        .collect()
}

/// Returns, for each of `devices`, the product instance id of the UMP
/// endpoint whose source or destination it is: the tag that an app's own
/// endpoint made with hapto puts on its sides, which another process reads
/// at once, or else what CoreMIDI's list of UMP endpoints says.
pub(crate) fn endpoint_ids(devices: &[Device]) -> Vec<Option<String>> {
    let listed = own::listed_endpoints();
    // Read once, because each read asks CoreMIDI for every device.
    let mut sides = devices_of(Direction::Input);
    sides.extend(devices_of(Direction::Output));
    devices
        .iter()
        .map(|device| {
            let (_, side) = sides.iter().find(|(other, _)| other.id() == device.id())?;
            side.product_instance_id().or_else(|| {
                listed
                    .iter()
                    .find(|endpoint| endpoint.source == side.0 || endpoint.destination == side.0)
                    .map(|endpoint| endpoint.product_instance_id.clone())
            })
        })
        .collect()
}

/// Returns `id` as CoreMIDI lists a product instance id: as it is.
pub(crate) fn listed_id(id: &str) -> String {
    id.to_owned()
}
