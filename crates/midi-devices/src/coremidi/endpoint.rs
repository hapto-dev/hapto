//! A source or destination in CoreMIDI's list, what the list says about it,
//! and whether an open one is still there.

use std::ffi::c_ulong;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_midi::{
    MIDIEndpointGetEntity, MIDIEndpointRef, MIDIEntityGetDestination,
    MIDIEntityGetNumberOfDestinations, MIDIEntityGetNumberOfSources, MIDIEntityGetSource,
    MIDIEntityRef, MIDIGetDestination, MIDIGetNumberOfDestinations, MIDIGetNumberOfSources,
    MIDIGetSource, MIDIObjectGetIntegerProperty, MIDIObjectGetStringProperty, MIDIObjectRef,
    MIDIProtocolID, kMIDIPropertyDisplayName, kMIDIPropertyName, kMIDIPropertyOffline,
    kMIDIPropertyPrivate, kMIDIPropertyProtocolID, kMIDIPropertyUniqueID,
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
    DisplayName,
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
                Property::DisplayName => kMIDIPropertyDisplayName,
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

impl Endpoint {
    /// Returns the endpoints of `direction` that the list shows, each with
    /// its name, in CoreMIDI's order.
    ///
    /// An endpoint whose name can't be read is left out. While an app makes
    /// and disposes of endpoints, a read of CoreMIDI's list can return one
    /// whose properties are already gone, which would be listed with no name
    /// and keyed by none.
    pub(super) fn listed(direction: Direction) -> Vec<(Endpoint, String)> {
        Endpoint::all(direction)
            .into_iter()
            .filter(|endpoint| endpoint.is_shown())
            .filter_map(|endpoint| Some((endpoint, endpoint.name()?)))
            .collect()
    }

    /// Returns whether the list shows the endpoint now. It reads only the
    /// endpoint's own properties.
    fn is_listed(self, direction: Direction) -> bool {
        Endpoint::all(direction).contains(&self) && self.is_shown()
    }

    /// Returns every endpoint of `direction` that CoreMIDI holds, in its
    /// order, whether the list shows it or not.
    ///
    /// CoreMIDI's list is read by index, and an endpoint disposed of during
    /// a read moves every later one down a place, so the read can miss one.
    /// So the list is read until two reads in a row agree, at most
    /// [`READS`] times.
    fn all(direction: Direction) -> Vec<Endpoint> {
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

    /// Returns whether the list shows the endpoint, which it does when the
    /// endpoint is online and not private to the app that made it.
    fn is_shown(self) -> bool {
        !self.flag(Property::Private) && !self.flag(Property::Offline)
    }

    /// Returns the endpoint's name as CoreMIDI shows it, which for a device's
    /// endpoint includes the device's name, or `None` if neither name can be
    /// read.
    fn name(self) -> Option<String> {
        self.string(Property::DisplayName)
            .or_else(|| self.string(Property::Name))
    }

    /// Returns the key that identifies the endpoint, whose name is `name`,
    /// from one read of the list to the next.
    ///
    /// A device's endpoint is keyed by the unique id that CoreMIDI gives it.
    /// A virtual endpoint, which an app makes, belongs to no device and may
    /// get a new id each time its app runs, so it is keyed by its name.
    pub(super) fn key(self, name: &str) -> String {
        match self.integer(Property::UniqueId) {
            Some(id) if self.entity_ref().is_some() => format!("{:08X}", id.cast_unsigned()),
            _ => format!("virtual:{name}"),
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

    /// Returns whether an integer property is set and not 0.
    fn flag(self, property: Property) -> bool {
        self.integer(property).is_some_and(|value| value != 0)
    }

    fn integer(self, property: Property) -> Option<i32> {
        integer(self.0, property)
    }

    fn string(self, property: Property) -> Option<String> {
        let mut value: *const CFString = ptr::null();
        // SAFETY: the key is CoreMIDI's, and `value` is a place for the
        // result, which lives through the call.
        let status = unsafe {
            MIDIObjectGetStringProperty(self.0, property.key(), NonNull::from(&mut value))
        };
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

/// Returns how many endpoints of `direction` `entity` holds.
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
const READS: usize = 8;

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
