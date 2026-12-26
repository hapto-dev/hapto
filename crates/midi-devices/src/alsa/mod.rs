//! The ALSA backend, which opens Linux's MIDI devices through the sequencer.
//!
//! The sequencer shares each device with every app that subscribes to it.
//! The `unsafe` calls are in `seq`, into alsa-lib, and in `signal` and
//! `worker`, into libc's eventfd and ppoll, and each says why it is sound.
//!
//! Each open device owns a sequencer client of the app's, as a WinMM device
//! owns what it opens. The client has one port, connected to the device's,
//! and a thread that waits on it. An input's client speaks the device's own
//! MIDI version, so the kernel translates nothing, and an output's speaks
//! MIDI 1.0. No other app may subscribe to the app's ports, so no list holds
//! one.

mod backlog;
mod input;
mod output;
mod seq;
mod signal;
#[cfg(test)]
mod tests;
mod watch;
mod worker;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

pub(crate) use input::Input;
pub(crate) use output::Output;
use seq::{Address, Caps, Client, PortEntry, Streams, Version};
pub(crate) use signal::Signal;
use watch::Watch;

use crate::endpoint::{EndpointError, EndpointInfo};
use crate::id::{Device, DeviceId, Direction};
use crate::{ApiError, MidiApi};

/// An endpoint of the app's own, which the ALSA backend doesn't make yet,
/// though the sequencer can make UMP endpoints where the kernel supports
/// them.
#[derive(Debug)]
pub(crate) struct OwnEndpoint(std::convert::Infallible);

impl OwnEndpoint {
    pub(crate) fn new(_info: &EndpointInfo) -> Result<OwnEndpoint, EndpointError> {
        Err(EndpointError::NotOnThisSystem)
    }

    pub(crate) fn is_gone(&self) -> bool {
        match self.0 {}
    }

    pub(crate) fn others_devices(&self) -> Vec<Device> {
        match self.0 {}
    }
}

/// The sequencer's list, and the watch that marks it when it may have
/// changed.
#[derive(Debug)]
pub(crate) struct Reader {
    /// Keeps the System client's announcements coming, or `None` if the
    /// sequencer can't be watched.
    watch: Option<Watch>,
}

impl Reader {
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Option<Reader> {
        Some(Reader {
            watch: Watch::new(marked),
        })
    }

    pub(crate) fn with_api(api: MidiApi, marked: Arc<AtomicBool>) -> Result<Reader, ApiError> {
        match api {
            MidiApi::Alsa => Ok(Reader {
                watch: Watch::new(marked),
            }),
            _ => Err(ApiError::NotOnThisSystem),
        }
    }

    pub(crate) fn api(&self) -> MidiApi {
        MidiApi::Alsa
    }

    pub(crate) fn list(&self) -> Vec<Device> {
        list()
    }

    pub(crate) fn is_watched(&self) -> bool {
        self.watch.is_some()
    }
}

/// A listed port, with its address, name, key and client's MIDI version.
#[derive(Debug, Clone)]
pub(crate) struct Listed {
    address: Address,
    name: String,
    key: String,
    /// The port's place among those with its key.
    place: usize,
    version: Version,
    caps: Caps,
    /// The sound card that the port is on, or `None` for another app's port.
    card: Option<u32>,
    /// Whether the port is the card's own, and not a virtual card's.
    is_hardware: bool,
}

/// Returns every device, inputs first, each in the sequencer's order.
pub(crate) fn list() -> Vec<Device> {
    let listed = listed();
    [Direction::Input, Direction::Output]
        .into_iter()
        .flat_map(|direction| devices_of(&listed, direction))
        .map(|(device, _)| device)
        .collect()
}

/// Returns the port that `id` names in `direction` now.
///
/// It reads the list again, because a client's number moves when it comes
/// back.
pub(crate) fn find(direction: Direction, id: &DeviceId) -> Option<Listed> {
    let listed = listed();
    devices_of(&listed, direction)
        .into_iter()
        .find(|(device, _)| device.id() == id)
        .map(|(_, port)| port.clone())
}

/// Returns whether `device` is still the port at `address`.
///
/// An open asks this once it is connected. The port may leave between the
/// open's look and its connection, and another port, or the open's own, may
/// then have the address. A port that leaves later is announced.
fn is_at(device: &Device, address: Address) -> bool {
    find(device.direction(), device.id()).is_some_and(|port| port.address == address)
}

/// Returns the devices of `direction`, each with its port.
fn devices_of(listed: &[Listed], direction: Direction) -> Vec<(Device, &Listed)> {
    listed
        .iter()
        .filter(|port| port.caps.allows(direction))
        .map(|port| {
            let id = DeviceId::new(direction, &port.key, port.place);
            (Device::new(id, port.name.clone(), direction), port)
        })
        .collect()
}

/// The place of each listed port among those with its key, kept from one read
/// of the list to the next, so a port keeps its id when another with its key
/// leaves.
#[derive(Debug)]
struct Places(Vec<(String, Address, usize)>);

impl Places {
    /// Gives each of `ports` the place that it had, or the first free one if
    /// it is new, and forgets every port that isn't among them.
    fn set(&mut self, ports: &mut [Listed]) {
        self.0.retain(|(key, address, _)| {
            ports
                .iter()
                .any(|port| port.key == *key && port.address == *address)
        });
        for port in ports {
            let of_its_key = || self.0.iter().filter(|(key, ..)| *key == port.key);
            let had = of_its_key().find(|(_, address, _)| *address == port.address);
            port.place = if let Some((.., place)) = had {
                *place
            } else {
                let is_free = |place: &usize| of_its_key().all(|(.., taken)| taken != place);
                let place = (0..).find(is_free).unwrap_or(0);
                self.0.push((port.key.clone(), port.address, place));
                place
            };
        }
    }
}

/// Returns every port that the list holds, in the sequencer's order.
///
/// A client that the app keeps reads them, because opening and closing one
/// for each read would itself mark the list as changed. If that client
/// can't open, the next call tries again, because the sequencer may appear
/// once its module loads or the user's session gets access to it.
fn listed() -> Vec<Listed> {
    static LISTER: Mutex<Option<Client>> = Mutex::new(None);
    static PLACES: Mutex<Places> = Mutex::new(Places(Vec::new()));
    let entries = {
        let mut lister = LISTER.lock().unwrap_or_else(PoisonError::into_inner);
        if lister.is_none() {
            *lister = Client::open(Streams::Input, Version::Legacy).ok();
        }
        match lister.as_ref() {
            Some(client) => client.ports(),
            None => return Vec::new(),
        }
    };
    let ump = seq::has_ump();
    let mut cards = HashMap::new();
    let mut listed: Vec<Listed> = entries
        .iter()
        .filter(|entry| is_listed(entry, &entries, ump))
        .map(|entry| Listed {
            address: entry.address,
            name: name(entry),
            key: key(entry, &mut cards),
            place: 0,
            version: entry.version,
            caps: entry.caps,
            card: entry.card,
            is_hardware: entry.is_hardware,
        })
        .collect();
    let mut places = PLACES.lock().unwrap_or_else(PoisonError::into_inner);
    places.set(&mut listed);
    listed
}

/// Returns whether `entry`, one of `entries`, is a device, a port other
/// than the System client's that another app may subscribe to.
///
/// A MIDI 2.0 device's client has a port for its whole endpoint and one for
/// each group. If the app's clients can speak UMP (`ump`), the endpoint's
/// port is listed, so the device opens once with all its groups. If not,
/// the groups' ports are.
fn is_listed(entry: &PortEntry, entries: &[PortEntry], ump: bool) -> bool {
    if entry.address.client == seq::SYSTEM || entry.caps.is_hidden() {
        return false;
    }
    let has_endpoint = entries
        .iter()
        .any(|port| port.address.client == entry.address.client && port.caps.is_endpoint());
    !has_endpoint || entry.caps.is_endpoint() == ump
}

/// Returns the port's name, or its client's for a MIDI 2.0 device's
/// endpoint, whose port is named for its protocol.
fn name(entry: &PortEntry) -> String {
    if entry.caps.is_endpoint() {
        entry.client_name.clone()
    } else {
        entry.name.clone()
    }
}

/// Returns the key that identifies a port from one read of the list to the
/// next.
///
/// A card's port is keyed by its card and its port number, and a software
/// port by its client's name and its own. `cards` caches each card's part
/// of the key for the read.
fn key(entry: &PortEntry, cards: &mut HashMap<u32, String>) -> String {
    match entry.card {
        Some(card) => {
            let place = cards.entry(card).or_insert_with(|| card_key(card));
            format!("{place}:{}", entry.address.port)
        }
        None => format!("{}:{}", entry.client_name, entry.name),
    }
}

/// Returns sound card `card`'s part of its ports' keys, found in sysfs so it
/// survives the card's renumbering.
///
/// A USB card whose device has a serial number is keyed by that device, so
/// a keyboard keeps its key in any socket. Any other card is keyed by its
/// place on its bus.
fn card_key(card: u32) -> String {
    match std::fs::canonicalize(format!("/sys/class/sound/card{card}/device")) {
        Ok(path) => usb_key(&path).unwrap_or_else(|| path.display().to_string()),
        // A card that sysfs can't place keeps its number, which renumbering
        // may change.
        Err(_) => format!("card{card}"),
    }
}

/// Returns the key of the card on the USB interface at `interface` in sysfs,
/// if the interface's device has a serial number.
///
/// It holds the device's vendor, product and serial, and which of its
/// interfaces the card is on.
fn usb_key(interface: &Path) -> Option<String> {
    // An interface's folder, inside its device's, is named
    // `<bus>-<ports>:<configuration>.<interface>`.
    let (_, which) = interface.file_name()?.to_str()?.split_once(':')?;
    let device = interface.parent()?;
    let read = |name: &str| {
        let text = std::fs::read_to_string(device.join(name)).ok()?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    Some(format!(
        "usb:{}:{}:{}:{which}",
        read("idVendor")?,
        read("idProduct")?,
        read("serial")?
    ))
}

/// Returns, for each of `devices`, the product instance id of the UMP
/// endpoint that it belongs to, which this backend never knows.
pub(crate) fn endpoint_ids(devices: &[Device]) -> Vec<Option<String>> {
    vec![None; devices.len()]
}

/// Returns `id` as the system lists a product instance id: as it is.
pub(crate) fn listed_id(id: &str) -> String {
    id.to_owned()
}
