//! How a host maps its MIDI controllers to the proxies and to the plugin's
//! own parameters. `IMidiMapping` and `IMidiMapping2` list them, and
//! `IMidiLearn2` receives each controller that the host reports as it plays,
//! so the pool can carry a MIDI 2.0 controller for learn.
//!
//! Cubase asks only `IMidiMapping2` when a plugin has it, so the grid is
//! listed through both. Only `IMidiMapping2` can name a MIDI 2.0 controller,
//! so it alone lists the registered controllers that the plugin ties to its
//! parameters, on the channels where its profiles let each list, as
//! [`Plugin::profiles`](crate::Plugin::profiles) says. A host reads the lists
//! at load, and again inside each
//! `restartComponent(kMidiCCAssignmentChanged)`, which a tick sends after the
//! pool changed or the profiles moved a registered controller. Its read of
//! the MIDI 2.0 list frees the slots that the pool let go, since the host no
//! longer sends to them. It also has the host shown each value that it writes
//! to a registered controller's parameter from then on, because Cubase sends
//! the controller there and leaves its own display as it was.

use ::vst3::Steinberg::Vst::{
    BusDirections, BusDirections_, BusIndex, CtrlNumber, IMidiLearn2Trait, IMidiMapping2Trait,
    IMidiMappingTrait, Midi1ControllerParamIDAssignment, Midi1ControllerParamIDAssignmentList,
    Midi2Controller, Midi2ControllerParamIDAssignment, Midi2ControllerParamIDAssignmentList,
    MidiChannel, ParamID,
};
use ::vst3::Steinberg::{
    int16, int32, kInternalError, kInvalidArgument, kNotInitialized, kResultFalse, kResultTrue,
    tresult, uint32,
};
use hapto_midi::{Channel, Group};
use hapto_params::host_id;

use super::Component;
use super::expression::event_channel;
use super::midi::{CHANNELS, GRID, GridProxy};
use super::pool::{Assignable, Reported};
use super::profiles::{Item, Told};
use crate::{Plugin, RegisteredController};

/// The proxies that carry a host's MIDI 1.0 controllers, one for each
/// channel and controller on each group's event bus, as JUCE's wrapper maps
/// them, and none for a plugin that takes no MIDI.
impl<P: Plugin> IMidiMappingTrait for Component<P> {
    unsafe fn getMidiControllerAssignment(
        &self,
        bus: int32,
        channel: int16,
        controller: int16,
        id: *mut ParamID,
    ) -> tresult {
        self.guard(kInternalError, || {
            let proxy = event_channel::<P>(bus, channel)
                .and_then(|(group, channel)| GridProxy::mapped(group, channel, controller));
            // SAFETY: by the SDK's contract, `id` is null or valid for
            // writing one `ParamID` until this call returns.
            match (proxy, unsafe { id.as_mut() }) {
                (Some(proxy), Some(id)) => {
                    *id = proxy.id();
                    kResultTrue
                }
                (None, _) => kResultFalse,
                (_, None) => kInvalidArgument,
            }
        })
    }
}

/// Each group's grid as the list of MIDI 1.0 controllers, and the plugin's
/// registered controllers and the pool's bound proxies as the list of
/// MIDI 2.0 controllers, each on its group's input bus. A plugin that takes
/// no MIDI lists none, and none goes out.
impl<P: Plugin> IMidiMapping2Trait for Component<P> {
    unsafe fn getNumMidi2ControllerAssignments(&self, direction: BusDirections) -> uint32 {
        self.guard(0, || {
            self.midi2_list(direction)
                .map_or(0, |assignments| count(&assignments))
        })
    }

    unsafe fn getMidi2ControllerAssignments(
        &self,
        direction: BusDirections,
        list: *const Midi2ControllerParamIDAssignmentList,
    ) -> tresult {
        self.guard(kInternalError, || {
            // SAFETY: by the SDK's contract, `list` is the host's list,
            // readable until this call returns.
            let Some(list) = (unsafe { list.as_ref() }) else {
                return kInvalidArgument;
            };
            // A partial list would read as whole, so a list that can't be
            // made writes nothing and frees no slot.
            let Some(assignments) = self.midi2_list(direction) else {
                return kResultFalse;
            };
            // SAFETY: by the SDK's contract, the host's list has room for
            // `count` assignments at `map`.
            let written = unsafe { write_list(list.map, list.count, &assignments) };
            if written == kResultTrue && maps_input::<P>(direction) {
                self.pool.read();
                if let Some(engine) = self.engine() {
                    engine.controllers_mapped();
                }
            }
            written
        })
    }

    unsafe fn getNumMidi1ControllerAssignments(&self, direction: BusDirections) -> uint32 {
        self.guard(0, || count(&midi1_list::<P>(direction)))
    }

    unsafe fn getMidi1ControllerAssignments(
        &self,
        direction: BusDirections,
        list: *const Midi1ControllerParamIDAssignmentList,
    ) -> tresult {
        self.guard(kInternalError, || {
            // SAFETY: by the SDK's contract, `list` is the host's list,
            // readable until this call returns.
            let Some(list) = (unsafe { list.as_ref() }) else {
                return kInvalidArgument;
            };
            // SAFETY: by the SDK's contract, the host's list has room for
            // `count` assignments at `map`.
            unsafe { write_list(list.map, list.count, &midi1_list::<P>(direction)) }
        })
    }
}

/// The controllers that the host reports as it plays. A MIDI 2.0 assignable
/// controller that a mapping listens to, or that armed learn may capture,
/// takes a proxy of the pool, and the next tick tells the host. The grid
/// carries every MIDI 1.0 controller already.
impl<P: Plugin> IMidiLearn2Trait for Component<P> {
    unsafe fn onLiveMidi2ControllerInput(
        &self,
        index: BusIndex,
        channel: MidiChannel,
        controller: Midi2Controller,
    ) -> tresult {
        self.guard(kInternalError, || {
            let Some(controller) = event_channel::<P>(index, int16::from(channel))
                .and_then(|(group, channel)| Assignable::of(group, channel, controller))
            else {
                return kResultFalse;
            };
            let Some(engine) = self.engine() else {
                return kNotInitialized;
            };
            let Some(main) = engine.main() else {
                return kResultFalse;
            };
            let reported = engine.read_learn(&main, |learn| self.pool.report(controller, learn));
            let Some(reported) = reported else {
                return kResultFalse;
            };
            match reported {
                Reported::Bound | Reported::Carried => kResultTrue,
                Reported::Ignored => kResultFalse,
                Reported::Full { newly } => {
                    if newly {
                        engine.pool_full();
                    }
                    kResultFalse
                }
            }
        })
    }

    unsafe fn onLiveMidi1ControllerInput(
        &self,
        _index: BusIndex,
        _channel: MidiChannel,
        _controller: CtrlNumber,
    ) -> tresult {
        kResultFalse
    }
}

impl<P: Plugin> Component<P> {
    /// Returns the list of MIDI 2.0 controllers in `direction`, on the input
    /// of a plugin that takes MIDI. The plugin's registered controllers come
    /// first, where its profiles let each list, and then each proxy that the
    /// pool binds. Returns `None` where
    /// [`with_told`](Component::with_told) refuses the call.
    fn midi2_list(
        &self,
        direction: BusDirections,
    ) -> Option<Vec<Midi2ControllerParamIDAssignment>> {
        if !maps_input::<P>(direction) {
            return Some(Vec::new());
        }
        let mut list: Vec<_> = self.with_told(|told| {
            registered_list::<P>(told)
                .map(|(group, channel, tied)| registered(tied, group, channel))
                .collect()
        })?;
        let bound = self
            .pool
            .bound()
            .map(|(proxy, controller)| Midi2ControllerParamIDAssignment {
                pId: proxy.id(),
                busIndex: int32::from(controller.group),
                channel: controller.channel,
                controller: controller.into(),
            });
        list.extend(bound);
        Some(list)
    }
}

/// Returns plugin `P`'s registered controllers, each with the group and the
/// channel of a bus where it lists, group by group and channel by channel.
/// Each lists on every channel of each group that `P` takes, but one that a
/// profile in `told` claims lists only where the profile is on.
///
/// The engine refused to build an instance whose keys name no parameter, so
/// each key's host id is one of the plugin's parameters.
pub(super) fn registered_list<P: Plugin>(
    told: Told<'_>,
) -> impl Iterator<Item = (u8, u8, &'static RegisteredController)> + '_ {
    let declared = P::INFO.registered_controllers;
    let channels = (0..CHANNELS).filter_map(|channel| u8::try_from(channel).ok());
    (0..P::INFO.midi_groups).flat_map(move |group| {
        channels.clone().flat_map(move |channel| {
            declared.iter().filter_map(move |tied| {
                let item = Item::Registered(tied.bank(), tied.index());
                let (at, on) = (Group::from_wire(group), Channel::from_wire(channel));
                told.lists(item, at, on).then_some((group, channel, tied))
            })
        })
    })
}

/// Returns the assignment of `tied` on `channel` of `group`'s bus.
fn registered(
    tied: &RegisteredController,
    group: u8,
    channel: u8,
) -> Midi2ControllerParamIDAssignment {
    Midi2ControllerParamIDAssignment {
        pId: host_id(tied.key()),
        busIndex: int32::from(group),
        channel,
        controller: Midi2Controller {
            // Bit 7 of the first byte marks a registered controller.
            byte1: 0x80 | tied.bank(),
            byte2: tied.index(),
        },
    }
}

/// Returns the list of MIDI 1.0 controllers in `direction`: each group's
/// grid, on the input of a plugin `P` that takes MIDI.
fn midi1_list<P: Plugin>(direction: BusDirections) -> Vec<Midi1ControllerParamIDAssignment> {
    let groups = if maps_input::<P>(direction) {
        P::INFO.midi_groups
    } else {
        0
    };
    (0..groups)
        .flat_map(|group| (0..GRID).filter_map(move |index| GridProxy::at(group, index)))
        .map(|proxy| Midi1ControllerParamIDAssignment {
            pId: proxy.id(),
            busIndex: int32::from(proxy.group()),
            channel: proxy.channel(),
            controller: CtrlNumber::from(proxy.controller()),
        })
        .collect()
}

/// Returns whether `direction` is the input, for a plugin `P` that takes
/// MIDI, where its controllers are mapped.
fn maps_input<P: Plugin>(direction: BusDirections) -> bool {
    P::INFO.midi_input && direction == BusDirections_::kInput
}

/// Returns how many assignments `list` holds, as the host counts them.
fn count<T>(list: &[T]) -> uint32 {
    uint32::try_from(list.len()).unwrap_or(0)
}

/// Writes `assignments` into the host's list of `count` at `map`. Returns
/// `kResultFalse`, writing nothing, when `count` isn't how many there are,
/// because the list changed since the host counted it.
///
/// # Safety
///
/// `map` is null with `count` 0, or valid for writing `count` assignments
/// until this call returns.
unsafe fn write_list<T: Copy>(map: *mut T, count: uint32, assignments: &[T]) -> tresult {
    if usize::try_from(count).ok() != Some(assignments.len()) {
        return kResultFalse;
    }
    if map.is_null() {
        return if assignments.is_empty() {
            kResultTrue
        } else {
            kInvalidArgument
        };
    }
    for (index, assignment) in assignments.iter().enumerate() {
        // SAFETY: by the caller's contract, `map` has room for `count`
        // assignments, and `index` is below `count`.
        unsafe { map.add(index).write(*assignment) };
    }
    kResultTrue
}
