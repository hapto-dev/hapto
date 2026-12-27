//! A source or destination in CoreMIDI's list, what the list says about it,
//! and whether an open one is still there.

use std::ffi::c_ulong;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_midi::{
    MIDIDeviceRef, MIDIEndpointGetEntity, MIDIEndpointRef, MIDIEntityGetDestination,
    MIDIEntityGetDevice, MIDIEntityGetNumberOfDestinations, MIDIEntityGetNumberOfSources,
    MIDIEntityGetSource, MIDIEntityRef, MIDIGetDestination, MIDIGetNumberOfDestinations,
    MIDIGetNumberOfSources, MIDIGetSource, MIDIObjectGetIntegerProperty,
    MIDIObjectGetStringProperty, MIDIObjectRef, MIDIObjectSetStringProperty, MIDIProtocolID,
    kMIDIPropertyDisplayName, kMIDIPropertyName, kMIDIPropertyOffline, kMIDIPropertyPrivate,
    kMIDIPropertyProtocolID, kMIDIPropertyUMPActiveGroupBitmap,
    kMIDIPropertyUMPCanTransmitGroupless, kMIDIPropertyUniqueID,
};

use super::watch;
use crate::id::{DeviceId, Direction, Entity};

/// The MIDI version that an endpoint speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Protocol {
    Midi1,
    Midi2,
}

impl Protocol {
    /// Returns CoreMIDI's id for the protocol.
    pub(super) fn id(self) -> MIDIProtocolID {
        match self {
            Protocol::Midi1 => MIDIProtocolID::Protocol_1_0,
            Protocol::Midi2 => MIDIProtocolID::Protocol_2_0,
        }
    }
}

/// A property that the backend reads.
#[derive(Debug, Clone, Copy)]
enum Property {
    /// The groups that an endpoint of a MIDI 2.0 device carries, a bit each.
    ActiveGroups,
    DisplayName,
    /// Whether an endpoint also carries messages that belong to no group,
    /// which only the one for a whole MIDI 2.0 device does.
    Groupless,
    Name,
    Offline,
    Private,
    Protocol,
    UniqueId,
}

impl Property {
    fn key(self) -> &'static CFString {
        // SAFETY: CoreMIDI defines each of these constants, which never
        // change.
        unsafe {
            match self {
                Property::ActiveGroups => kMIDIPropertyUMPActiveGroupBitmap,
                Property::DisplayName => kMIDIPropertyDisplayName,
                Property::Groupless => kMIDIPropertyUMPCanTransmitGroupless,
                Property::Name => kMIDIPropertyName,
                Property::Offline => kMIDIPropertyOffline,
                Property::Private => kMIDIPropertyPrivate,
                Property::Protocol => kMIDIPropertyProtocolID,
                Property::UniqueId => kMIDIPropertyUniqueID,
            }
        }
    }
}

/// A source, which sends MIDI to the computer, or a destination, which takes
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Endpoint(pub(super) MIDIEndpointRef);

/// An endpoint that the list shows, with what the list reads of it.
pub(super) struct Shown {
    pub(super) endpoint: Endpoint,
    /// The unique id that CoreMIDI gives the endpoint.
    pub(super) id: i32,
    /// The endpoint's name as CoreMIDI shows it, or an empty one if CoreMIDI
    /// returns no name.
    pub(super) name: String,
}

impl Endpoint {
    /// Returns the endpoints of `direction` that the list shows, in
    /// CoreMIDI's order.
    ///
    /// An endpoint whose unique id can't be read is left out, because
    /// CoreMIDI's list can still hold an endpoint that an app has disposed
    /// of, whose properties are gone. A live endpoint whose name can't be
    /// read is listed with an empty name.
    pub(super) fn listed(direction: Direction) -> Vec<Shown> {
        let all = Endpoint::all(direction);
        all.iter()
            .filter(|endpoint| !endpoint.is_in_another(&all))
            .filter_map(|&endpoint| {
                // The name is read first, so an endpoint that goes between
                // the two reads is left out, not listed with no name.
                let name = endpoint.name().unwrap_or_default();
                let id = endpoint.shown_id()?;
                Some(Shown { endpoint, id, name })
            })
            .collect()
    }

    /// Returns whether the list shows the endpoint now, by the rule that
    /// [`listed`](Endpoint::listed) follows.
    fn is_listed(self, direction: Direction) -> bool {
        let all = Endpoint::all(direction);
        all.contains(&self) && self.shown_id().is_some() && !self.is_in_another(&all)
    }

    /// Returns whether the endpoint is one group of a MIDI 2.0 device that
    /// has another endpoint for all its groups, which is among `all`.
    ///
    /// CoreMIDI gives such a device both, the groups' for apps that speak
    /// MIDI 1.0 alone. What the device plays comes from both, so an app that
    /// opened both would play each note twice.
    fn is_in_another(self, all: &[Endpoint]) -> bool {
        if !is_one_group(self.integer(Property::ActiveGroups), || {
            self.is_whole_device()
        }) {
            return false;
        }
        let Some(device) = self.device() else {
            return false;
        };
        all.iter().any(|other| {
            other.is_whole_device() && other.device() == Some(device) && other.shown_id().is_some()
        })
    }

    /// Returns every endpoint of `direction` that CoreMIDI holds, in its
    /// order, whether the list shows it or not.
    ///
    /// CoreMIDI's list is read by index, and an endpoint disposed of during
    /// a read moves every later one down a place, so the read can miss one.
    /// So the list is read until two reads in a row agree, at most
    /// [`READS`] times.
    pub(super) fn all(direction: Direction) -> Vec<Endpoint> {
        let mut last = Endpoint::read(direction);
        for _ in 1..READS {
            let next = Endpoint::read(direction);
            if next == last {
                break;
            }
            last = next;
        }
        last
    }

    /// Returns every endpoint of `direction` that one read of CoreMIDI's list
    /// finds, in its order.
    fn read(direction: Direction) -> Vec<Endpoint> {
        type Count = unsafe extern "C-unwind" fn() -> c_ulong;
        type Get = unsafe extern "C-unwind" fn(c_ulong) -> MIDIEndpointRef;
        let (count, get): (Count, Get) = match direction {
            Direction::Input => (MIDIGetNumberOfSources, MIDIGetSource),
            Direction::Output => (MIDIGetNumberOfDestinations, MIDIGetDestination),
        };
        // SAFETY: the call takes nothing.
        let count = unsafe { count() };
        (0..count)
            // SAFETY: the call takes an index, and an index whose endpoint
            // was removed since the count returns 0.
            .map(|index| unsafe { get(index) })
            .filter(|&endpoint| endpoint != 0)
            .map(Endpoint)
            .collect()
    }

    /// Returns the endpoint's unique id if the list shows the endpoint, which
    /// it does when the endpoint is online, not private to the app that made
    /// it, and not gone.
    fn shown_id(self) -> Option<i32> {
        let hidden = self.flag(Property::Private) || self.flag(Property::Offline);
        if hidden {
            return None;
        }
        self.integer(Property::UniqueId)
    }

    /// Returns the endpoint's name as CoreMIDI shows it, which for a device's
    /// endpoint includes the device's name. It is `None` if CoreMIDI returns
    /// neither the endpoint's display name nor its name.
    pub(super) fn name(self) -> Option<String> {
        self.string(Property::DisplayName)
            .or_else(|| self.string(Property::Name))
    }

    /// Returns the key that identifies the endpoint from one read of the list
    /// to the next, given its unique id and its name.
    ///
    /// A device's endpoint is keyed by `id`. A virtual endpoint, which an app
    /// makes, belongs to no device and may get a new id each time its app
    /// runs, so it is keyed by `name`.
    pub(super) fn key(self, id: i32, name: &str) -> String {
        if self.entity_ref().is_some() {
            format!("{:08X}", id.cast_unsigned())
        } else {
            format!("virtual:{name}")
        }
    }

    /// Returns the entity that the endpoint belongs to, or `None` for a
    /// virtual endpoint, which belongs to none.
    ///
    /// The entity is identified by its unique id, so one without an id is
    /// `None` too. It comes with the endpoint's index among the entity's
    /// endpoints of `direction`, and the entity's count of endpoints of the
    /// other direction.
    pub(super) fn entity(self, direction: Direction) -> Option<Entity> {
        let entity = self.entity_ref()?;
        let id = integer(entity, Property::UniqueId)?;
        let index = in_entity(entity, direction).position(|endpoint| endpoint == self)?;
        let others = usize::try_from(count_in_entity(entity, direction.other())).ok()?;
        Some(Entity { id, index, others })
    }

    /// Returns the MIDI version in the endpoint's protocol property, or MIDI
    /// 1.0 if the property is missing.
    pub(super) fn protocol(self) -> Protocol {
        if self.integer(Property::Protocol) == Some(MIDIProtocolID::Protocol_2_0.0) {
            Protocol::Midi2
        } else {
            Protocol::Midi1
        }
    }

    /// Returns the entity that the endpoint belongs to, or `None` for a
    /// virtual endpoint, which belongs to no device.
    fn entity_ref(self) -> Option<MIDIEntityRef> {
        let mut entity: MIDIEntityRef = 0;
        // SAFETY: `entity` is a place for the result, which lives through
        // the call.
        let status = unsafe { MIDIEndpointGetEntity(self.0, &raw mut entity) };
        (status == 0 && entity != 0).then_some(entity)
    }

    /// Returns the device that the endpoint belongs to, or `None` for a
    /// virtual endpoint.
    fn device(self) -> Option<MIDIDeviceRef> {
        let mut device: MIDIDeviceRef = 0;
        // SAFETY: `device` is a place for the result, which lives through the
        // call.
        let status = unsafe { MIDIEntityGetDevice(self.entity_ref()?, &raw mut device) };
        (status == 0 && device != 0).then_some(device)
    }

    /// Returns whether the endpoint stands for a whole MIDI 2.0 device, with
    /// all its groups.
    pub(super) fn is_whole_device(self) -> bool {
        self.flag(Property::Groupless)
    }

    /// Returns whether an integer property is set and not 0.
    fn flag(self, property: Property) -> bool {
        self.integer(property).is_some_and(|value| value != 0)
    }

    fn integer(self, property: Property) -> Option<i32> {
        integer(self.0, property)
    }

    fn string(self, property: Property) -> Option<String> {
        self.string_keyed(property.key())
    }

    /// Returns the string property `key` of the endpoint, if it has one.
    fn string_keyed(self, key: &CFString) -> Option<String> {
        let mut value: *const CFString = ptr::null();
        // SAFETY: the key lives through the call, and `value` is a place for
        // the result, which lives through it too.
        let status = unsafe { MIDIObjectGetStringProperty(self.0, key, NonNull::from(&mut value)) };
        let value = NonNull::new(value.cast_mut()).filter(|_| status == 0)?;
        // SAFETY: CoreMIDI returns a string that the caller owns, and
        // `CFRetained` releases it when it drops.
        let value = unsafe { CFRetained::from_raw(value) };
        Some(value.to_string())
    }
}

/// Returns an integer property of `object`, or `None` if it isn't set.
fn integer(object: MIDIObjectRef, property: Property) -> Option<i32> {
    let mut value = 0;
    // SAFETY: the key is CoreMIDI's, and `value` is a place for the result,
    // which lives through the call.
    let status =
        unsafe { MIDIObjectGetIntegerProperty(object, property.key(), NonNull::from(&mut value)) };
    (status == 0).then_some(value)
}

/// Returns the count of the endpoints of `direction` in `entity`.
fn count_in_entity(entity: MIDIEntityRef, direction: Direction) -> c_ulong {
    type Count = unsafe extern "C-unwind" fn(MIDIEntityRef) -> c_ulong;
    let count: Count = match direction {
        Direction::Input => MIDIEntityGetNumberOfSources,
        Direction::Output => MIDIEntityGetNumberOfDestinations,
    };
    // SAFETY: the call takes an entity, and returns 0 for one that is gone.
    unsafe { count(entity) }
}

/// Returns the endpoints of `direction` that `entity` holds, in its order.
fn in_entity(entity: MIDIEntityRef, direction: Direction) -> impl Iterator<Item = Endpoint> {
    type Get = unsafe extern "C-unwind" fn(MIDIEntityRef, c_ulong) -> MIDIEndpointRef;
    let get: Get = match direction {
        Direction::Input => MIDIEntityGetSource,
        Direction::Output => MIDIEntityGetDestination,
    };
    (0..count_in_entity(entity, direction))
        // SAFETY: the call takes an entity and an index, and returns 0 for an
        // entity or an endpoint that is gone. An endpoint of 0 is kept, so
        // each endpoint keeps its index.
        .map(move |index| Endpoint(unsafe { get(entity, index) }))
}

/// The most reads of CoreMIDI's list that [`Endpoint::all`] makes before it
/// takes the last, while endpoints come and go.
const READS: usize = 32;

/// The property of hapto's own that an app's own endpoint's source and
/// destination carry its product instance id in. Every process reads it as
/// soon as the endpoint is made, where CoreMIDI's list of UMP endpoints may
/// list another process's endpoint only later.
const PRODUCT_INSTANCE_ID: &str = "dev.hapto.productInstanceID";

impl Endpoint {
    /// Returns the product instance id that an app's own endpoint, made
    /// with hapto, tags this source or destination with, if it does.
    pub(super) fn product_instance_id(self) -> Option<String> {
        self.string_keyed(&CFString::from_str(PRODUCT_INSTANCE_ID))
    }

    /// Tags this source or destination, the app's own endpoint's, with its
    /// product instance id `id`, and returns CoreMIDI's status.
    pub(super) fn tag_product_instance_id(self, id: &str) -> i32 {
        let (key, value) = (
            CFString::from_str(PRODUCT_INSTANCE_ID),
            CFString::from_str(id),
        );
        // SAFETY: the endpoint is the app's own, and the key and the value
        // live through the call, which copies them.
        unsafe { MIDIObjectSetStringProperty(self.0, &key, &value) }
    }

    /// Returns whether a source or destination that CoreMIDI holds is tagged
    /// as an app's own endpoint's whose product instance id is `id`.
    pub(super) fn is_tagged(id: &str) -> bool {
        [Direction::Input, Direction::Output]
            .into_iter()
            .flat_map(Endpoint::all)
            .any(|endpoint| endpoint.product_instance_id().as_deref() == Some(id))
    }
}

/// Returns whether an endpoint with these active `groups` is for one group of a
/// MIDI 2.0 device. The endpoint for a whole device that has one group has one
/// active group too.
fn is_one_group(groups: Option<i32>, is_whole_device: impl FnOnce() -> bool) -> bool {
    groups.is_some_and(|groups| groups.count_ones() == 1) && !is_whole_device()
}

/// An open device's endpoint, and whether it has left the list.
#[derive(Debug)]
pub(super) struct Presence {
    endpoint: Endpoint,
    direction: Direction,
    /// The count of change notifications when the endpoint was last looked
    /// up.
    checked: AtomicU64,
    left: AtomicBool,
}

impl Presence {
    /// Finds the endpoint that `id` names in `direction`, to follow while
    /// its device is open.
    ///
    /// The count of changes is read before the list, so a change that comes
    /// while the list is read is checked at the next tick.
    pub(super) fn find(direction: Direction, id: &DeviceId) -> Option<Presence> {
        let seen = watch::changes();
        let endpoint = super::find(direction, id)?;
        Some(Presence {
            endpoint,
            direction,
            checked: AtomicU64::new(seen),
            left: AtomicBool::new(false),
        })
    }

    /// Returns the endpoint.
    pub(super) fn endpoint(&self) -> Endpoint {
        self.endpoint
    }

    /// Returns whether the endpoint has left the list. It is looked up again
    /// only if CoreMIDI has sent a change notification since the last
    /// lookup.
    pub(super) fn has_left(&self) -> bool {
        let changes = watch::changes();
        if self.checked.swap(changes, Ordering::AcqRel) != changes
            && !self.endpoint.is_listed(self.direction)
        {
            self.left.store(true, Ordering::Release);
        }
        self.left.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    //! Tests which endpoints of a MIDI 2.0 device the list may leave out.

    use super::is_one_group;

    #[test]
    fn only_an_endpoint_for_one_group_may_be_left_out() {
        assert!(is_one_group(Some(0b100), || false));
        assert!(!is_one_group(Some(1), || true), "a device with one group");
        assert!(!is_one_group(Some(0b11), || true), "a device with two");
        assert!(!is_one_group(None, || false), "a MIDI 1.0 device");
    }
}
