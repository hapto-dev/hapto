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
    fn other(self) -> Direction {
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
/// Compare it, keep it and log it, but don't rely on its text.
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
}

impl Device {
    pub(crate) fn new(id: DeviceId, name: String, direction: Direction) -> Device {
        Device {
            id,
            name,
            direction,
        }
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
    /// port reads the reply on the port that pairs with it. The first of
    /// these rules that finds a device decides:
    ///
    /// 1. The same port in the other direction, which the system lists for a
    ///    device that both sends and takes MIDI. That is the same interface on
    ///    WinMM, at the same place among the interface's ports, the same port
    ///    on ALSA, and through Windows MIDI Services the same endpoint, and for
    ///    a MIDI 1.0 endpoint the same cable's group. On CoreMIDI it is only a
    ///    virtual endpoint of the same name, because each of a device's
    ///    endpoints is keyed by an id of its own.
    /// 2. A device of the other direction with the same name, among the
    ///    devices that the first rule leaves without a pair: the first for
    ///    the first device of the name, the second for the second, and so on.
    ///    That pairs a CoreMIDI device's source and destination, a loopMIDI
    ///    port and an IAC bus.
    /// 3. WinMM's numbered names, `MIDIOUT2 (Keys)` for `MIDIIN2 (Keys)` and
    ///    back, which a multi-port device without an interface path has.
    ///
    /// Open: the rules don't read CoreMIDI's entities, which say which
    /// source and destination belong together. So two CoreMIDI devices of
    /// one name may pair the wrong way round, and a device whose source and
    /// destination have names of their own, such as "Keys Out" and "Keys
    /// In", pairs with nothing. On every system, a device whose two
    /// directions share neither a port nor a name pairs with nothing, apart
    /// from WinMM's numbered names.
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
        if let Some(id) = self.id.other_direction()
            && let Some(same_port) = others().find(|device| device.id == id)
        {
            return Some(same_port);
        }
        // Only the devices that the first rule leaves without a pair, in
        // each direction, so that none takes the other end of another's
        // port.
        let ported = |device: &Device| {
            let same_port = device.id.other_direction();
            same_port.is_some_and(|id| devices.iter().any(|listed| listed.id == id))
        };
        let named_alike = |device: &&Device| device.name == self.name && !ported(device);
        let place = devices
            .iter()
            .filter(|device| device.direction == self.direction)
            .filter(named_alike)
            .position(|device| device.id == self.id)
            .unwrap_or(0);
        if let Some(same_name) = others().filter(named_alike).nth(place) {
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
#[cfg_attr(
    all(not(hapto_backend), not(test)),
    expect(
        dead_code,
        reason = "only a backend names a device, and this system has none"
    )
)]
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns a device keyed by `key` at `place`, named `name`.
    fn device(direction: Direction, name: &str, key: &str, place: usize) -> Device {
        Device::new(
            DeviceId::new(direction, key, place),
            name.to_owned(),
            direction,
        )
    }

    #[test]
    fn an_input_pairs_with_its_own_port_first_then_a_name_then_winmms_numbers() {
        use Direction::{Input, Output};
        let devices = [
            // One USB interface with two ports, whose second WinMM names
            // apart in each direction.
            device(Input, "Keys", "usb-1", 0),
            device(Input, "MIDIIN2 (Keys)", "usb-1", 1),
            device(Output, "MIDIOUT2 (Keys)", "usb-1", 1),
            device(Output, "Keys", "usb-1", 0),
            // Ports whose two directions have keys of their own, as
            // CoreMIDI's sources and destinations do, two of one name.
            device(Input, "Bus", "10", 0),
            device(Input, "Bus", "11", 0),
            device(Output, "Bus", "20", 0),
            device(Output, "Bus", "21", 0),
            // Numbered names alone, with no key that they share.
            device(Input, "MIDIIN3 (Pads)", "MIDIIN3 (Pads)", 0),
            device(Output, "MIDIOUT3 (Pads)", "MIDIOUT3 (Pads)", 0),
            // An input with no output, and an output with no input.
            device(Input, "Lonely", "lonely", 0),
            device(Output, "Synth", "Synth", 0),
        ];
        let pairs: Vec<(&str, Option<&str>)> = devices
            .iter()
            .filter(|device| device.direction() == Input)
            .map(|input| {
                let output = input.pair_among(&devices);
                (
                    input.id().as_str(),
                    output.map(|output| output.id().as_str()),
                )
            })
            .collect();
        assert_eq!(
            pairs,
            [
                ("in:usb-1#0", Some("out:usb-1#0")),
                ("in:usb-1#1", Some("out:usb-1#1")),
                ("in:10#0", Some("out:20#0")),
                ("in:11#0", Some("out:21#0")),
                ("in:MIDIIN3 (Pads)#0", Some("out:MIDIOUT3 (Pads)#0")),
                ("in:lonely#0", None),
            ]
        );
        let output = &devices[2];
        assert_eq!(output.pair_among(&devices), Some(&devices[1]), "and back");
        assert_eq!(devices[11].pair_among(&devices), None, "the synth");
        // A port whose output has a name of its own pairs by its port, not
        // with another output of the input's name.
        let named_apart = [
            device(Input, "Keys", "usb-2", 0),
            device(Output, "Keys", "other", 0),
            device(Output, "Keys Out", "usb-2", 0),
        ];
        let paired = named_apart[0].pair_among(&named_apart);
        assert_eq!(paired.map(Device::name), Some("Keys Out"));
        let other = &named_apart[1];
        assert_eq!(other.pair_among(&named_apart), None, "its input is taken");
        // Two inputs of one name, of which only the first has its own port
        // among the outputs. The second pairs with the output that is left,
        // and back, in either order of the outputs.
        let mixed = [
            device(Input, "Keys", "usb-3", 0),
            device(Input, "Keys", "apart-in", 0),
            device(Output, "Keys", "apart-out", 0),
            device(Output, "Keys", "usb-3", 0),
        ];
        assert_eq!(mixed[0].pair_among(&mixed), Some(&mixed[3]));
        assert_eq!(mixed[1].pair_among(&mixed), Some(&mixed[2]));
        assert_eq!(mixed[2].pair_among(&mixed), Some(&mixed[1]));
        assert_eq!(mixed[3].pair_among(&mixed), Some(&mixed[0]));
        let [first, second, left, ported] = mixed;
        let turned = [first, second, ported, left];
        assert_eq!(turned[0].pair_among(&turned), Some(&turned[2]));
        assert_eq!(turned[1].pair_among(&turned), Some(&turned[3]));
    }

    #[test]
    fn only_winmms_pattern_of_a_number_and_a_name_counts_as_numbered() {
        assert_eq!(
            numbered_counterpart("MIDIIN2 (Keys)").as_deref(),
            Some("MIDIOUT2 (Keys)")
        );
        assert_eq!(
            numbered_counterpart("MIDIOUT12 (Pads)").as_deref(),
            Some("MIDIIN12 (Pads)")
        );
        assert_eq!(numbered_counterpart("MIDIIN (Keys)"), None, "no number");
        assert_eq!(numbered_counterpart("MIDIIN2"), None, "no name");
        assert_eq!(numbered_counterpart("Keys"), None);
    }

    #[test]
    fn devices_that_share_a_key_are_told_apart_by_their_place() {
        let entries = [
            ("Keys", "path-a", 1),
            ("Keys", "path-b", 2),
            ("Pads", "path-a", 3),
        ]
        .map(|(name, key, data)| (name.to_owned(), key.to_owned(), data));
        let devices = named(Direction::Input, entries);
        let ids: Vec<(&str, i32)> = devices
            .iter()
            .map(|(device, data)| (device.id().as_str(), *data))
            .collect();
        assert_eq!(
            ids,
            [("in:path-a#0", 1), ("in:path-b#0", 2), ("in:path-a#1", 3)]
        );
        let out = named(
            Direction::Output,
            [("Synth".to_owned(), "Synth".to_owned(), ())],
        );
        assert_eq!(out[0].0.id().as_str(), "out:Synth#0");
    }
}
