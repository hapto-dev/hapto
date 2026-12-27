//! The endpoints and MIDI 1.0 ports that Windows MIDI Services lists, as its
//! watchers last described them, and the devices that they become.
//!
//! A MIDI 1.0 endpoint is a device for each cable in each direction, so a
//! four-cable interface is four inputs and four outputs, as on WinMM. A cable
//! takes the name of its MIDI 1.0 port, which follows the PC's naming setting
//! as WinMM's names do. A MIDI 2.0 endpoint is one device in each direction
//! that it carries, with all its groups, and takes the endpoint's name.
//!
//! A device's key is the service's id for its endpoint, and a cable's adds
//! its group, both after [`KEY_PREFIX`].

use crate::endpoint::stream::is_stream;
use crate::group::{group_of, on_group, on_group_1};
use crate::id::{Device, DeviceId, Direction, named};
use crate::outputs::Takes;

/// The start of every device's key. WinMM keys the MIDI 1.0 port that the
/// service makes for an endpoint by the endpoint's id when the port has no
/// driver of its own, as the General MIDI Synth's doesn't, so without it a
/// WinMM device and one of these could have the same id.
const KEY_PREFIX: &str = "wms:";

/// Returns whether the device `id` has a key of this backend.
pub(super) fn is_key_of(id: &DeviceId) -> bool {
    id.as_str()
        .split_once(':')
        .is_some_and(|(_, key)| key.starts_with(KEY_PREFIX))
}

/// What the watchers have found: the endpoints, and the MIDI 1.0 ports that
/// the service makes for them.
#[derive(Debug)]
pub(super) struct Found {
    pub(super) endpoints: Table<Endpoint>,
    pub(super) ports: Table<Port>,
}

impl Found {
    pub(super) const fn new() -> Found {
        Found {
            endpoints: Table::new(),
            ports: Table::new(),
        }
    }

    /// Returns the devices that the endpoints give, inputs first, each in
    /// the order that the endpoints were found.
    pub(super) fn devices(&self) -> Vec<Device> {
        self.listed()
            .into_iter()
            .map(|(device, _)| device)
            .collect()
    }

    /// Returns where the device `id` is in the service, if an endpoint gives
    /// it.
    pub(super) fn place(&self, id: &DeviceId) -> Option<Place> {
        self.listed()
            .into_iter()
            .find(|(device, _)| device.id() == id)
            .map(|(_, place)| place)
    }

    /// Returns whether the endpoint at `place` is still there and gives a
    /// device in `direction` on its route. It builds no other endpoint's
    /// devices, because every open port asks at every tick.
    pub(super) fn holds(&self, direction: Direction, place: &Place) -> bool {
        self.endpoints.get(&place.endpoint).is_some_and(|endpoint| {
            let entries = self.entries(endpoint, direction);
            entries.iter().any(|(_, _, at)| at == place)
        })
    }

    /// Returns each device that the endpoints give, with its place, inputs
    /// first.
    fn listed(&self) -> Vec<(Device, Place)> {
        [Direction::Input, Direction::Output]
            .into_iter()
            .flat_map(|direction| {
                let entries = self
                    .endpoints
                    .iter()
                    .flat_map(|endpoint| self.entries(endpoint, direction));
                named(direction, entries)
            })
            .collect()
    }

    /// Returns the name, key and place of each device that `endpoint` gives
    /// in `direction`.
    fn entries(&self, endpoint: &Endpoint, direction: Direction) -> Vec<(String, String, Place)> {
        match &endpoint.kind {
            // An endpoint whose transport describes no cable still has one.
            Kind::Midi1(cables) if cables.is_empty() => {
                vec![self.cable_entry(endpoint, &Cable::only(), direction)]
            }
            Kind::Midi1(cables) => cables
                .iter()
                .filter(|cable| cable.flow.carries(direction))
                .map(|cable| self.cable_entry(endpoint, cable, direction))
                .collect(),
            Kind::Midi2(flow, _) if flow.carries(direction) => {
                let key = format!("{KEY_PREFIX}{}", endpoint.id);
                vec![(endpoint.name.clone(), key, endpoint.place(Route::All))]
            }
            Kind::Midi2(..) => Vec::new(),
        }
    }

    /// Returns the name, key and place of `cable` of `endpoint` in
    /// `direction`. The name is its MIDI 1.0 port's, or else its block's, or
    /// else the endpoint's.
    fn cable_entry(
        &self,
        endpoint: &Endpoint,
        cable: &Cable,
        direction: Direction,
    ) -> (String, String, Place) {
        let port = self.ports.iter().find(|port| {
            port.endpoint.eq_ignore_ascii_case(&endpoint.id)
                && port.group == cable.group
                && port.direction == direction
        });
        let name = match port {
            Some(port) => port.name.clone(),
            None if cable.name.is_empty() => endpoint.name.clone(),
            None => cable.name.clone(),
        };
        let key = format!("{KEY_PREFIX}{}:{}", endpoint.id, cable.group);
        (name, key, endpoint.place(Route::Cable(cable.group)))
    }
}

/// Where a device is in the service: the endpoint that gives it, and which of
/// the endpoint's messages reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Place {
    /// The service's id for the endpoint.
    pub(super) endpoint: String,
    pub(super) route: Route,
    /// The endpoint's [`arrival`](Endpoint::arrival).
    pub(super) arrival: u64,
}

/// Which of an endpoint's messages reach one of its devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    /// Every message, on its own group, for a MIDI 2.0 endpoint's device.
    All,
    /// The messages on this group, from 0, for a MIDI 1.0 cable.
    Cable(u8),
    /// Every message but the UMP Stream messages, on its own group, for one
    /// of the app's own endpoints, whose stream messages it replies to
    /// itself.
    Own,
}

impl Route {
    /// Returns the packet `words` as it reaches the device on this route, or
    /// `None` if it doesn't reach the device.
    ///
    /// A MIDI 2.0 endpoint's device takes every packet as it came, as on ALSA
    /// and CoreMIDI. A cable takes the packets on its group and moves them to
    /// group 1, as a WinMM port's packets are.
    pub(super) fn pass(self, words: [u32; 4]) -> Option<[u32; 4]> {
        let [first, ..] = words;
        match self {
            Route::All => Some(words),
            Route::Cable(cable) if group_of(first) == Some(cable) => Some(on_group_1(words)),
            Route::Cable(_) => None,
            Route::Own if is_stream(first) => None,
            Route::Own => Some(words),
        }
    }

    /// Returns the packet `words` as it goes out to the device on this route:
    /// as it is to a MIDI 2.0 endpoint's device, and on its group to a cable.
    pub(super) fn onto(self, words: [u32; 4]) -> [u32; 4] {
        match self {
            Route::All | Route::Own => words,
            Route::Cable(cable) => on_group(cable, words),
        }
    }
}

/// Things that the watchers found, in the order that they were first found,
/// each under its id.
#[derive(Debug)]
pub(super) struct Table<T>(Vec<T>);

/// Something that a watcher finds, which it names by an id.
pub(super) trait Identified {
    fn id(&self) -> &str;
}

impl<T: Identified + PartialEq> Table<T> {
    const fn new() -> Table<T> {
        Table(Vec::new())
    }

    /// Keeps `item` in place of the one with its id, or else at the end, and
    /// returns whether that changed the table.
    pub(super) fn add(&mut self, item: T) -> bool {
        match self.0.iter_mut().find(|kept| kept.id() == item.id()) {
            Some(kept) => replace(kept, item),
            None => {
                self.0.push(item);
                true
            }
        }
    }

    /// Keeps `item` in place of the one with its id, and returns whether
    /// that changed the table. An update for an id that the table doesn't
    /// hold is dropped, because a removal can overtake the update that came
    /// before it.
    pub(super) fn update(&mut self, item: T) -> bool {
        self.0
            .iter_mut()
            .find(|kept| kept.id() == item.id())
            .is_some_and(|kept| replace(kept, item))
    }

    /// Drops the item whose id is `id`, and returns whether the table held
    /// one.
    pub(super) fn remove(&mut self, id: &str) -> bool {
        let before = self.0.len();
        self.0.retain(|kept| kept.id() != id);
        self.0.len() != before
    }

    pub(super) fn get(&self, id: &str) -> Option<&T> {
        self.0.iter().find(|kept| kept.id() == id)
    }

    /// Returns the ids of what the table holds.
    pub(super) fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(Identified::id)
    }

    fn iter(&self) -> std::slice::Iter<'_, T> {
        self.0.iter()
    }
}

/// Puts `item` in `kept`'s place, and returns whether they differ.
fn replace<T: PartialEq>(kept: &mut T, item: T) -> bool {
    let changed = *kept != item;
    *kept = item;
    changed
}

/// What the list needs to know of one endpoint.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Endpoint {
    /// The service's id for the endpoint, which it keeps for a USB device
    /// with a serial number in any socket.
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: Kind,
    /// Whether more than one app can have the endpoint open at once.
    pub(super) multi_client: bool,
    /// When the watcher added the endpoint, as a count across the process.
    /// An endpoint that goes and comes back has a new one, so an input that
    /// was open on it can tell that its connection went with it.
    pub(super) arrival: u64,
}

impl Endpoint {
    /// Returns the MIDI that the endpoint takes.
    pub(super) fn takes(&self) -> Takes {
        match self.kind {
            Kind::Midi1(_) => Takes::Midi1,
            Kind::Midi2(_, takes) => takes,
        }
    }

    /// Returns the place of the endpoint's device on `route`.
    fn place(&self, route: Route) -> Place {
        Place {
            endpoint: self.id.clone(),
            route,
            arrival: self.arrival,
        }
    }
}

impl Identified for Endpoint {
    fn id(&self) -> &str {
        &self.id
    }
}

/// What an endpoint's transport carries, and so how it becomes devices.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// MIDI 1.0 bytes, on a cable for each group terminal block.
    Midi1(Vec<Cable>),
    /// Universal MIDI Packets, which flow as the endpoint's blocks say, in
    /// the protocol that the endpoint takes.
    Midi2(Flow, Takes),
}

/// One cable of a MIDI 1.0 endpoint.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Cable {
    /// Its group terminal block's name.
    pub(super) name: String,
    /// Its group, from 0.
    pub(super) group: u8,
    pub(super) flow: Flow,
}

impl Cable {
    /// Returns the one cable of an endpoint that describes none, on group 0
    /// in both directions.
    fn only() -> Cable {
        Cable {
            name: String::new(),
            group: 0,
            flow: Flow::Both,
        }
    }
}

/// One of the MIDI 1.0 ports that the service makes for an endpoint, which
/// WinMM lists too.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Port {
    /// The service's id for the port.
    pub(super) id: String,
    /// The id of the endpoint that the port belongs to.
    pub(super) endpoint: String,
    /// The port's group, from 0.
    pub(super) group: u8,
    pub(super) direction: Direction,
    /// The name that the PC's naming setting picks, as WinMM shows it.
    pub(super) name: String,
}

impl Identified for Port {
    fn id(&self) -> &str {
        &self.id
    }
}

/// Which way a block's messages flow, as the app sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    /// The block sends, so it is one of the app's inputs.
    In,
    /// The block receives, so it is one of the app's outputs.
    Out,
    Both,
}

impl Flow {
    /// Returns the way that blocks with the flows `flows` carry messages
    /// together. With no blocks, an endpoint carries both ways.
    pub(super) fn of(flows: impl IntoIterator<Item = Flow>) -> Flow {
        flows
            .into_iter()
            .reduce(|one, other| if one == other { one } else { Flow::Both })
            .unwrap_or(Flow::Both)
    }

    fn carries(self, direction: Direction) -> bool {
        match self {
            Flow::In => direction == Direction::Input,
            Flow::Out => direction == Direction::Output,
            Flow::Both => true,
        }
    }
}

#[cfg(test)]
mod tests;
