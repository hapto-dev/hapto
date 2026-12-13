//! The component's properties: what `GetPropertyInfo` returns, what
//! `GetProperty` copies out and what `SetProperty` changes, with the scope
//! and element checks of Apple's base classes.
//!
//! A property that the component doesn't have gets `InvalidProperty`, as a
//! host and `auval` expect.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use hapto_params::{Kind, ParamDecl, ParamSet};
use objc2_audio_toolbox::{
    AUChannelInfo, AUPreset, AudioUnitCocoaViewInfo, AudioUnitConnection, AudioUnitParameterInfo,
    HostCallbackInfo, kAudioUnitErr_Initialized, kAudioUnitErr_InvalidElement,
    kAudioUnitErr_InvalidParameter, kAudioUnitErr_InvalidProperty,
    kAudioUnitErr_InvalidPropertyValue, kAudioUnitErr_InvalidScope,
    kAudioUnitErr_PropertyNotWritable, kAudioUnitProperty_AudioUnitMIDIProtocol,
    kAudioUnitProperty_BypassEffect, kAudioUnitProperty_ClassInfo, kAudioUnitProperty_CocoaUI,
    kAudioUnitProperty_ElementCount, kAudioUnitProperty_HostCallbacks,
    kAudioUnitProperty_HostMIDIProtocol, kAudioUnitProperty_LastRenderError,
    kAudioUnitProperty_Latency, kAudioUnitProperty_MIDIOutputCallback,
    kAudioUnitProperty_MIDIOutputCallbackInfo, kAudioUnitProperty_MIDIOutputEventListCallback,
    kAudioUnitProperty_MakeConnection, kAudioUnitProperty_MaximumFramesPerSlice,
    kAudioUnitProperty_OfflineRender, kAudioUnitProperty_ParameterInfo,
    kAudioUnitProperty_ParameterList, kAudioUnitProperty_ParameterStringFromValue,
    kAudioUnitProperty_ParameterValueFromString, kAudioUnitProperty_ParameterValueStrings,
    kAudioUnitProperty_PresentPreset, kAudioUnitProperty_SampleRate,
    kAudioUnitProperty_SetRenderCallback, kAudioUnitProperty_ShouldAllocateBuffer,
    kAudioUnitProperty_StreamFormat, kAudioUnitProperty_SupportedNumChannels,
    kAudioUnitProperty_TailTime, kAudioUnitScope_Global, kAudioUnitScope_Group,
    kAudioUnitScope_Input, kAudioUnitScope_Output, kAudioUnitScope_Part,
    kMusicDeviceProperty_InstrumentCount,
};
use objc2_core_audio_types::AudioStreamBasicDescription;
use objc2_core_foundation::{CFString, CFType};

use super::buses::{Format, RenderCallback, channel_infos, has_input, set_format};
use super::data::{AnyBitPattern, InData, OutData, handed, text_of};
use super::host::Host;
use super::instance::{Bus, Instance, OK, State, UNTITLED};
use super::midi_out::{self, PacketCallback, sends_midi};
use super::params::{self, StringFromValue, ValueFromString};
use super::view::{self, OWNER, Owner};
use super::{is_instrument, state, takes_midi};
use crate::Plugin;
use crate::engine::{Engine, TAIL_INFINITE};

/// The bytes of a stream format that Apple's base classes read, because some
/// hosts pass no more.
const STREAM_FORMAT_BYTES: usize = 36;

/// Declares [`Property`] with each property's id, so that one list maps a
/// property to its id and back.
macro_rules! properties {
    ($($(#[$doc:meta])* $property:ident = $id:expr,)*) => {
        /// A property that the component has.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum Property {
            $($(#[$doc])* $property,)*
        }

        impl Property {
            /// Returns the property with id `id`, if the component has it.
            fn of(id: u32) -> Option<Property> {
                $(
                    if id == $id {
                        return Some(Property::$property);
                    }
                )*
                None
            }

            /// Returns the property's id.
            pub(super) fn id(self) -> u32 {
                match self {
                    $(Property::$property => $id,)*
                }
            }
        }
    };
}

properties! {
    ClassInfo = kAudioUnitProperty_ClassInfo,
    MakeConnection = kAudioUnitProperty_MakeConnection,
    SampleRate = kAudioUnitProperty_SampleRate,
    ParameterList = kAudioUnitProperty_ParameterList,
    ParameterInfo = kAudioUnitProperty_ParameterInfo,
    StreamFormat = kAudioUnitProperty_StreamFormat,
    ElementCount = kAudioUnitProperty_ElementCount,
    Latency = kAudioUnitProperty_Latency,
    SupportedNumChannels = kAudioUnitProperty_SupportedNumChannels,
    MaximumFramesPerSlice = kAudioUnitProperty_MaximumFramesPerSlice,
    ParameterValueStrings = kAudioUnitProperty_ParameterValueStrings,
    TailTime = kAudioUnitProperty_TailTime,
    BypassEffect = kAudioUnitProperty_BypassEffect,
    LastRenderError = kAudioUnitProperty_LastRenderError,
    SetRenderCallback = kAudioUnitProperty_SetRenderCallback,
    HostCallbacks = kAudioUnitProperty_HostCallbacks,
    CocoaUi = kAudioUnitProperty_CocoaUI,
    ParameterStringFromValue = kAudioUnitProperty_ParameterStringFromValue,
    PresentPreset = kAudioUnitProperty_PresentPreset,
    OfflineRender = kAudioUnitProperty_OfflineRender,
    ParameterValueFromString = kAudioUnitProperty_ParameterValueFromString,
    ShouldAllocateBuffer = kAudioUnitProperty_ShouldAllocateBuffer,
    MidiProtocol = kAudioUnitProperty_AudioUnitMIDIProtocol,
    HostMidiProtocol = kAudioUnitProperty_HostMIDIProtocol,
    MidiOutputs = kAudioUnitProperty_MIDIOutputCallbackInfo,
    MidiOutputCallback = kAudioUnitProperty_MIDIOutputCallback,
    MidiOutputEventListCallback = kAudioUnitProperty_MIDIOutputEventListCallback,
    InstrumentCount = kMusicDeviceProperty_InstrumentCount,
    /// The private property that names the instance, for the view factory.
    Owner = OWNER,
}

/// A scope that the component has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    Global,
    Input,
    Output,
    Group,
    Part,
}

impl Scope {
    /// Returns the scope `scope`, or `InvalidScope` for one that the
    /// component doesn't have.
    fn of(scope: u32) -> Result<Scope, i32> {
        [
            (kAudioUnitScope_Global, Scope::Global),
            (kAudioUnitScope_Input, Scope::Input),
            (kAudioUnitScope_Output, Scope::Output),
            (kAudioUnitScope_Group, Scope::Group),
            (kAudioUnitScope_Part, Scope::Part),
        ]
        .into_iter()
        .find(|&(code, _)| code == scope)
        .map(|(_, scope)| scope)
        .ok_or(kAudioUnitErr_InvalidScope)
    }

    /// How many elements the scope has in `P`'s component: one in the global
    /// and output scopes, one in the input scope for a plugin with inputs,
    /// and none in the group and part scopes.
    fn elements<P: Plugin>(self) -> u32 {
        match self {
            Scope::Global | Scope::Output => 1,
            Scope::Input => u32::from(has_input::<P>()),
            Scope::Group | Scope::Part => 0,
        }
    }

    /// Checks that the scope has element `element`.
    fn check<P: Plugin>(self, element: u32) -> Result<(), i32> {
        if element < self.elements::<P>() {
            Ok(())
        } else {
            Err(kAudioUnitErr_InvalidElement)
        }
    }
}

/// The scope and element that a property is asked for in.
#[derive(Debug, Clone, Copy)]
enum Place {
    /// The global scope's element.
    Global,
    /// The input bus, through the input scope or the global scope.
    Input,
    /// A bus: the input scope's element or the output scope's, which the
    /// global scope names too.
    Bus,
    /// The input scope's element or the output scope's.
    InputOrOutput,
    /// A parameter, which the element names, in the global scope.
    Parameter,
    /// A parameter that has a list of choices.
    Choice,
    /// A scope that the component has, with any element.
    AnyElement,
    /// Any scope and element.
    Anywhere,
}

/// When `GetPropertyInfo` calls a property writable. A set of a property that
/// is never writable is refused before its data is read.
#[derive(Debug, Clone, Copy)]
enum Access {
    Never,
    Always,
    /// While the instance is uninitialized.
    Uninitialized,
}

/// Where a property is asked for, its size, and when a host may set it.
#[derive(Debug, Clone, Copy)]
struct Shape {
    place: Place,
    size: usize,
    access: Access,
}

/// What `GetPropertyInfo` returns for a property.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Info {
    pub(super) size: u32,
    pub(super) writable: bool,
}

// SAFETY: a number and a raw pointer.
unsafe impl AnyBitPattern for AUPreset {}
// SAFETY: numbers.
unsafe impl AnyBitPattern for AudioStreamBasicDescription {}

impl State {
    /// The bus that `scope` names: the input bus in the input scope, and the
    /// output bus in the output and global scopes.
    fn bus(&self, scope: Scope) -> &Bus {
        if scope == Scope::Input {
            &self.input
        } else {
            &self.output
        }
    }

    fn bus_mut(&mut self, scope: Scope) -> &mut Bus {
        if scope == Scope::Input {
            &mut self.input
        } else {
            &mut self.output
        }
    }
}

/// Checks that `scope` and `element` name `place` in `P`'s component.
fn check_place<P: Plugin>(
    set: &ParamSet,
    place: Place,
    scope: u32,
    element: u32,
) -> Result<(), i32> {
    // The scope must be in `allowed`. The element must exist in `counted_in`,
    // or in the scope itself when `counted_in` is `None`.
    let within = |allowed: &[Scope], counted_in: Option<Scope>| {
        let scope = Scope::of(scope)?;
        if !allowed.contains(&scope) {
            return Err(kAudioUnitErr_InvalidScope);
        }
        counted_in.unwrap_or(scope).check::<P>(element)
    };
    match place {
        Place::Global => within(&[Scope::Global], None),
        Place::Input => within(&[Scope::Input, Scope::Global], Some(Scope::Input)),
        Place::Bus => within(&[Scope::Input, Scope::Output, Scope::Global], None),
        Place::InputOrOutput => within(&[Scope::Input, Scope::Output], None),
        Place::Parameter => parameter(set, scope, element).map(drop),
        Place::Choice => match parameter(set, scope, element)?.kind {
            Kind::Choice(_) => Ok(()),
            _ => Err(kAudioUnitErr_InvalidProperty),
        },
        Place::AnyElement => Scope::of(scope).map(drop),
        Place::Anywhere => Ok(()),
    }
}

/// Returns the parameter that a parameter property's element names, in the
/// global scope.
fn parameter(set: &ParamSet, scope: u32, element: u32) -> Result<&ParamDecl, i32> {
    if scope != kAudioUnitScope_Global {
        return Err(kAudioUnitErr_InvalidParameter);
    }
    params::param(set, element)
        .map(|(_, decl)| decl)
        .ok_or(kAudioUnitErr_InvalidParameter)
}

impl<P: Plugin> Instance<P> {
    /// Returns the shape of `property` in `P`'s component, or `None` for a
    /// property that the component doesn't have.
    fn shape(&self, engine: &Engine<P, Host>, property: Property, scope: u32) -> Option<Shape> {
        use Access::{Always, Never, Uninitialized};
        let shape = |place, size, access| Shape {
            place,
            size,
            access,
        };
        let pointer = size_of::<*const c_void>();
        // An input that another unit feeds has that unit's format.
        let format = if scope == kAudioUnitScope_Input && self.is_connected() {
            Never
        } else {
            Uninitialized
        };
        Some(match property {
            Property::ClassInfo => shape(Place::Global, pointer, Always),
            Property::MakeConnection => {
                shape(Place::Input, size_of::<AudioUnitConnection>(), Always)
            }
            Property::SetRenderCallback => shape(Place::Input, size_of::<RenderCallback>(), Always),
            Property::SampleRate => shape(Place::Bus, size_of::<f64>(), format),
            Property::StreamFormat => {
                shape(Place::Bus, size_of::<AudioStreamBasicDescription>(), format)
            }
            Property::ShouldAllocateBuffer => {
                shape(Place::InputOrOutput, size_of::<u32>(), Uninitialized)
            }
            Property::ParameterList => {
                let count = if scope == kAudioUnitScope_Global {
                    engine.set().len()
                } else {
                    0
                };
                shape(Place::AnyElement, count * size_of::<u32>(), Never)
            }
            Property::ParameterInfo => {
                shape(Place::Parameter, size_of::<AudioUnitParameterInfo>(), Never)
            }
            Property::ParameterValueStrings => shape(Place::Choice, pointer, Never),
            Property::ParameterStringFromValue => {
                shape(Place::Anywhere, size_of::<StringFromValue>(), Never)
            }
            Property::ParameterValueFromString => {
                shape(Place::Anywhere, size_of::<ValueFromString>(), Never)
            }
            Property::ElementCount => shape(Place::AnyElement, size_of::<u32>(), Never),
            Property::Latency | Property::TailTime => shape(Place::Global, size_of::<f64>(), Never),
            Property::SupportedNumChannels => shape(
                Place::Global,
                channel_infos::<P>().len() * size_of::<AUChannelInfo>(),
                Never,
            ),
            Property::LastRenderError => shape(Place::Global, size_of::<i32>(), Never),
            Property::MaximumFramesPerSlice => shape(Place::Global, size_of::<u32>(), Always),
            Property::BypassEffect if !is_instrument::<P>() => {
                shape(Place::Global, size_of::<u32>(), Always)
            }
            Property::HostCallbacks => shape(Place::Global, size_of::<HostCallbackInfo>(), Always),
            Property::PresentPreset => shape(Place::Global, size_of::<AUPreset>(), Always),
            Property::OfflineRender => shape(Place::Global, size_of::<u32>(), Always),
            Property::MidiProtocol if takes_midi::<P>() => {
                shape(Place::Global, size_of::<i32>(), Never)
            }
            Property::HostMidiProtocol if takes_midi::<P>() || sends_midi::<P>() => {
                shape(Place::Global, size_of::<i32>(), Uninitialized)
            }
            Property::MidiOutputs if sends_midi::<P>() => shape(Place::Global, pointer, Never),
            Property::MidiOutputCallback if sends_midi::<P>() => {
                shape(Place::Global, size_of::<PacketCallback>(), Always)
            }
            Property::MidiOutputEventListCallback if sends_midi::<P>() => {
                shape(Place::Global, pointer, Always)
            }
            Property::InstrumentCount if is_instrument::<P>() => {
                shape(Place::Global, size_of::<u32>(), Never)
            }
            Property::CocoaUi if self.offers_view() => {
                shape(Place::Global, size_of::<AudioUnitCocoaViewInfo>(), Never)
            }
            Property::Owner => shape(Place::Global, size_of::<Owner>(), Never),
            Property::BypassEffect
            | Property::MidiProtocol
            | Property::HostMidiProtocol
            | Property::MidiOutputs
            | Property::MidiOutputCallback
            | Property::MidiOutputEventListCallback
            | Property::InstrumentCount
            | Property::CocoaUi => return None,
        })
    }

    /// Returns the property that `id` names and its shape, once its scope and
    /// element are checked.
    fn checked(
        &self,
        engine: &Engine<P, Host>,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<(Property, Shape), i32> {
        let property = Property::of(id).ok_or(kAudioUnitErr_InvalidProperty)?;
        let shape = self
            .shape(engine, property, scope)
            .ok_or(kAudioUnitErr_InvalidProperty)?;
        check_place::<P>(engine.set(), shape.place, scope, element)?;
        Ok((property, shape))
    }

    /// Handles `GetPropertyInfo`.
    pub(super) fn property_info(
        &self,
        engine: &Engine<P, Host>,
        id: u32,
        scope: u32,
        element: u32,
    ) -> Result<Info, i32> {
        let (_, shape) = self.checked(engine, id, scope, element)?;
        let writable = match shape.access {
            Access::Never => false,
            Access::Always => true,
            Access::Uninitialized => !self.is_initialized(),
        };
        Ok(Info {
            size: u32::try_from(shape.size).unwrap_or(u32::MAX),
            writable,
        })
    }

    /// Handles `GetProperty`, writing the property's value to `out`.
    pub(super) fn get_property(
        &self,
        engine: &Engine<P, Host>,
        id: u32,
        scope: u32,
        element: u32,
        out: &mut OutData,
    ) -> Result<(), i32> {
        let (property, _) = self.checked(engine, id, scope, element)?;
        let set = engine.set();
        let rate = || self.state().output.format.rate;
        match property {
            Property::ClassInfo => {
                let preset = self.state().preset.clone();
                out.write(handed(state::save::<P>(engine, &preset)));
            }
            Property::SampleRate => out.write(self.state().bus(Scope::of(scope)?).format.rate),
            Property::StreamFormat => {
                out.write(self.state().bus(Scope::of(scope)?).format.description());
            }
            Property::ShouldAllocateBuffer => {
                out.write(u32::from(self.state().bus(Scope::of(scope)?).allocate));
            }
            Property::ParameterList if scope == kAudioUnitScope_Global => {
                out.write_all(&params::list(set));
            }
            Property::ParameterList => out.write_all::<u32>(&[]),
            Property::ParameterInfo => out.write(params::info(parameter(set, scope, element)?)),
            Property::ParameterValueStrings => {
                let strings = params::value_strings(parameter(set, scope, element)?)
                    .ok_or(kAudioUnitErr_InvalidProperty)?;
                out.write(handed(strings));
            }
            Property::ParameterStringFromValue => {
                let request = out.request()?;
                out.write(params::string_from_value(set, request)?);
            }
            Property::ParameterValueFromString => {
                let request = out.request()?;
                out.write(params::value_from_string(set, request)?);
            }
            Property::ElementCount => out.write(Scope::of(scope)?.elements::<P>()),
            Property::Latency => out.write(f64::from(engine.latency()) / rate()),
            Property::TailTime => out.write(match engine.tail() {
                // Infinity, as JUCE's plugins report a tail that never ends.
                TAIL_INFINITE => f64::INFINITY,
                frames => f64::from(frames) / rate(),
            }),
            Property::SupportedNumChannels => out.write_all(&channel_infos::<P>()),
            Property::LastRenderError => {
                out.write(self.shared.last_error.swap(OK, Ordering::AcqRel));
            }
            Property::MaximumFramesPerSlice => {
                out.write(self.shared.max_frames.load(Ordering::Acquire));
            }
            Property::BypassEffect => out.write(u32::from(self.bypassed(set))),
            Property::HostCallbacks => out.write(self.state().host_callbacks),
            Property::PresentPreset => {
                let name = CFString::from_str(&self.state().preset);
                out.write(AUPreset {
                    presetNumber: -1,
                    presetName: handed(name),
                });
            }
            Property::OfflineRender => out.write(u32::from(self.state().offline)),
            Property::MidiProtocol => out.write(self.midi_protocol().id()),
            Property::MidiOutputs => midi_out::write_outputs(out),
            Property::InstrumentCount => out.write(0_u32),
            Property::CocoaUi => {
                out.write(view::cocoa_view_info::<P>().ok_or(kAudioUnitErr_InvalidPropertyValue)?);
            }
            Property::Owner => out.write(self.owner()),
            // Properties that a host only sets.
            Property::MakeConnection
            | Property::SetRenderCallback
            | Property::HostMidiProtocol
            | Property::MidiOutputCallback
            | Property::MidiOutputEventListCallback => {
                return Err(kAudioUnitErr_InvalidProperty);
            }
        }
        Ok(())
    }

    /// Handles `SetProperty`, and returns the property whose listeners are
    /// notified, if it changed anything.
    pub(super) fn set_property(
        &self,
        engine: &Engine<P, Host>,
        id: u32,
        scope: u32,
        element: u32,
        data: InData,
    ) -> Result<Option<Property>, i32> {
        let (property, shape) = self.checked(engine, id, scope, element)?;
        if matches!(shape.access, Access::Never) {
            return Err(kAudioUnitErr_PropertyNotWritable);
        }
        let changed = |changed: bool| changed.then_some(property);
        Ok(match property {
            Property::ClassInfo => {
                let info = data.read::<*const CFType>()?;
                // SAFETY: the header's contract: the host passes a property
                // list, or null.
                let name = unsafe { state::restore::<P>(engine, info) }?;
                self.state().preset = name.unwrap_or_else(|| UNTITLED.to_owned());
                // The host restored the state itself, so its listeners are
                // notified of the preset alone, as Apple's base classes
                // notify them.
                Some(Property::PresentPreset)
            }
            Property::SampleRate => {
                let rate = data.read::<f64>()?;
                let mut state = self.state();
                let bus = state.bus_mut(Scope::of(scope)?);
                let description = Format { rate, ..bus.format }.description();
                set_format(bus, &description, self.is_initialized())?
                    .then_some(Property::StreamFormat)
            }
            Property::StreamFormat => {
                let description = data.read_least(STREAM_FORMAT_BYTES)?;
                let mut state = self.state();
                let bus = state.bus_mut(Scope::of(scope)?);
                changed(set_format(bus, &description, self.is_initialized())?)
            }
            Property::ShouldAllocateBuffer => {
                if self.is_initialized() {
                    return Err(kAudioUnitErr_Initialized);
                }
                let allocate = data.read::<u32>()? != 0;
                let mut state = self.state();
                let bus = state.bus_mut(Scope::of(scope)?);
                changed(std::mem::replace(&mut bus.allocate, allocate) != allocate)
            }
            Property::MaximumFramesPerSlice => changed(self.set_max_frames(data.read()?)?),
            Property::BypassEffect => changed(self.set_bypass(engine, data.read::<u32>()? != 0)),
            Property::MakeConnection => {
                if self.connect(data.read()?)? {
                    // The input took the source's format, and its listeners
                    // hear that first, as Apple's base classes announce it.
                    self.notify(Property::StreamFormat, kAudioUnitScope_Input, 0);
                }
                Some(property)
            }
            Property::SetRenderCallback => {
                self.set_render_callback(data.read()?);
                Some(property)
            }
            // A host that clears them passes no data, and an older one passes
            // fewer than all.
            Property::HostCallbacks => {
                self.state().host_callbacks = data.read_least(0)?;
                None
            }
            Property::PresentPreset => {
                self.state().preset = preset_name(data.read()?)?;
                Some(property)
            }
            Property::OfflineRender => {
                let offline = data.read::<u32>()? != 0;
                changed(std::mem::replace(&mut self.state().offline, offline) != offline)
            }
            Property::HostMidiProtocol => {
                let changed = self.set_host_protocol(data)?;
                if changed {
                    // The component's own protocol follows the host's.
                    self.notify(Property::MidiProtocol, kAudioUnitScope_Global, 0);
                }
                changed.then_some(property)
            }
            Property::MidiOutputCallback => {
                self.set_packet_callback(data)?;
                Some(property)
            }
            Property::MidiOutputEventListCallback => {
                self.set_event_list_callback(data)?;
                Some(property)
            }
            // `shape` calls the rest never writable, which the check above
            // refused.
            _ => return Err(kAudioUnitErr_PropertyNotWritable),
        })
    }
}

/// Returns the name of the preset that a host sets, which must be one of the
/// user's own, because the component has no factory presets.
fn preset_name(preset: AUPreset) -> Result<String, i32> {
    if preset.presetNumber >= 0 {
        return Err(kAudioUnitErr_InvalidPropertyValue);
    }
    // SAFETY: the header's contract: the host passes a string, or null.
    unsafe { text_of(preset.presetName) }.ok_or(kAudioUnitErr_InvalidPropertyValue)
}
