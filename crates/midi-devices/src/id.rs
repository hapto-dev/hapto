//! A device's id, and what the list says about it.

use std::fmt;

/// Whether a device sends MIDI to the computer or takes it.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{Devices, Direction};
///
/// let devices = Devices::new();
/// assert!(devices.inputs().all(|device| device.direction() == Direction::Input));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Direction {
    /// A device that sends MIDI, such as a keyboard or a controller.
    Input,
    /// A device that takes MIDI, such as a synth or an output port.
    Output,
}

impl Direction {
    fn tag(self) -> &'static str {
        match self {
            Direction::Input => "in",
            Direction::Output => "out",
        }
    }

    /// Returns the other direction.
    pub(crate) fn other(self) -> Direction {
        match self {
            Direction::Input => Direction::Output,
            Direction::Output => Direction::Input,
        }
    }
}

/// A device's id, which survives the system renumbering its devices as
/// others come and go.
///
/// It is made of the device's direction, a key, and its place among the
/// devices that share both. The key depends on the backend.
///
/// - On WinMM, it is the device's interface path, or its name if it has
///   none.
/// - On ALSA, a card's port has the card's key and then the port's number.
///   A USB card with a serial number is keyed by its device's vendor,
///   product and serial, and any other card by where it sits on its bus. A
///   software port has its client's name and its own.
/// - On CoreMIDI, it is the unique id that CoreMIDI gives a device's
///   endpoint, or the name of a virtual endpoint, which an app makes.
/// - On Windows MIDI Services, it is `wms:` and the service's id for the
///   endpoint, and for a MIDI 1.0 endpoint the cable's group after it. The
///   service keeps a USB device's id in any socket when the device has a
///   serial number.
///
/// Compare it, keep it and log it, but don't rely on its text. An app that
/// stores a choice of device stores [`as_str`](Self::as_str), the device's
/// name and [`Devices::api`](crate::Devices::api). It looks for the id first
/// and then for the name, because an id can change: each API has ids of its
/// own, some devices have no serial number, and an app can rename its ports.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::Devices;
///
/// let devices = Devices::new();
/// for device in devices.all() {
///     // The same device, found again by its id.
///     assert_eq!(devices.get(device.id()), Some(device));
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(String);

impl DeviceId {
    /// Returns the id of the device at `place`, from 0, among those in
    /// `direction` that the backend names by `key`.
    pub(crate) fn new(direction: Direction, key: &str, place: usize) -> DeviceId {
        DeviceId(format!("{}:{key}#{place}", direction.tag()))
    }

    /// Returns the id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the id that the same key and place have in the other
    /// direction.
    fn other_direction(&self) -> Option<DeviceId> {
        let (tag, rest) = self.0.split_once(':')?;
        let direction = [Direction::Input, Direction::Output]
            .into_iter()
            .find(|direction| direction.tag() == tag)?;
        Some(DeviceId(format!("{}:{rest}", direction.other().tag())))
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A MIDI device in the system's list, with its id, name and direction.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::Devices;
///
/// for device in Devices::new().all() {
///     println!("{:?} {}: {}", device.direction(), device.name(), device.id());
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Device {
    id: DeviceId,
    name: String,
    direction: Direction,
    /// The CoreMIDI entity of the device's endpoint, or `None` for a virtual
    /// endpoint and on every other system.
    entity: Option<Entity>,
}

/// The CoreMIDI entity that a device's endpoint belongs to.
///
/// An entity holds the sources and destinations of one part of a device, such
/// as one pair of sockets on an interface with several.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Entity {
    /// The entity's unique id, which stays the same from one read of the list
    /// to the next.
    pub(crate) id: i32,
    /// The endpoint's index among the entity's endpoints of its direction,
    /// from 0.
    pub(crate) index: usize,
    /// The entity's count of endpoints of the other direction, whether the
    /// list shows them or not.
    pub(crate) others: usize,
}

impl Device {
    pub(crate) fn new(id: DeviceId, name: String, direction: Direction) -> Device {
        Device {
            id,
            name,
            direction,
            entity: None,
        }
    }

    /// Returns the device with `entity` as its endpoint's entity.
    #[cfg_attr(
        not(any(test, all(target_os = "macos", hapto_backend))),
        expect(dead_code, reason = "only CoreMIDI's backend reads entities")
    )]
    pub(crate) fn with_entity(self, entity: Option<Entity>) -> Device {
        Device { entity, ..self }
    }

    /// Returns the entity of the device's endpoint, for CoreMIDI's tests.
    #[cfg(all(test, target_os = "macos", hapto_backend))]
    pub(crate) fn entity(&self) -> Option<Entity> {
        self.entity
    }

    /// Returns a device named `name` that no system lists, for other crates'
    /// tests.
    #[doc(hidden)]
    pub fn for_tests(name: &str, direction: Direction) -> Device {
        Device::new(
            DeviceId::new(direction, name, 0),
            name.to_owned(),
            direction,
        )
    }

    /// Returns the device's id.
    pub fn id(&self) -> &DeviceId {
        &self.id
    }

    /// Returns the device's name as the system shows it, which WinMM cuts at
    /// 31 characters.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns whether the device sends or takes MIDI.
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// Returns the device in `devices` that pairs with this one in the other
    /// direction, such as a keyboard's output for its input.
    ///
    /// MIDI-CI needs the pair, because a device that sends an inquiry on one
    /// port reads the reply on the port that pairs with it.
    ///
    /// On macOS, an endpoint whose CoreMIDI entity has endpoints of the other
    /// direction pairs within that entity alone. An entity holds the sources
    /// and destinations of one part of a device.
    ///
    /// - A source pairs with the destination at its own index among the
    ///   entity's destinations, and a destination with the source at its
    ///   index.
    /// - A port past the entity's last port of the other direction pairs with
    ///   that last port, so every source of an entity with one destination
    ///   pairs with that destination.
    /// - If `devices` doesn't hold that port, such as one offline, the port
    ///   pairs with nothing, so it never takes a port of another device of
    ///   its name.
    ///
    /// For a port whose entity has no port of the other direction, for a
    /// virtual endpoint, which an app makes and which belongs to no entity,
    /// and on every other system, the first of these rules that finds a
    /// device decides:
    ///
    /// 1. The same port in the other direction, which the system lists for a
    ///    device that both sends and takes MIDI. That is the same interface on
    ///    WinMM, at the same place among the interface's ports, the same port
    ///    on ALSA, and through Windows MIDI Services the same endpoint, and for
    ///    a MIDI 1.0 endpoint the same cable's group. On CoreMIDI it is only a
    ///    virtual endpoint of the same name, because each of a device's
    ///    endpoints is keyed by an id of its own.
    /// 2. A device of the other direction with the same name, among the
    ///    devices that neither an entity nor the first rule pairs: the first
    ///    for the first device of the name, the second for the second, and so
    ///    on. That pairs a loopMIDI port, and on CoreMIDI a device that puts
    ///    its source and its destination in entities of their own. A device
    ///    that `devices` doesn't hold under its name, such as one that left
    ///    or was renamed since it was read, has no place among them, so this
    ///    rule pairs it with nothing.
    /// 3. WinMM's numbered names, `MIDIOUT2 (Keys)` for `MIDIIN2 (Keys)` and
    ///    back, which a multi-port device without an interface path has.
    ///
    /// Open: on CoreMIDI, a device that puts its source and its destination
    /// in entities of their own pairs by name, so two such devices of one
    /// name may pair the wrong way round, and one whose source and
    /// destination have names of their own, such as "Keys Out" and "Keys
    /// In", pairs with nothing. On every system, a device whose two
    /// directions share neither an entity, a port nor a name pairs with
    /// nothing, apart from WinMM's numbered names.
    ///
    /// Open: a device keeps the entity that the list read with it, so an
    /// open device whose entity gains or loses ports pairs as the entity was
    /// when the device opened.
    ///
    /// Open: a loopback bus, such as a loopMIDI port, an IAC bus or ALSA's
    /// Midi Through, pairs with itself. With one bus each way between a DAW
    /// and the app, what the app sends back on the bus that it reads comes
    /// back to its own input, and the DAW never reads it.
    ///
    /// Open: on WinMM, the first rule pairs the ports of one interface by
    /// their order in each direction. A device whose first port only sends
    /// pairs its second input with its first output.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi_devices::Devices;
    ///
    /// let devices = Devices::new();
    /// for input in devices.inputs() {
    ///     match input.pair_among(devices.all()) {
    ///         Some(output) => println!("{} pairs with {}", input.name(), output.name()),
    ///         None => println!("{} has no output", input.name()),
    ///     }
    /// }
    /// ```
    pub fn pair_among<'a>(&self, devices: &'a [Device]) -> Option<&'a Device> {
        let other = self.direction.other();
        let others = || {
            devices
                .iter()
                .filter(move |device| device.direction == other)
        };
        if let Some(entity) = self.entity
            && let Some(last) = entity.others.checked_sub(1)
        {
            let partner = entity.index.min(last);
            return others().find(|device| {
                device
                    .entity
                    .is_some_and(|mate| mate.id == entity.id && mate.index == partner)
            });
        }
        if let Some(id) = self.id.other_direction()
            && let Some(same_port) = others().find(|device| device.id == id)
        {
            return Some(same_port);
        }
        // Only the devices that neither an entity nor the first rule pairs,
        // in each direction, so that none takes another device's own port.
        let paired = |device: &Device| {
            let same_port = device.id.other_direction();
            device.entity.is_some_and(|entity| entity.others > 0)
                || same_port.is_some_and(|id| devices.iter().any(|listed| listed.id == id))
        };
        let named_alike = |device: &&Device| device.name == self.name && !paired(device);
        if let Some(place) = devices
            .iter()
            .filter(|device| device.direction == self.direction)
            .filter(named_alike)
            .position(|device| device.id == self.id)
            && let Some(same_name) = others().filter(named_alike).nth(place)
        {
            return Some(same_name);
        }
        let numbered = numbered_counterpart(&self.name)?;
        others().find(|device| device.name == numbered)
    }
}

/// Returns the name that WinMM gives the other direction of a numbered port,
/// `MIDIOUT2 (Keys)` for `MIDIIN2 (Keys)` and back, or `None` for a name
/// without the pattern.
fn numbered_counterpart(name: &str) -> Option<String> {
    let (prefix, other) = [("MIDIIN", "MIDIOUT"), ("MIDIOUT", "MIDIIN")]
        .into_iter()
        .find(|(prefix, _)| name.starts_with(prefix))?;
    let rest = name.get(prefix.len()..)?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let after = rest.get(digits..)?;
    (digits > 0 && after.starts_with(" (")).then(|| format!("{other}{rest}"))
}

/// Returns a device for each `(name, key, data)` in `entries`, in order, each
/// with its data. A device's id comes from its key and its place among the
/// earlier entries with that key.
///
/// The other backends, where two devices may share a key, keep each device's
/// place with [`Places`] instead.
#[cfg(any(windows, test))]
pub(crate) fn named<T>(
    direction: Direction,
    entries: impl IntoIterator<Item = (String, String, T)>,
) -> Vec<(Device, T)> {
    let mut seen: Vec<String> = Vec::new();
    entries
        .into_iter()
        .map(|(name, key, data)| {
            let place = seen.iter().filter(|earlier| **earlier == key).count();
            let device = Device::new(DeviceId::new(direction, &key, place), name, direction);
            seen.push(key);
            (device, data)
        })
        .collect()
}

/// The place of each listed port among those with its key, kept from one read
/// of the list to the next, so a port keeps its id when another with its key
/// leaves. `A` is what the system knows a port by for as long as it is there.
#[cfg(any(hapto_backend, test))]
#[derive(Debug)]
pub(crate) struct Places<A>(Vec<(String, A, usize)>);

#[cfg(any(hapto_backend, test))]
impl<A: PartialEq> Places<A> {
    pub(crate) const fn new() -> Places<A> {
        Places(Vec::new())
    }

    /// Forgets every port that `is_listed`, called with its key and address,
    /// says is gone, which frees its place.
    pub(crate) fn keep(&mut self, is_listed: impl Fn(&str, &A) -> bool) {
        self.0.retain(|(key, address, _)| is_listed(key, address));
    }

    /// Returns the place of the port at `address` among those with `key`: the
    /// one that it had, or the first free one if it is new.
    pub(crate) fn place(&mut self, key: &str, address: A) -> usize {
        let of_its_key = || self.0.iter().filter(|(of, ..)| of == key);
        if let Some((.., place)) = of_its_key().find(|(_, at, _)| *at == address) {
            return *place;
        }
        let is_free = |place: &usize| of_its_key().all(|(.., taken)| taken != place);
        let place = (0..).find(is_free).unwrap_or(0);
        self.0.push((key.to_owned(), address, place));
        place
    }
}

#[cfg(test)]
mod tests;
