//! The endpoints and MIDI 1.0 ports that Windows MIDI Services lists, as its
//! watchers last described them, and the devices that they become.
//!
//! A MIDI 1.0 endpoint is a device for each cable in each direction, so a
//! four-cable interface is four inputs and four outputs, as on WinMM. A cable
//! takes the name of its MIDI 1.0 port, which follows the PC's naming setting
//! as WinMM's names do. A MIDI 2.0 endpoint is one device in each direction
//! that it carries, with all its groups, and takes the endpoint's name.

use crate::id::{Device, Direction, named};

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
        [Direction::Input, Direction::Output]
            .into_iter()
            .flat_map(|direction| {
                let entries = self
                    .endpoints
                    .iter()
                    .flat_map(|endpoint| self.entries(endpoint, direction))
                    .collect();
                named(direction, entries)
            })
            .collect()
    }

    /// Returns the name and key of each device that `endpoint` gives in
    /// `direction`.
    fn entries(&self, endpoint: &Endpoint, direction: Direction) -> Vec<(String, String)> {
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
            Kind::Midi2(flow) if flow.carries(direction) => {
                vec![(endpoint.name.clone(), endpoint.id.clone())]
            }
            Kind::Midi2(_) => Vec::new(),
        }
    }

    /// Returns the name and key of `cable` of `endpoint` in `direction`. The
    /// name is its MIDI 1.0 port's, or else its block's, or else the
    /// endpoint's.
    fn cable_entry(
        &self,
        endpoint: &Endpoint,
        cable: &Cable,
        direction: Direction,
    ) -> (String, String) {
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
        (name, format!("{}:{}", endpoint.id, cable.group))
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
    /// Universal MIDI Packets, which flow as the endpoint's blocks say.
    Midi2(Flow),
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
