//! A note's MIDI 2.0 attribute as VST 3.8 carries it, in an integer note
//! expression for the note's host id.
//!
//! The expression's type is 203000 plus the attribute type for a note-on, or
//! 204000 plus it for a note-off, and the low 16 bits of its value hold the
//! attribute's data. VST 3.8.1 reserves the types, but says neither which
//! event carries them nor how its value holds the data, so the component reads
//! them as a VST3 plugin that isn't public reads what Cubase 16 sends. A
//! note-on's attribute may also come as a note expression's value from 0 to
//! 1, which the component lists in 65,535 steps, and which it reads as the
//! data of the nearest step.
//!
//! The expression may come before or after its note's event in the same
//! block, so the component reads a block's attributes before its notes. Type
//! 203000 is a note-on without an attribute, which the component skips. Of the
//! others, the last one for a note's event wins. One that comes in another
//! block than its note's event is lost.

// A panic in audio-path code ends the host, so these lints reject indexing,
// unwrap, expect, panic and unchecked arithmetic. A provably safe site gives
// its reason in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use ::vst3::Steinberg::Vst::{Event, NoteExpressionTypeIDs_};
use ::vst3::Steinberg::int32;
use hapto_ump::{Attribute, scale};

use super::super::events::{EXPRESSION, INT_EXPRESSION};
use super::midi::NOTES;

/// How many attributes a block's notes can take, note-ons' and note-offs'
/// together, which is as many as the notes that the decoder keeps.
const ROOM: usize = NOTES;

/// Which of a note's events an attribute belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::vst3) enum Edge {
    /// The note-on.
    On,
    /// The note-off.
    Off,
}

impl Edge {
    /// Returns VST3's type for this event's attribute of type 0, where the
    /// event's types start.
    fn start(self) -> u32 {
        match self {
            Edge::On => NoteExpressionTypeIDs_::kMidi2NoteOnAttributeStart,
            Edge::Off => NoteExpressionTypeIDs_::kMidi2NoteOffAttributeStart,
        }
    }
}

/// Returns the event and the attribute that an integer note expression of
/// VST3's type `type_id` and `value` carries, or `None` for another type or
/// for attribute type 0.
pub(super) fn decode(type_id: u32, value: u64) -> Option<(Edge, Attribute)> {
    let (edge, kind) = [Edge::On, Edge::Off].into_iter().find_map(|edge| {
        let kind = u8::try_from(type_id.checked_sub(edge.start())?).ok()?;
        Some((edge, kind))
    })?;
    let data = (value & 0xFFFF) as u16;
    (kind != 0).then_some((edge, Attribute { kind, data }))
}

/// Returns the note-on attribute that a note expression's `value` from 0 to
/// 1 of VST3's type `type_id` carries, as the data of its nearest step of
/// 65,535, or `None` for another type or for attribute type 0. A note-off's
/// type isn't read this way, because the component lists none.
fn decode_value(type_id: u32, value: f64) -> Option<Attribute> {
    match decode(type_id, u64::from(scale::unit_to_16(value)))? {
        (Edge::On, attribute) => Some(attribute),
        (Edge::Off, _) => None,
    }
}

/// Returns VST3's type and the value of the integer note expression that
/// carries `attribute` on a note's `edge`, or `None` for no attribute.
pub(super) fn encode(edge: Edge, attribute: Attribute) -> Option<(u32, u64)> {
    (attribute.kind != 0).then(|| {
        let type_id = edge.start().saturating_add(u32::from(attribute.kind));
        (type_id, u64::from(attribute.data))
    })
}

/// The attributes that a block's integer note expressions give its notes,
/// each under its note's group, host id and event.
pub(super) struct Attributes {
    found: [((u8, int32, Edge), Attribute); ROOM],
    len: usize,
}

impl Attributes {
    /// Reads the attributes among a block's `events`, each with the group of
    /// its bus, and returns them with how many didn't fit.
    pub(super) fn read(events: impl Iterator<Item = (u8, Event)>) -> (Attributes, u32) {
        let mut attributes = Attributes {
            found: [((0, 0, Edge::On), Attribute::NONE); ROOM],
            len: 0,
        };
        let mut lost = 0_u32;
        for (group, event) in events {
            let found = match event.r#type {
                INT_EXPRESSION => {
                    // SAFETY: the type says which of the union's fields is
                    // set.
                    let expression = unsafe { event.__field0.noteExpressionIntValue };
                    decode(expression.typeId, expression.value)
                        .map(|found| (expression.noteId, found))
                }
                EXPRESSION => {
                    // SAFETY: as above.
                    let expression = unsafe { event.__field0.noteExpressionValue };
                    decode_value(expression.typeId, expression.value)
                        .map(|attribute| (expression.noteId, (Edge::On, attribute)))
                }
                _ => None,
            };
            let Some((id, (edge, attribute))) = found else {
                continue;
            };
            let key = (group, id, edge);
            if id >= 0 && !attributes.keep(key, attribute) {
                lost = lost.saturating_add(1);
            }
        }
        (attributes, lost)
    }

    /// Keeps `attribute` for `key`, the group, host id and event of a note,
    /// in place of an earlier one, or returns false if there is no room.
    fn keep(&mut self, key: (u8, int32, Edge), attribute: Attribute) -> bool {
        let len = self.len;
        if let Some(entry) = self
            .found
            .iter_mut()
            .take(len)
            .find(|(found, _)| *found == key)
        {
            entry.1 = attribute;
            return true;
        }
        let Some(entry) = self.found.get_mut(len) else {
            return false;
        };
        *entry = (key, attribute);
        self.len = len.saturating_add(1);
        true
    }

    /// Returns the attribute that the block gives the `edge` of the note with
    /// host id `id` on `group`, if any.
    pub(super) fn get(&self, group: u8, id: int32, edge: Edge) -> Option<Attribute> {
        self.found
            .iter()
            .take(self.len)
            .find(|(found, _)| *found == (group, id, edge))
            .map(|&(_, attribute)| attribute)
    }
}
