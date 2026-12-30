//! The slots that inputs and outputs keep their devices in, and what the two
//! share.

use crate::error::OpenError;
use crate::id::{Device, DeviceId};
use crate::{MAX_INPUTS, MAX_OUTPUTS};

/// One of the [`MAX_INPUTS`] slots of the app's MIDI in, which an open
/// device holds.
///
/// [`InputsReader::read_with_slots`](crate::InputsReader::read_with_slots)
/// names the slot that each packet came from, and
/// [`Inputs::device`](crate::Inputs::device) names the device open there. A
/// device keeps its slot while it is open, and the next device to open may
/// take the slot once it closes.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, InputSlot, inputs};
///
/// let (mut inputs, _reader) = inputs(1024);
/// for device in Devices::new().inputs() {
///     let _ = inputs.open(device);
/// }
/// // The slot of each open device, and the device in each slot.
/// for device in inputs.devices() {
///     let slot: InputSlot = inputs.slot(device.id()).expect("it is open");
///     assert_eq!(inputs.device(slot), Some(device));
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InputSlot(u8);

impl InputSlot {
    /// Returns the slot at `index`, from 0, or `None` from [`MAX_INPUTS`]
    /// on.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi_devices::{InputSlot, MAX_INPUTS};
    ///
    /// assert_eq!(InputSlot::new(3).map(InputSlot::index), Some(3));
    /// assert_eq!(InputSlot::new(MAX_INPUTS), None);
    /// ```
    #[must_use]
    pub fn new(index: usize) -> Option<InputSlot> {
        u8::try_from(index)
            .ok()
            .filter(|_| index < MAX_INPUTS)
            .map(InputSlot)
    }

    /// Returns the slot's index, from 0.
    #[must_use]
    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

/// One of the [`MAX_OUTPUTS`] slots of the app's MIDI out, which an open
/// device holds.
///
/// [`OutputsWriter::write_to`](crate::OutputsWriter::write_to) sends to the
/// device in one slot, and [`Outputs::slot`](crate::Outputs::slot) finds the
/// slot of an open device. A device keeps its slot while it is open, and the
/// next device to open may take the slot once it closes.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, Event, Instant, outputs};
///
/// let (mut outputs, mut writer) = outputs(2 * 2048);
/// let devices = Devices::new();
/// let Some(synth) = devices.outputs().next() else {
///     return Ok(());
/// };
/// outputs.open(synth)?;
/// // A note-on for that device alone, whatever else is open.
/// let slot = outputs.slot(synth.id()).expect("it is open");
/// let note = [Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
/// writer.write_to(slot, Instant::now(), 48_000.0, &note);
/// # Ok::<(), hapto_midi_devices::OpenError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OutputSlot(u8);

impl OutputSlot {
    /// Returns the slot at `index`, from 0, or `None` from [`MAX_OUTPUTS`]
    /// on.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi_devices::{MAX_OUTPUTS, OutputSlot};
    ///
    /// assert_eq!(OutputSlot::new(0).map(OutputSlot::index), Some(0));
    /// assert_eq!(OutputSlot::new(MAX_OUTPUTS), None);
    /// ```
    #[must_use]
    pub fn new(index: usize) -> Option<OutputSlot> {
        u8::try_from(index)
            .ok()
            .filter(|_| index < MAX_OUTPUTS)
            .map(OutputSlot)
    }

    /// Returns the slot's index, from 0.
    #[must_use]
    pub fn index(self) -> usize {
        usize::from(self.0)
    }
}

/// A backend's open input or output, with the room it reads into or sends
/// from.
pub(crate) trait Port: Sized {
    /// A ring's producer for an input, or its consumer for an output.
    type Room;

    /// Returns whether the device left while open.
    fn has_left(&self) -> bool;

    /// Begins what a [`close`](Self::close) waits for, if it waits, so
    /// several devices can close at once.
    fn begin_close(&mut self) {}

    /// Closes the device and returns its room, or `None` if the room was lost
    /// with it, as an output's room is when its thread never ends.
    fn close(self) -> Option<Self::Room>;
}

/// One slot: its room, and the device open on it, if any.
enum Slot<P: Port> {
    /// No device, so the room is free.
    Free(P::Room),
    /// A device open on the room.
    Open(Device, P),
    /// A device whose close did not hand its room back, such as an output
    /// whose thread never ended. Its room went with it.
    Lost,
}

impl<P: Port> Slot<P> {
    /// Takes the room if the slot is free, leaving the slot `Lost` until the
    /// caller sets it.
    fn take_free(&mut self) -> Option<P::Room> {
        match std::mem::replace(self, Slot::Lost) {
            Slot::Free(room) => Some(room),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Closes the slot's device, if one is open, and takes back the room.
    fn shut(&mut self) {
        *self = match std::mem::replace(self, Slot::Lost) {
            Slot::Open(_, port) => port.close().map_or(Slot::Lost, Slot::Free),
            other => other,
        };
    }

    fn device(&self) -> Option<&Device> {
        match self {
            Slot::Open(device, _) => Some(device),
            Slot::Free(_) | Slot::Lost => None,
        }
    }
}

/// A fixed set of slots for one direction's devices, each with its room.
pub(crate) struct Ports<P: Port> {
    slots: Vec<Slot<P>>,
}

impl<P: Port> Ports<P> {
    pub(crate) fn new(rooms: impl IntoIterator<Item = P::Room>) -> Self {
        Ports {
            slots: rooms.into_iter().map(Slot::Free).collect(),
        }
    }

    /// Opens `device` in the first free slot with `open`, unless it is
    /// already open. One that left while open closes first.
    ///
    /// `open` takes the slot's index and its room, and returns the port, or
    /// the error and the room unless the room was lost.
    pub(crate) fn open(
        &mut self,
        device: &Device,
        open: impl FnOnce(usize, P::Room) -> Result<P, (OpenError, Option<P::Room>)>,
    ) -> Result<(), OpenError> {
        for slot in &mut self.slots {
            if let Slot::Open(open, port) = slot
                && open.id() == device.id()
            {
                if !port.has_left() {
                    return Ok(());
                }
                slot.shut();
            }
        }
        let (index, slot, room) = self
            .slots
            .iter_mut()
            .enumerate()
            .find_map(|(index, slot)| {
                Some((index, slot.take_free()?)).map(|(index, room)| (index, slot, room))
            })
            .ok_or(OpenError::NoRoom)?;
        match open(index, room) {
            Ok(port) => {
                *slot = Slot::Open(device.clone(), port);
                Ok(())
            }
            Err((why, room)) => {
                *slot = room.map_or(Slot::Lost, Slot::Free);
                Err(why)
            }
        }
    }

    /// Closes the device that `id` names, if it is open, and returns whether
    /// it was.
    pub(crate) fn close(&mut self, id: &DeviceId) -> bool {
        let Some(slot) = self
            .slots
            .iter_mut()
            .find(|slot| slot.device().is_some_and(|device| device.id() == id))
        else {
            return false;
        };
        slot.shut();
        true
    }

    /// Returns the open devices.
    pub(crate) fn devices(&self) -> impl Iterator<Item = &Device> {
        self.slots.iter().filter_map(Slot::device)
    }

    /// Returns whether the device that `id` names is open.
    pub(crate) fn is_open(&self, id: &DeviceId) -> bool {
        self.devices().any(|device| device.id() == id)
    }

    /// Returns the index of the slot of the device that `id` names, or
    /// `None` if it isn't open.
    pub(crate) fn index_of(&self, id: &DeviceId) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.device().is_some_and(|device| device.id() == id))
    }

    /// Returns the device open in the slot at `index`, if any.
    pub(crate) fn device_at(&self, index: usize) -> Option<&Device> {
        self.slots.get(index).and_then(Slot::device)
    }

    /// Closes and returns the devices that left while open.
    pub(crate) fn tick(&mut self) -> Vec<Device> {
        let mut left = Vec::new();
        for slot in &mut self.slots {
            if let Slot::Open(device, port) = slot
                && port.has_left()
            {
                left.push(device.clone());
                slot.shut();
            }
        }
        left
    }

    /// Returns the room of the slot at `index`, if no device is open there.
    pub(crate) fn free_mut(&mut self, index: usize) -> Option<&mut P::Room> {
        match self.slots.get_mut(index) {
            Some(Slot::Free(room)) => Some(room),
            _ => None,
        }
    }
}

impl<P: Port> Drop for Ports<P> {
    /// Closes every device as [`close`](Ports::close) does, so what a close
    /// does for its room is done as the rooms drop too. All of them begin
    /// first, so several that hang take the time of one.
    fn drop(&mut self) {
        for slot in &mut self.slots {
            if let Slot::Open(_, port) = slot {
                port.begin_close();
            }
        }
        for slot in &mut self.slots {
            slot.shut();
        }
    }
}

/// What [`Inputs`](crate::Inputs) and [`Outputs`](crate::Outputs) share, for
/// code that handles both alike.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Device, OpenDevices, inputs, outputs};
///
/// // Opens each listed device of one direction.
/// fn open_each<'a>(ends: &mut impl OpenDevices, listed: impl Iterator<Item = &'a Device>) {
///     for device in listed {
///         let _ = ends.open(device);
///     }
/// }
///
/// let devices = hapto_midi_devices::Devices::new();
/// let (mut ins, _reader) = inputs(1024);
/// let (mut outs, _writer) = outputs(1024);
/// open_each(&mut ins, devices.inputs());
/// // Only the outputs that the player chose, since one that loops back to an
/// // input would send the plugin its own MIDI.
/// let chosen = |device: &&Device| device.name().contains("Synth");
/// open_each(&mut outs, devices.outputs().filter(chosen));
/// ```
pub trait OpenDevices {
    /// Returns the open devices.
    fn devices(&self) -> impl Iterator<Item = &Device>;

    /// Opens `device`, unless it is already open.
    ///
    /// # Errors
    ///
    /// Returns an [`OpenError`] if the device did not open.
    fn open(&mut self, device: &Device) -> Result<(), OpenError>;

    /// Closes the device that `id` names, if it is open, and returns whether
    /// it was.
    fn close(&mut self, id: &DeviceId) -> bool;

    /// Closes and returns the devices that left while open.
    ///
    /// Call it once per tick.
    fn tick(&mut self) -> Vec<Device>;
}

#[cfg(test)]
mod tests {
    //! Tests the slots with a port that stands in for a backend's: the
    //! index of the slot that each device opens in, and a device that opens
    //! again after it left.

    use super::{Port, Ports};
    use crate::id::{Device, Direction};

    /// A port on a room of nothing.
    #[derive(Default)]
    struct Fake {
        left: bool,
    }

    impl Port for Fake {
        type Room = ();

        fn has_left(&self) -> bool {
            self.left
        }

        fn close(self) -> Option<()> {
            Some(())
        }
    }

    #[test]
    fn each_device_is_found_in_the_slot_that_it_opened_in() {
        let mut ports = Ports::<Fake>::new([(), (), ()]);
        let keys = Device::for_tests("Keys", Direction::Input);
        let pads = Device::for_tests("Pads", Direction::Input);
        let drums = Device::for_tests("Drums", Direction::Input);
        for device in [&keys, &pads] {
            ports
                .open(device, |_, ()| Ok(Fake::default()))
                .expect("opens");
        }
        assert_eq!(ports.index_of(keys.id()), Some(0));
        assert_eq!(ports.index_of(pads.id()), Some(1));
        assert_eq!(ports.device_at(1), Some(&pads));
        // A closed device's slot is the first free one, so the next device
        // takes it.
        assert!(ports.close(keys.id()));
        assert_eq!(ports.index_of(keys.id()), None);
        ports
            .open(&drums, |_, ()| Ok(Fake::default()))
            .expect("opens");
        assert_eq!(ports.index_of(drums.id()), Some(0));
    }

    #[test]
    fn a_device_that_left_opens_again_before_a_tick_has_closed_it() {
        let mut ports = Ports::<Fake>::new([()]);
        let keys = Device::for_tests("Keys", Direction::Input);
        ports
            .open(&keys, |_, ()| Ok(Fake { left: true }))
            .expect("opens");
        ports
            .open(&keys, |_, ()| Ok(Fake::default()))
            .expect("opens again, in the one slot");
        assert_eq!(ports.tick(), [], "the port that left is closed");
        assert!(ports.is_open(keys.id()));
    }
}
