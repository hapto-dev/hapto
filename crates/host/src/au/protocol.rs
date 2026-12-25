//! The MIDI protocols: the one that a host sets for its own MIDI, and the one
//! that the component reports from it.
//!
//! AudioToolbox converts the MIDI that a host sends to the protocol that the
//! component reports, as `MusicDevice.h` says. While the instance is
//! initialized, the component reports MIDI 2.0 to a host that set MIDI 2.0 as
//! its own protocol, so that host's MIDI arrives as it was sent. It reports
//! MIDI 1.0 to every other host, and the engine upgrades that host's MIDI.
//!
//! While the instance is uninitialized, the component also reports MIDI 2.0 to
//! a host that has set no protocol. AudioToolbox on macOS 26.3 reads the
//! protocol of a component that it opens out of process before the host can set
//! its own, and converts the host's MIDI to that one first. If it reads MIDI
//! 1.0 there, a MIDI 2.0 host such as Logic Pro loses all but 7 bits of each
//! velocity, whatever the component reports later. If it reads MIDI 2.0, it
//! converts a MIDI 1.0 host's MIDI to MIDI 2.0 and back, which keeps its
//! values.
//!
//! The component takes every value that a host sets, as AudioToolbox does,
//! because AudioToolbox on macOS 26.3 returns no error to the host for one
//! that the component refuses, and keeps the host's value as its own. A value
//! other than MIDI 1.0 or MIDI 2.0 counts as no protocol. `Initialize` latches
//! the value last set until `Uninitialize`, because AudioToolbox reads the
//! component's protocol at each `Initialize`.

use std::sync::atomic::Ordering;

use super::data::InData;
use super::instance::Instance;
use super::takes_midi;
use crate::Plugin;

/// A MIDI protocol, as CoreMIDI's `MIDIProtocolID` numbers it: the one that
/// a host sets for its own MIDI, and the one that the component reports.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/synth.rs")]
/// use hapto_host::au::{MidiProtocol, TestHost};
///
/// let host = TestHost::<Synth>::new();
/// // The component reports MIDI 2.0 until it is initialized.
/// assert_eq!(host.midi_protocol()?, MidiProtocol::Midi2);
/// // From `Initialize` on, a host that set no protocol of its own gets MIDI
/// // 1.0, which Hapto upgrades.
/// host.initialize()?;
/// assert_eq!(host.midi_protocol()?, MidiProtocol::Midi1);
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, feature = "test-host")),
    expect(unreachable_pub, reason = "only the test host's API names it")
)]
pub enum MidiProtocol {
    /// MIDI 1.0, `kMIDIProtocol_1_0`.
    Midi1,
    /// MIDI 2.0, `kMIDIProtocol_2_0`.
    Midi2,
}

impl MidiProtocol {
    /// Returns CoreMIDI's number for the protocol.
    pub(crate) const fn id(self) -> i32 {
        match self {
            MidiProtocol::Midi1 => 1,
            MidiProtocol::Midi2 => 2,
        }
    }

    /// Returns the protocol that CoreMIDI numbers `id`, if there is one.
    pub(crate) const fn of(id: i32) -> Option<MidiProtocol> {
        match id {
            1 => Some(MidiProtocol::Midi1),
            2 => Some(MidiProtocol::Midi2),
            _ => None,
        }
    }

    /// Returns the protocol that an initialized instance reports to a host
    /// that set `id` as its own: MIDI 2.0 for MIDI 2.0, and MIDI 1.0 for MIDI
    /// 1.0, no protocol or any other value.
    const fn for_host(id: i32) -> MidiProtocol {
        match MidiProtocol::of(id) {
            Some(MidiProtocol::Midi2) => MidiProtocol::Midi2,
            _ => MidiProtocol::Midi1,
        }
    }

    /// Returns the protocol that an uninitialized instance reports to a host
    /// that set `id` as its own: MIDI 1.0 for MIDI 1.0, and MIDI 2.0 for MIDI
    /// 2.0, no protocol or any other value.
    const fn offered_to(id: i32) -> MidiProtocol {
        match MidiProtocol::of(id) {
            Some(MidiProtocol::Midi1) => MidiProtocol::Midi1,
            _ => MidiProtocol::Midi2,
        }
    }
}

/// What a host's set of its protocol changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProtocolSet {
    /// Whether the value that the host set changed.
    pub(super) host: bool,
    /// Whether the protocol that the component reports changed.
    pub(super) reported: bool,
}

impl<P: Plugin> Instance<P> {
    /// Returns the protocol that the component reports, which AudioToolbox
    /// reads at `Initialize` and converts the host's MIDI to.
    pub(super) fn midi_protocol(&self) -> MidiProtocol {
        if self.is_initialized() {
            self.latched_protocol()
        } else {
            MidiProtocol::offered_to(self.shared.host_protocol.load(Ordering::Acquire))
        }
    }

    /// Returns the protocol that `Initialize` latched, which a render sends
    /// its event lists in.
    ///
    /// [`midi_protocol`](Self::midi_protocol) can return another during a
    /// render, because `Uninitialize` marks the instance as uninitialized
    /// before it waits for a render under way.
    pub(super) fn latched_protocol(&self) -> MidiProtocol {
        MidiProtocol::for_host(self.shared.latched_protocol.load(Ordering::Acquire))
    }

    /// Stores the protocol that the host set for its own MIDI, which `data`
    /// holds, whatever its value, and returns what changed.
    pub(super) fn set_host_protocol(&self, data: InData) -> Result<ProtocolSet, i32> {
        let id = data.read::<i32>()?;
        let mut before = id;
        let reported = self.changes_protocol(|| {
            before = self.shared.host_protocol.swap(id, Ordering::AcqRel);
        });
        Ok(ProtocolSet {
            host: before != id,
            reported,
        })
    }

    /// Marks the instance as initialized, with the host's protocol latched,
    /// and returns whether the protocol that the component reports changed.
    pub(super) fn mark_initialized(&self) -> bool {
        self.changes_protocol(|| {
            let id = self.shared.host_protocol.load(Ordering::Acquire);
            // Latched first, because a render reads the latch once it finds
            // the instance initialized.
            self.shared.latched_protocol.store(id, Ordering::Release);
            self.shared.initialized.store(true, Ordering::Release);
        })
    }

    /// Marks the instance as uninitialized, and returns whether the protocol
    /// that the component reports changed. Returns `None` if the instance
    /// wasn't initialized.
    pub(super) fn mark_uninitialized(&self) -> Option<bool> {
        let mut was_initialized = false;
        let reported = self.changes_protocol(|| {
            was_initialized = self.shared.initialized.swap(false, Ordering::AcqRel);
        });
        was_initialized.then_some(reported)
    }

    /// Runs `change`, and returns whether the protocol that the component
    /// reports changed with it.
    ///
    /// The state is locked meanwhile, so that a set on one thread and an
    /// `Initialize` on another each see the other's change or come before it.
    /// The caller notifies the listeners after this returns, because a
    /// listener may read the protocol back.
    fn changes_protocol(&self, change: impl FnOnce()) -> bool {
        let _state = self.state();
        let before = self.midi_protocol();
        change();
        takes_midi::<P>() && self.midi_protocol() != before
    }
}
