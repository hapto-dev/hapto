//! The MIDI protocols: the one that a host sets for its own MIDI, and the one
//! that the component reports from it.
//!
//! The component reports MIDI 2.0 to a host that sets MIDI 2.0 as its own
//! protocol, and MIDI 1.0 to every other host, which the engine upgrades.
//! AudioToolbox converts the MIDI that a host sends to the protocol that the
//! component reports, as `MusicDevice.h` says, so a MIDI 2.0 host's MIDI
//! arrives as it was sent.
//!
//! The component takes every value that a host sets, as AudioToolbox does,
//! because AudioToolbox on macOS 26.3 returns no error to the host for one
//! that the component refuses, and keeps the host's value as its own. A value
//! other than MIDI 1.0 or MIDI 2.0 counts as no protocol. While the instance
//! is uninitialized the component reports from the value last set, and
//! `Initialize` latches it until `Uninitialize`, because AudioToolbox reads
//! the component's protocol at each `Initialize`.

use std::sync::atomic::Ordering;

use super::data::InData;
use super::instance::Instance;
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
/// // A host that sets no protocol of its own gets MIDI 1.0, which Hapto
/// // upgrades.
/// assert_eq!(host.midi_protocol()?, MidiProtocol::Midi1);
/// host.set_host_protocol(MidiProtocol::Midi2)?;
/// assert_eq!(host.midi_protocol()?, MidiProtocol::Midi2);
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

    /// Returns the protocol for a host that set `id` as its own: MIDI 2.0
    /// for MIDI 2.0, and MIDI 1.0 for MIDI 1.0, no protocol or any other
    /// value.
    const fn for_host(id: i32) -> MidiProtocol {
        match MidiProtocol::of(id) {
            Some(MidiProtocol::Midi2) => MidiProtocol::Midi2,
            _ => MidiProtocol::Midi1,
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
    /// The host's protocol that applies now: the value latched at
    /// `Initialize` while the instance is initialized, and the value that the
    /// host set last while it isn't. It is 0 before the host sets one.
    fn host_protocol(&self) -> i32 {
        if self.is_initialized() {
            self.shared.latched_protocol.load(Ordering::Acquire)
        } else {
            self.shared.host_protocol.load(Ordering::Acquire)
        }
    }

    /// The protocol that the component reports, which AudioToolbox converts
    /// the host's MIDI to, and which the event lists that it sends are in.
    pub(super) fn midi_protocol(&self) -> MidiProtocol {
        MidiProtocol::for_host(self.host_protocol())
    }

    /// Stores the protocol that the host set for its own MIDI, which `data`
    /// holds, whatever its value, and returns what changed.
    pub(super) fn set_host_protocol(&self, data: InData) -> Result<ProtocolSet, i32> {
        let id = data.read::<i32>()?;
        let reported = self.midi_protocol();
        let before = self.shared.host_protocol.swap(id, Ordering::AcqRel);
        Ok(ProtocolSet {
            host: before != id,
            reported: self.midi_protocol() != reported,
        })
    }

    /// Latches the host's protocol for the instance's initialization. Called
    /// at `Initialize`, before the instance counts as initialized, so the
    /// latch is one value that the host set.
    pub(super) fn latch_protocol(&self) {
        let id = self.shared.host_protocol.load(Ordering::Acquire);
        self.shared.latched_protocol.store(id, Ordering::Release);
    }

    /// Returns whether the protocol that the component reports changes as
    /// the instance stops being initialized, because the host set another
    /// while it was.
    pub(super) fn unlatches_another(&self) -> bool {
        let latched = self.shared.latched_protocol.load(Ordering::Acquire);
        let set = self.shared.host_protocol.load(Ordering::Acquire);
        MidiProtocol::for_host(latched) != MidiProtocol::for_host(set)
    }
}
