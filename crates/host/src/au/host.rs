//! The host as the engine reaches it. The plugin's own edits go out as
//! AudioToolbox's parameter events, and what the host must read again goes
//! to the instance's property listeners.

use std::ffi::c_void;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use hapto_params::{HostEvent, ParamId, ParamSet};
use objc2_audio_toolbox::{
    AUParameterListenerNotify, AudioComponentInstance, AudioUnitEventType, AudioUnitParameter,
    kAUParameterListener_AnyParameter, kAudioUnitProperty_BypassEffect,
    kAudioUnitProperty_ClassInfo, kAudioUnitProperty_Latency, kAudioUnitProperty_PresentPreset,
    kAudioUnitScope_Global,
};

use super::listeners::Listeners;
use crate::engine::{HostLink, Restart};

/// The component instance that AudioToolbox gave at `Open`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unit(AudioComponentInstance);

// SAFETY: a component instance is a handle that AudioToolbox resolves on any
// thread, and Hapto passes it back only while the instance is open.
unsafe impl Send for Unit {}
// SAFETY: as for `Send`, the handle is only copied and passed back.
unsafe impl Sync for Unit {}

impl Unit {
    pub(super) fn new(unit: AudioComponentInstance) -> Unit {
        Unit(unit)
    }

    pub(super) fn get(self) -> AudioComponentInstance {
        self.0
    }

    /// Returns global parameter `id` of the instance, as AudioToolbox's
    /// parameter calls name it.
    fn parameter(self, id: u32) -> AudioUnitParameter {
        AudioUnitParameter {
            mAudioUnit: self.0,
            mParameterID: id,
            mScope: kAudioUnitScope_Global,
            mElement: 0,
        }
    }
}

/// An event that AudioToolbox passes to the host's listeners, for one
/// parameter, as `AudioUnitUtilities.h` lays it out.
#[repr(C)]
pub(super) struct AudioUnitEvent {
    pub(super) event_type: AudioUnitEventType,
    pub(super) parameter: AudioUnitParameter,
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    /// Sends an event to every listener of the event's parameter, as
    /// `AudioUnitUtilities.h` declares it.
    pub(super) fn AUEventListenerNotify(
        sending_listener: *mut c_void,
        sending_object: *mut c_void,
        event: *const AudioUnitEvent,
    ) -> i32;
}

/// Notifies the host's parameter listeners that the parameter with host id
/// `id` changed.
pub(super) fn parameter_changed(unit: Unit, id: u32) {
    let mut parameter = unit.parameter(id);
    // SAFETY: the parameter lives through the call, which names the open
    // instance and keeps no pointer to it.
    unsafe {
        AUParameterListenerNotify(
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::NonNull::from(&mut parameter),
        )
    };
}

/// The plugin's gestures that are open, so that an announcement of a change
/// of state waits for them to end.
#[derive(Default)]
struct Gestures {
    open: AtomicU32,
    /// A change of state that waits for every gesture to end.
    state_waits: AtomicBool,
}

/// The host link: the instance, and its property listeners.
#[derive(Clone)]
pub(crate) struct Host {
    unit: Unit,
    listeners: Arc<Listeners>,
    gestures: Arc<Gestures>,
}

impl Host {
    pub(super) fn new(unit: Unit, listeners: Arc<Listeners>) -> Host {
        Host {
            unit,
            listeners,
            gestures: Arc::default(),
        }
    }

    /// Notifies the listeners of the global property `property` that it
    /// changed.
    fn announce(&self, property: u32) {
        self.listeners
            .notify(self.unit, property, kAudioUnitScope_Global, 0);
    }

    /// Notifies the host that the state changed. Logic listens to the
    /// present preset rather than the class info, so the listeners of both
    /// are notified. The preset itself is unchanged.
    fn announce_state(&self) {
        self.announce(kAudioUnitProperty_ClassInfo);
        self.announce(kAudioUnitProperty_PresentPreset);
    }
}

impl HostLink for Host {
    /// A host reads the latency as a property when it chooses, so a change
    /// is announced at the next tick to the latency's listeners.
    const ACTIVATION_TELLS_LATENCY: bool = false;
    /// The host sets each parameter on its own, not in queues with a block.
    const QUEUES: bool = false;
    /// Audio Units has no property that carries them.
    const READS_ARTICULATIONS: bool = false;
    /// Hapto's Audio Units component lists nothing from them.
    const READS_PROFILES: bool = false;
    /// The exporter replies in a render while the host has set a MIDI output
    /// callback, which the replies go out through.
    const ANSWERS_MIDI_CI: bool = true;
    /// AudioToolbox on macOS 26.3 passes at most 128 messages of a MIDI 2.0
    /// event list in a render back from a component that it loads out of
    /// process, and drops the rest. A component can't tell whether it runs
    /// out of process, so a block sends at most 96 packets of replies, which
    /// leaves room for 32 of the plugin's own messages.
    const MIDI_CI_REPLY_BUDGET: Option<NonZeroUsize> = NonZeroUsize::new(96);

    /// The exporter sends no MIDI Message Report. No Audio Units host has
    /// been checked to keep a reply off the track's MIDI output, where a
    /// report's notes and controllers could be recorded or played on, as the
    /// JUCE adapter keeps them off as Audio Units for the same reason.
    fn reports_midi(&self) -> bool {
        false
    }

    /// Sends the host's listeners one edit, as a gesture's begin, a value
    /// or its end. The event carries no value, because a listener
    /// reads the parameter, which already holds the plugin's edit.
    fn tell(&self, set: &ParamSet, event: HostEvent) {
        let (event_type, id) = match event {
            HostEvent::Begin(id) => (AudioUnitEventType::BeginParameterChangeGesture, id),
            HostEvent::Value { id, .. } => (AudioUnitEventType::ParameterValueChange, id),
            HostEvent::End(id) => (AudioUnitEventType::EndParameterChangeGesture, id),
        };
        let event = AudioUnitEvent {
            event_type,
            parameter: self.unit.parameter(set.host_id(id)),
        };
        // SAFETY: the event lives through the call, which names the open
        // instance and keeps no pointer to it.
        unsafe { AUEventListenerNotify(std::ptr::null_mut(), std::ptr::null_mut(), &event) };
        match event_type {
            AudioUnitEventType::BeginParameterChangeGesture => {
                self.gestures.open.fetch_add(1, Ordering::AcqRel);
            }
            AudioUnitEventType::EndParameterChangeGesture => {
                let open = self
                    .gestures
                    .open
                    .update(Ordering::AcqRel, Ordering::Acquire, |open| {
                        open.saturating_sub(1)
                    });
                if open <= 1 && self.gestures.state_waits.swap(false, Ordering::AcqRel) {
                    self.announce_state();
                }
            }
            _ if set.bypass() == Some(id) => self.announce(kAudioUnitProperty_BypassEffect),
            _ => {}
        }
    }

    fn shows_at_tick(&self) -> bool {
        true
    }

    /// Sends the host's listeners a value event with no gesture around it, as
    /// for an edit's value otherwise. Logic Pro 12.2 shows the value and
    /// records it in none of its automation modes.
    fn show_value(&self, set: &ParamSet, id: ParamId, normalized: f64) {
        self.tell(set, HostEvent::Value { id, normalized });
    }

    /// Notifies the listeners of the latency, of every parameter, or of the
    /// present preset after a preset loaded, so the host reads them again.
    fn restart(&self, restart: Restart) {
        if restart.latency {
            self.announce(kAudioUnitProperty_Latency);
        }
        if restart.values {
            parameter_changed(self.unit, kAUParameterListener_AnyParameter);
        }
        if restart.preset {
            self.announce(kAudioUnitProperty_PresentPreset);
        }
    }

    /// Notifies the host that the state changed, so its project counts as
    /// changed. While a gesture is open the announcement waits for its end,
    /// because Logic records none of a gesture's changes when the preset
    /// changes inside it.
    fn state_changed(&self) {
        if self.gestures.open.load(Ordering::Acquire) > 0 {
            self.gestures.state_waits.store(true, Ordering::Release);
        } else {
            self.announce_state();
        }
    }
}
