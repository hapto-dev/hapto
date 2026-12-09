//! Turns the host's events, and the controllers it sends through hidden
//! proxy parameters, into Universal MIDI Packets for the engine.
//!
//! Notes become MIDI 2.0, each packet with the host's `noteId` in its
//! [`Origin::Note`], so the decoder identifies notes by that id too. A note
//! expression gives only the id, so the component keeps each such note's
//! channel and key. Open: the component doesn't list VST3's note expression
//! types for a note's MIDI 2.0 controllers yet, so a host can send a note only
//! the six expressions that it lists.
//!
//! A note-on at velocity 0 ends the note on its key, as MIDI 1.0 reads one,
//! because a host may turn MIDI 1.0's release into VST3 that way. MIDI 2.0
//! reads it as a note, which would sound one that nobody played.
//!
//! VST3 sends a controller only as a parameter change, so the component lists
//! a hidden proxy for each channel and controller (16 by 130), in the id range
//! that no key's hash takes, and maps them through `IMidiMapping` and
//! `IMidiMapping2`. The host divides a proxy's MIDI 1.0 value by 127, or 16383
//! for the pitch bend. The component rounds it back, and the engine upgrades
//! it like any MIDI 1.0, so learn narrows it back exactly. A MIDI 2.0
//! assignable controller comes through a proxy of the pool, which carries only
//! the ones that learn listens to.
//!
//! A legacy controller event on the input list comes in as the MIDI 1.0 it
//! carries, which is how a host built on JUCE sends a program change. Open: a
//! host that sends a program change through a program parameter
//! (`kIsProgramChange`) reaches no plugin, since the component lists none.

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

use ::vst3::ComRef;
use ::vst3::Steinberg::Vst::{
    ControllerNumbers_, Event, IEventList, IEventListTrait, INoteExpressionControllerTrait,
    IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait,
    LegacyMIDICCOutEvent, NoteExpressionTypeIDs_, NoteExpressionTypeInfo,
    NoteExpressionTypeInfo_::NoteExpressionTypeFlags_, NoteExpressionValue,
    NoteExpressionValueEvent, NoteOnEvent, ParamID, ParameterInfo, ParameterInfo_::ParameterFlags_,
    String128, TChar, kRootUnitId,
};
use ::vst3::Steinberg::{
    int16, int32, kInternalError, kInvalidArgument, kResultFalse, kResultOk, tresult, uint32,
};
use hapto_midi::controller;
use hapto_params::RESERVED_HOST_IDS;
use hapto_ump::{Attribute, ChannelMessage, ChannelVoice, Midi1Message, Midi1Voice, Origin, scale};

use super::super::events::{
    DATA, EXPRESSION, LEGACY_CC_OUT, NOTE_OFF, NOTE_ON, POLY_PRESSURE, SYSEX, blank,
};
use super::Component;
use super::pool::{Pool, PoolProxy};
use crate::Plugin;
use crate::engine::{MidiIn, Rank, Role, sysex_data};
use crate::vst3::text::{copy_utf16, read_utf16};
use hapto_ump::controller::{NRPN_LSB, RPN_MSB};

/// The channels of the event bus, which the grid covers.
pub(super) const CHANNELS: u32 = 16;
/// Each channel's controllers as VST3 numbers them, MIDI 1.0's 128 then
/// channel pressure and the pitch bend.
const CONTROLLERS: u32 = ControllerNumbers_::kCountCtrlNumber as uint32;
// A proxy's id counts channels in this width, and a host saves a mapping by
// that id, so an SDK that counted more controllers would renumber channels 2
// to 16. The width is pinned instead.
const _: () = assert!(CONTROLLERS == 130);
/// VST3's number for channel pressure.
pub(super) const PRESSURE: u8 = ControllerNumbers_::kAfterTouch as u8;
/// VST3's number for the pitch bend.
pub(super) const BEND: u8 = ControllerNumbers_::kPitchBend as u8;
/// How many proxies the grid has.
pub(super) const GRID: u32 = CHANNELS * CONTROLLERS;
/// The first proxy's id, which starts the reserved range.
pub(super) const FIRST_PROXY: u32 = *RESERVED_HOST_IDS.start();
const _: () = assert!(FIRST_PROXY + (GRID - 1) <= *RESERVED_HOST_IDS.end());

/// VST3's number for a program change as a legacy controller event.
const PROGRAM: u8 = ControllerNumbers_::kCtrlProgramChange as u8;
/// VST3's number for poly pressure as a legacy controller event.
const POLY_PRESSURE_LEGACY: u8 = ControllerNumbers_::kCtrlPolyPressure as u8;

/// The system messages that VST3 carries as legacy controller events: each
/// one's status, and VST3's number for it.
pub(super) const SYSTEM: [(u8, u8); 8] = [
    (0xF1, ControllerNumbers_::kCtrlQuarterFrame as u8),
    (0xF2, ControllerNumbers_::kSystemSongPointer as u8),
    (0xF3, ControllerNumbers_::kSystemSongSelect as u8),
    (0xF6, ControllerNumbers_::kSystemTuneRequest as u8),
    (0xFA, ControllerNumbers_::kSystemMidiClockStart as u8),
    (0xFB, ControllerNumbers_::kSystemMidiClockContinue as u8),
    (0xFC, ControllerNumbers_::kSystemMidiClockStop as u8),
    (0xFE, ControllerNumbers_::kSystemActiveSensing as u8),
];

/// The velocity that the upgrade gives MIDI 1.0's note-on at velocity 0 as a
/// note-off: the centre.
const RELEASE_VELOCITY: u16 = 0x8000;

/// The most events read from one block's list, far more than a block has
/// room for, so a host that claims millions is read only this far.
const MOST_EVENTS: int32 = 1 << 16;

/// MIDI 2.0's registered per-note controller for a note's absolute pitch
/// (Pitch 7.25).
pub(super) const PER_NOTE_PITCH: u8 = ChannelMessage::PER_NOTE_PITCH;
/// MIDI 1.0's controller for vibrato depth (sound controller 8), which a
/// note's vibrato becomes.
const VIBRATO_DEPTH: u8 = 77;
/// How far VST3's tuning expression reaches either way, in semitones.
pub(super) const TUNING_REACH: f64 = 120.0;

/// The note expressions that the component offers, in the order it lists
/// them.
pub(super) const EXPRESSIONS: [Expression; 6] = [
    Expression {
        id: NoteExpressionTypeIDs_::kVolumeTypeID,
        title: "Volume",
        controller: controller::number::VOLUME,
        default: 0.25,
        flags: 0,
        curve: Curve::Volume,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kPanTypeID,
        title: "Pan",
        controller: controller::number::PAN,
        default: 0.5,
        flags: NoteExpressionTypeFlags_::kIsBipolar as int32,
        curve: Curve::Linear,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kTuningTypeID,
        title: "Tuning",
        controller: PER_NOTE_PITCH,
        default: 0.5,
        flags: NoteExpressionTypeFlags_::kIsBipolar as int32,
        curve: Curve::Tuning,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kVibratoTypeID,
        title: "Vibrato",
        controller: VIBRATO_DEPTH,
        default: 0.0,
        flags: 0,
        curve: Curve::Linear,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kExpressionTypeID,
        title: "Expression",
        controller: controller::number::EXPRESSION,
        default: 1.0,
        flags: 0,
        curve: Curve::Linear,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kBrightnessTypeID,
        title: "Brightness",
        controller: controller::number::BRIGHTNESS,
        default: 0.5,
        flags: 0,
        curve: Curve::Linear,
    },
];

/// A note expression the component offers.
pub(super) struct Expression {
    pub(super) id: u32,
    title: &'static str,
    /// The registered per-note controller it becomes, such as absolute pitch
    /// (3) for the tuning.
    pub(super) controller: u8,
    default: f64,
    flags: int32,
    curve: Curve,
}

/// How a note expression's value (0 to 1) maps to its controller's and
/// reads to a musician.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Curve {
    /// The tuning, as absolute pitch up to [`TUNING_REACH`] semitones either
    /// side of the note-on's.
    Tuning,
    /// The volume, on controller 7's curve.
    Volume,
    /// The value as it is.
    Linear,
}

impl Expression {
    /// Returns the expression whose VST3 type id is `id`.
    fn by_type(id: u32) -> Option<&'static Expression> {
        EXPRESSIONS.iter().find(|expression| expression.id == id)
    }

    /// Returns the expression for registered per-note controller `index`.
    pub(super) fn by_controller(index: u8) -> Option<&'static Expression> {
        EXPRESSIONS
            .iter()
            .find(|expression| expression.controller == index)
    }

    /// Returns the controller's 32 bits for VST3's `value` on `note`.
    fn bits(&self, value: f64, note: &Named) -> u32 {
        match self.curve {
            Curve::Tuning => {
                let tuned = f64::from(note.key) + f64::from(note.cents) / 100.0;
                scale::pitch_7_25(tuned + semitones_of_tuning(value))
            }
            Curve::Volume => bits(volume_of_expression(value)),
            Curve::Linear => bits(value),
        }
    }

    /// Returns VST3's value for 32 `bits` on a note at `key` whose note-on
    /// was tuned by `cents`.
    pub(super) fn value(&self, bits: u32, key: u8, cents: f32) -> f64 {
        match self.curve {
            Curve::Tuning => {
                let pitch = scale::semitones_7_25(bits);
                tuning_of_semitones(pitch - f64::from(key) - f64::from(cents) / 100.0)
            }
            Curve::Volume => expression_of_volume(scale::unit_of_32(bits)),
            Curve::Linear => scale::unit_of_32(bits),
        }
        .clamp(0.0, 1.0)
    }

    /// Returns the value as text, in semitones for the tuning and percent for
    /// the rest.
    fn text(&self, value: f64) -> String {
        match self.curve {
            Curve::Tuning => format!("{:+.2}", semitones_of_tuning(value)),
            Curve::Volume | Curve::Linear => format!("{:.0}%", value * 100.0),
        }
    }

    /// Parses `text` as [`text`](Self::text) writes it, clamped to 0 to 1, or
    /// returns `None` if it isn't a number.
    fn parse(&self, text: &str) -> Option<f64> {
        let number = text
            .trim()
            .trim_end_matches('%')
            .trim()
            .parse::<f64>()
            .ok()?;
        Some(
            match self.curve {
                Curve::Tuning => tuning_of_semitones(number),
                Curve::Volume | Curve::Linear => number / 100.0,
            }
            .clamp(0.0, 1.0),
        )
    }

    /// Returns its text's units.
    fn units(&self) -> &'static str {
        match self.curve {
            Curve::Tuning => "semitones",
            Curve::Volume | Curve::Linear => "",
        }
    }
}

/// Converts a tuning value (0 to 1) to semitones, up to [`TUNING_REACH`]
/// either way.
fn semitones_of_tuning(value: f64) -> f64 {
    TUNING_REACH * (value.clamp(0.0, 1.0) * 2.0 - 1.0)
}

/// Converts `semitones` to a tuning value, the inverse of
/// [`semitones_of_tuning`].
fn tuning_of_semitones(semitones: f64) -> f64 {
    (semitones / TUNING_REACH + 1.0) / 2.0
}

/// A proxy: a hidden parameter that carries a host's controller. The grid's
/// carry MIDI 1.0's controllers, and the pool's carry the MIDI 2.0 assignable
/// controllers that learn listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Proxy {
    /// One of the grid's.
    Grid(GridProxy),
    /// One of the pool's.
    Pool(PoolProxy),
}

impl Proxy {
    /// Returns the proxy `id` for plugin `P`, which has proxies only if it
    /// takes MIDI.
    pub(super) fn of<P: Plugin>(id: ParamID) -> Option<Proxy> {
        P::INFO.midi_input.then(|| Proxy::named(id)).flatten()
    }

    /// Returns the proxy `id`, if it is one.
    fn named(id: ParamID) -> Option<Proxy> {
        GridProxy::named(id)
            .map(Proxy::Grid)
            .or_else(|| PoolProxy::named(id).map(Proxy::Pool))
    }

    /// Returns the `index`th proxy, listed after the plugin's own parameters:
    /// the grid's, then the pool's.
    pub(super) fn at(index: usize) -> Option<Proxy> {
        let index = u32::try_from(index).ok()?;
        match index.checked_sub(GRID) {
            None => GridProxy::at(index).map(Proxy::Grid),
            Some(slot) => PoolProxy::at(slot).map(Proxy::Pool),
        }
    }

    /// Returns its parameter id.
    fn id(self) -> ParamID {
        match self {
            Proxy::Grid(grid) => grid.id(),
            Proxy::Pool(pool) => pool.id(),
        }
    }

    /// Returns its default, the centre for the pitch bend and 0 for the rest.
    pub(super) fn default(self) -> f64 {
        match self {
            Proxy::Grid(grid) if grid.controller == BEND => 0.5,
            Proxy::Grid(_) | Proxy::Pool(_) => 0.0,
        }
    }

    /// Returns its largest value: 16383 for the pitch bend and 127 for the
    /// rest of the grid, and 32 bits for the pool.
    fn most(self) -> u32 {
        match self {
            Proxy::Grid(grid) => grid.most(),
            Proxy::Pool(_) => u32::MAX,
        }
    }

    /// Returns `normalized` as text, the value it stands for, rounded as the
    /// engine rounds it.
    pub(super) fn text(self, normalized: f64) -> String {
        steps(normalized, self.most()).to_string()
    }

    /// Parses `text` as a value clamped to its range and returns it
    /// normalized, or `None` if it isn't a whole number.
    pub(super) fn parse(self, text: &str) -> Option<f64> {
        let most = self.most();
        let value = text.trim().parse::<i64>().ok()?;
        Some(value.clamp(0, i64::from(most)) as f64 / f64::from(most))
    }

    /// Fills `info` for it as hidden, so a host shows no proxy, and not
    /// automatable.
    pub(super) fn fill(self, info: &mut ParameterInfo) {
        let title = match self {
            Proxy::Grid(grid) => grid.title(),
            Proxy::Pool(pool) => pool.title(),
        };
        info.id = self.id();
        copy_utf16(&title, &mut info.title);
        copy_utf16(&title, &mut info.shortTitle);
        copy_utf16("", &mut info.units);
        info.stepCount = 0;
        info.defaultNormalizedValue = self.default();
        info.unitId = kRootUnitId;
        info.flags = ParameterFlags_::kIsHidden;
    }

    /// Returns whether its controller can end a sound, which only a grid
    /// proxy's can.
    fn may_end_a_sound(self) -> bool {
        match self {
            Proxy::Grid(grid) => grid.may_end_a_sound(),
            Proxy::Pool(_) => false,
        }
    }
}

/// A proxy of the grid, which carries a host's MIDI 1.0 controller on one
/// channel, as JUCE's wrapper maps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GridProxy {
    channel: u8,
    controller: u8,
}

impl GridProxy {
    /// Returns the grid proxy `id`, if it is one.
    fn named(id: ParamID) -> Option<GridProxy> {
        GridProxy::at(id.checked_sub(FIRST_PROXY)?)
    }

    /// Returns the `index`th grid proxy, or `None` past the grid.
    pub(super) fn at(index: u32) -> Option<GridProxy> {
        if index >= GRID {
            return None;
        }
        Some(GridProxy {
            channel: u8::try_from(index.checked_div(CONTROLLERS)?).ok()?,
            controller: u8::try_from(index.checked_rem(CONTROLLERS)?).ok()?,
        })
    }

    /// Returns the proxy for `controller` on `channel`, as VST3 numbers them.
    pub(super) fn mapped(channel: int16, controller: int16) -> Option<GridProxy> {
        let channel = u8::try_from(channel)
            .ok()
            .filter(|c| u32::from(*c) < CHANNELS)?;
        let controller = u8::try_from(controller)
            .ok()
            .filter(|c| u32::from(*c) < CONTROLLERS)?;
        Some(GridProxy {
            channel,
            controller,
        })
    }

    /// Returns its channel, 0 to 15.
    pub(super) fn channel(self) -> u8 {
        self.channel
    }

    /// Returns its controller, as VST3 numbers it.
    pub(super) fn controller(self) -> u8 {
        self.controller
    }

    /// Returns its parameter id.
    pub(super) fn id(self) -> ParamID {
        // `index` is below the grid's size, which fits the reserved range.
        let index = u32::from(self.channel)
            .saturating_mul(CONTROLLERS)
            .saturating_add(u32::from(self.controller));
        FIRST_PROXY.saturating_add(index)
    }

    /// Returns its title, which names its controller and its channel.
    fn title(self) -> String {
        let channel = u32::from(self.channel).saturating_add(1);
        match self.controller {
            PRESSURE => format!("Channel Pressure, channel {channel}"),
            BEND => format!("Pitch Bend, channel {channel}"),
            number => format!("Controller {number}, channel {channel}"),
        }
    }

    /// Returns its largest MIDI 1.0 value, 16383 for the pitch bend and 127
    /// for the rest.
    fn most(self) -> u32 {
        if self.controller == BEND { 0x3FFF } else { 127 }
    }

    /// Returns the MIDI 1.0 message for `value`, with the 7 bits (14 for the
    /// pitch bend) that the host divided.
    fn message(self, value: f64) -> Midi1Message {
        let steps = steps(value, self.most());
        match self.controller {
            PRESSURE => Midi1Message::ChannelPressure { value: steps as u8 },
            BEND => Midi1Message::PitchBend {
                value: steps as u16,
            },
            controller => Midi1Message::ControlChange {
                controller,
                value: steps as u8,
            },
        }
    }

    /// Returns whether its controller can end a sound, as a pedal (64, 66
    /// and 67) and the channel mode messages (120 to 127) can.
    fn may_end_a_sound(self) -> bool {
        use controller::number::{SOFT, SOSTENUTO, SUSTAIN};
        matches!(self.controller, SUSTAIN | SOSTENUTO | SOFT | 120..=127)
    }

    /// Returns what its controller is to a parameter number's data entry, as
    /// [`Role`] says.
    fn role(self) -> Role {
        match self.controller {
            NRPN_LSB..=RPN_MSB => Role::Address,
            // The high bytes of MIDI 1.0's 14-bit controllers, data entry's
            // (6) among them.
            0..=31 => Role::HighByte,
            _ => Role::Rest,
        }
    }
}

/// The notes that the host gave ids, with their channel, key and tuning, for
/// the note expressions that give only an id.
///
/// A note stays after its note-off, because a host may send its expressions
/// while it rings in its release. It holds as many as the decoder keeps:
///
/// - A note-on under an id that the table holds takes that note's place.
/// - A note-off whose id names no note that sounds on its key, a stale id or
///   none, ends every note that sounds there, as the decoder ends them.
/// - In a full table, a new note takes the place of the ended note whose
///   note-off is oldest, or of the oldest sounding note when none has ended.
///
/// The table that the out path keeps for the plugin's notes follows the same
/// rules, so a note that the plugin sent keeps its tuning for an expression
/// that it sends after the note-off.
pub(crate) struct Notes {
    entries: Vec<Entry>,
    /// How many note-offs the table has counted, which orders its ended
    /// notes.
    offs: u64,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    note: Named,
    /// The note-off's place in the table's count, or `None` while the note
    /// sounds.
    ended: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Named {
    pub(super) id: int32,
    pub(super) channel: u8,
    pub(super) key: u8,
    /// The note-on's tuning, in cents.
    pub(super) cents: f32,
}

impl Notes {
    /// Allocates its room.
    pub(crate) fn new() -> Self {
        Notes {
            entries: Vec::with_capacity(hapto_midi::NOTES),
            offs: 0,
        }
    }

    /// Removes every note, as at an activation.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.offs = 0;
    }

    pub(super) fn start(&mut self, note: Named) {
        self.entries.retain(|entry| entry.note.id != note.id);
        if self.entries.len() >= hapto_midi::NOTES {
            let ended = self
                .entries
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| entry.ended.map(|off| (off, index)))
                .min();
            // With no ended note, the first is the oldest sounding.
            let place = ended.map_or(0, |(_, index)| index);
            if place < self.entries.len() {
                self.entries.remove(place);
            }
        }
        // The table holds at most its room, so the push never allocates.
        self.entries.push(Entry { note, ended: None });
    }

    /// Marks the note under `id` that sounds on `channel` and `key` ended,
    /// or every note that sounds there when `id` names none of them, as
    /// [`Notes`] says, and keeps them for their release.
    pub(super) fn end(&mut self, id: int32, channel: u8, key: u8) {
        let off = self.offs;
        self.offs = self.offs.saturating_add(1);
        let sounds_on_key = |entry: &Entry| {
            entry.ended.is_none() && (entry.note.channel, entry.note.key) == (channel, key)
        };
        let named = self
            .entries
            .iter()
            .any(|entry| sounds_on_key(entry) && entry.note.id == id);
        for entry in &mut self.entries {
            if sounds_on_key(entry) && (!named || entry.note.id == id) {
                entry.ended = Some(off);
            }
        }
    }

    pub(super) fn find(&self, id: int32) -> Option<Named> {
        self.entries
            .iter()
            .find(|entry| entry.note.id == id)
            .map(|entry| entry.note)
    }
}

impl std::fmt::Debug for Notes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notes")
            .field("named", &self.entries.len())
            .finish_non_exhaustive()
    }
}

/// Pushes each proxy's points as its controller, a packet per point at its
/// offset, from at most `most` queues, ranked by its place in its queue at its
/// frame and its controller's [`GridProxy::role`], as [`Rank`] says. A grid
/// proxy's controller is MIDI 1.0, and a pool proxy's is the MIDI 2.0
/// assignable controller that `pool` binds it to.
///
/// Every read, even a failed one, uses up a packet of the block's room less
/// `keep` packets left for the event list, so a host whose reads fail is
/// read no further. When the room runs short:
///
/// - Each queue keeps a read for its last point, so a controller's last
///   value arrives, and the points before it are read while the rest lasts.
/// - A pedal's or a channel mode message's last point is read past that
///   room, into the part kept for what ends a sound, which takes it only if
///   it ends one.
/// - The points left unread are counted as dropped.
///
/// # Safety
///
/// `changes` and every queue it hands out are alive until this call
/// returns, as the SDK promises for the changes `process` receives.
pub(super) unsafe fn read_controllers(
    changes: ComRef<'_, IParameterChanges>,
    most: usize,
    keep: usize,
    pool: &Pool,
    midi: &mut MidiIn<'_>,
) {
    let mut reads = midi.room().saturating_sub(keep);
    // SAFETY: the caller's contract, for each call below.
    let claimed = usize::try_from(unsafe { changes.getParameterCount() }).unwrap_or(0);
    let queues = 0..claimed.min(most);
    // The queues still to read, each of which keeps a read for its last
    // point.
    let mut owed = queues
        .clone()
        // SAFETY: as above.
        .filter(|&index| unsafe { queue_at(changes, index) }.is_some())
        .count();
    for index in queues {
        // SAFETY: as above.
        let Some((queue, proxy, points)) = (unsafe { queue_at(changes, index) }) else {
            continue;
        };
        owed = owed.saturating_sub(1);
        let last = points.saturating_sub(1);
        let room = reads.saturating_sub(owed.saturating_add(1));
        let earlier = last.min(int32::try_from(room).unwrap_or(int32::MAX));
        reads = reads.saturating_sub(usize::try_from(earlier).unwrap_or(0));
        midi.add_dropped(u32::try_from(last.saturating_sub(earlier)).unwrap_or(u32::MAX));
        let mut place = None;
        for point in 0..earlier {
            // SAFETY: as above.
            unsafe { push_point(queue, point, proxy, &mut place, pool, midi) };
        }
        if let Some(left) = reads.checked_sub(1) {
            reads = left;
        } else if !(proxy.may_end_a_sound() && midi.has_room()) {
            midi.add_dropped(1);
            continue;
        }
        // SAFETY: as above.
        unsafe { push_point(queue, last, proxy, &mut place, pool, midi) };
    }
}

/// Returns the queue at `index` in `changes`, with its proxy and how many
/// points it claims, if it is a proxy's and claims one at least.
///
/// # Safety
///
/// As [`read_controllers`].
unsafe fn queue_at<'a>(
    changes: ComRef<'a, IParameterChanges>,
    index: usize,
) -> Option<(ComRef<'a, IParamValueQueue>, Proxy, int32)> {
    let index = int32::try_from(index).ok()?;
    // SAFETY: the caller's contract, for each call below.
    let queue = unsafe { ComRef::from_raw(changes.getParameterData(index)) }?;
    // SAFETY: as above.
    let proxy = Proxy::named(unsafe { queue.getParameterId() })?;
    // SAFETY: as above.
    let points = unsafe { queue.getPointCount() };
    (points > 0).then_some((queue, proxy, points))
}

/// Pushes `queue`'s `point` as `proxy`'s controller, ranked by its place
/// among the points before it at its frame, which `place` tracks as the
/// frame of the last point pushed and its place there. A point the host
/// cannot give is passed over, and so is one for a pool proxy that `pool`
/// freed after the host sent it.
///
/// # Safety
///
/// `queue` is alive until this call returns.
unsafe fn push_point(
    queue: ComRef<'_, IParamValueQueue>,
    point: int32,
    proxy: Proxy,
    place: &mut Option<(u32, u32)>,
    pool: &Pool,
    midi: &mut MidiIn<'_>,
) {
    let (mut offset, mut value) = (0, 0.0);
    // SAFETY: the caller's contract, and `offset` and `value` have room for
    // one point.
    if unsafe { queue.getPoint(point, &mut offset, &mut value) } != kResultOk {
        return;
    }
    let frame = u32::try_from(offset).unwrap_or(0);
    let at = match *place {
        Some((last, at)) if last == frame => at.saturating_add(1),
        _ => 0,
    };
    *place = Some((frame, at));
    let (event, role) = match proxy {
        Proxy::Grid(grid) => {
            let voice = Midi1Voice {
                group: 0,
                channel: grid.channel,
                message: grid.message(value),
            };
            (voice.event(frame), grid.role())
        }
        Proxy::Pool(slot) => {
            let Some(controller) = pool.controller(slot) else {
                return;
            };
            let voice = ChannelVoice {
                group: 0,
                channel: controller.channel,
                message: controller.message(bits(value)),
            };
            (voice.event(frame), Role::Rest)
        }
    };
    midi.push_ranked(event, Rank::Queued { place: at, role });
}

/// Rounds `value`, clamped to 0 to 1, to the nearest of `most` steps.
fn steps(value: f64, most: u32) -> u32 {
    (value.clamp(0.0, 1.0) * f64::from(most)).round() as u32
}

/// Returns how many events the host reports in `events`, capped at what
/// [`read_events`] reads.
///
/// # Safety
///
/// `events` is alive until this call returns.
pub(super) unsafe fn event_count(events: ComRef<'_, IEventList>) -> usize {
    // SAFETY: the caller's contract.
    let count = unsafe { events.getEventCount() }.clamp(0, MOST_EVENTS);
    usize::try_from(count).unwrap_or(0)
}

/// Pushes the host's notes, a note's pressure and expression, and SysEx on
/// the plugin's event bus as packets.
///
/// Chords, scales, text and the rest carry nothing a plugin reads. `notes` is
/// `None` while the main thread holds them, which no host causes during
/// processing, and a note expression then finds no note. Once the block has
/// no room, the events left are counted as dropped.
///
/// # Safety
///
/// `events` and each SysEx event's bytes are alive until this call returns,
/// as the SDK promises for the events that `process` receives.
pub(super) unsafe fn read_events(
    events: ComRef<'_, IEventList>,
    mut notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    // SAFETY: the caller's contract, for each call below.
    let count = unsafe { event_count(events) };
    for index in 0..count {
        if !midi.has_room() {
            midi.add_dropped(u32::try_from(count.saturating_sub(index)).unwrap_or(u32::MAX));
            break;
        }
        let after = count.saturating_sub(index).saturating_sub(1);
        let mut event = blank(0, 0);
        let Ok(index) = int32::try_from(index) else {
            break;
        };
        // SAFETY: as above, and `event` has room for one event.
        if unsafe { events.getEvent(index, &mut event) } != kResultOk || event.busIndex != 0 {
            continue;
        }
        // SAFETY: by the caller's contract, a SysEx event's bytes are alive
        // until this call returns.
        unsafe { read_event(&event, after, notes.as_deref_mut(), midi) };
    }
}

/// Reads one event, as [`read_events`] does, with `after` events still to
/// read.
///
/// # Safety
///
/// A SysEx event's bytes are null or valid for reading `size` bytes until
/// this call returns.
unsafe fn read_event(
    event: &Event,
    after: usize,
    notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    let offset = u32::try_from(event.sampleOffset).unwrap_or(0);
    match event.r#type {
        NOTE_ON => {
            // SAFETY: the type says which of the union's fields is set.
            let on = unsafe { event.__field0.noteOn };
            note_on(&on, offset, notes, midi);
        }
        NOTE_OFF => {
            // SAFETY: as above.
            let off = unsafe { event.__field0.noteOff };
            if let Some((channel, key)) = place(off.channel, off.pitch) {
                let velocity = sixteen(off.velocity);
                note_off(offset, (channel, key), velocity, off.noteId, notes, midi);
            }
        }
        POLY_PRESSURE => {
            // SAFETY: as above.
            let pressure = unsafe { event.__field0.polyPressure };
            let Some((channel, key)) = place(pressure.channel, pressure.pitch) else {
                return;
            };
            let message = ChannelMessage::PolyPressure {
                note: key,
                value: bits(f64::from(pressure.pressure)),
            };
            send(midi, offset, channel, pressure.noteId, message);
        }
        EXPRESSION => {
            // SAFETY: as above.
            let value = unsafe { event.__field0.noteExpressionValue };
            if let Some(notes) = notes {
                expression(&value, offset, notes, midi);
            }
        }
        DATA => {
            // SAFETY: as above.
            let data = unsafe { event.__field0.data };
            if data.r#type != SYSEX || data.bytes.is_null() {
                return;
            }
            // SAFETY: by this function's contract, `bytes` holds `size` bytes.
            let bytes = unsafe { std::slice::from_raw_parts(data.bytes, data.size as usize) };
            sysex(bytes, offset, after, midi);
        }
        LEGACY_CC_OUT => {
            // SAFETY: as above.
            let legacy = unsafe { event.__field0.midiCCOut };
            push_legacy(&legacy, offset, midi);
        }
        _ => {}
    }
}

/// Pushes a legacy controller event as the MIDI 1.0 message that it
/// carries, read as the out path writes one: a controller, channel pressure,
/// the pitch bend, a program change, poly pressure or a system message.
///
/// VST3 has no event of its own for a program change, so a host built on
/// JUCE sends one this way.
fn push_legacy(event: &LegacyMIDICCOutEvent, offset: u32, midi: &mut MidiIn<'_>) {
    let [value, value2] = [event.value, event.value2].map(|byte| byte.cast_unsigned() & 0x7F);
    if let Some(&(status, _)) = SYSTEM
        .iter()
        .find(|(_, number)| *number == event.controlNumber)
    {
        let [first, second] = system_data(status, [value, value2]);
        let word =
            0x1000_0000 | u32::from(status) << 16 | u32::from(first) << 8 | u32::from(second);
        midi.push(hapto_ump::Event::new(offset, [word, 0, 0, 0]));
        return;
    }
    let Some(channel) = u8::try_from(event.channel).ok().filter(|c| *c < 16) else {
        return;
    };
    let message = match event.controlNumber {
        controller @ 0..=127 => Midi1Message::ControlChange { controller, value },
        PRESSURE => Midi1Message::ChannelPressure { value },
        // VST3 takes the bend's low 7 bits first.
        BEND => Midi1Message::PitchBend {
            value: u16::from(value) | u16::from(value2) << 7,
        },
        PROGRAM => Midi1Message::ProgramChange { program: value },
        POLY_PRESSURE_LEGACY => Midi1Message::PolyPressure {
            note: value,
            value: value2,
        },
        _ => return,
    };
    let voice = Midi1Voice {
        group: 0,
        channel,
        message,
    };
    midi.push(voice.event(offset));
}

/// Returns the data bytes that a system message of `status` carries out of
/// `bytes`, masked to 7 bits, and 0 for any it does not: song position has
/// two, low bits first, a quarter frame and song select one, the rest none.
pub(super) fn system_data(status: u8, [first, second]: [u8; 2]) -> [u8; 2] {
    match status {
        0xF2 => [first & 0x7F, second & 0x7F],
        0xF1 | 0xF3 => [first & 0x7F, 0],
        _ => [0, 0],
    }
}

/// Pushes `message` on `channel` at `offset` under the host's note `id`,
/// where a negative `id` means none, as in VST3.
fn send(midi: &mut MidiIn<'_>, offset: u32, channel: u8, id: int32, message: ChannelMessage) {
    let voice = ChannelVoice {
        group: 0,
        channel,
        message,
    };
    let origin = u32::try_from(id).map_or(Origin::Midi2, |id| Origin::Note { id });
    midi.push(hapto_ump::Event {
        origin,
        ..voice.event(offset)
    });
}

/// Pushes a note-on with its tuning as its pitch attribute, and keeps the
/// note for its expressions.
fn note_on(on: &NoteOnEvent, offset: u32, notes: Option<&mut Notes>, midi: &mut MidiIn<'_>) {
    let Some((channel, key)) = place(on.channel, on.pitch) else {
        return;
    };
    let velocity = sixteen(on.velocity);
    // A host may turn MIDI 1.0's release into a note-on at velocity 0, which
    // MIDI 2.0 reads as a note that nobody played, so it ends the note on its
    // key as MIDI 1.0 reads it, with the velocity that the upgrade gives one.
    if velocity == 0 {
        note_off(
            offset,
            (channel, key),
            RELEASE_VELOCITY,
            on.noteId,
            notes,
            midi,
        );
        return;
    }
    let cents = if on.tuning.is_finite() {
        on.tuning
    } else {
        0.0
    };
    let attribute = if cents == 0.0 {
        Attribute::NONE
    } else {
        Attribute::pitch(f64::from(key) + f64::from(cents) / 100.0)
    };
    let message = ChannelMessage::NoteOn {
        note: key,
        velocity,
        attribute,
    };
    send(midi, offset, channel, on.noteId, message);
    if let Some(notes) = notes.filter(|_| on.noteId >= 0) {
        notes.start(Named {
            id: on.noteId,
            channel,
            key,
            cents,
        });
    }
}

/// Pushes a note-off for `place`, its channel and key, under the host's note
/// `id`, and marks the note ended in the table.
fn note_off(
    offset: u32,
    (channel, key): (u8, u8),
    velocity: u16,
    id: int32,
    notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    let message = ChannelMessage::NoteOff {
        note: key,
        velocity,
        attribute: Attribute::NONE,
    };
    send(midi, offset, channel, id, message);
    if let Some(notes) = notes {
        notes.end(id, channel, key);
    }
}

/// Pushes a note expression as its registered per-note controller, with the
/// tuning as absolute pitch from the key and the note-on's tuning.
///
/// An expression for a note without a host id is dropped.
fn expression(value: &NoteExpressionValueEvent, offset: u32, notes: &Notes, midi: &mut MidiIn<'_>) {
    let (Some(note), Some(expression)) =
        (notes.find(value.noteId), Expression::by_type(value.typeId))
    else {
        return;
    };
    let message = ChannelMessage::RegisteredPerNoteController {
        note: note.key,
        index: expression.controller,
        value: expression.bits(value.value, &note),
    };
    send(midi, offset, note.channel, value.noteId, message);
}

/// Pushes a SysEx message's bytes, with or without F0 and F7, as one 7-bit
/// SysEx message on the first group, because a format's SysEx event holds
/// one.
///
/// Each byte is masked to 7 bits. One too long, or one that would leave no
/// room for the `after` events still to read, is dropped whole and counted
/// once, before a packet is built, as [`MidiIn::admit_sysex`] says.
fn sysex(bytes: &[u8], offset: u32, after: usize, midi: &mut MidiIn<'_>) {
    midi.push_sysex(offset, sysex_data(bytes), after);
}

/// Returns a note's channel and key, if both are in range.
fn place(channel: int16, pitch: int16) -> Option<(u8, u8)> {
    let channel = u8::try_from(channel).ok().filter(|channel| *channel < 16)?;
    let key = u8::try_from(pitch).ok().filter(|key| *key < 128)?;
    Some((channel, key))
}

/// Converts a value from 0 to 1, clamped, to 16 bits.
fn sixteen(value: f32) -> u16 {
    scale::unit_to_16(f64::from(value))
}

/// Converts a volume note expression's value to its per-note volume.
///
/// VST3's gain is four times its value, so 0 dB is at 0.25. The volume
/// follows controller 7's curve, whose gain is the value squared, so 0 dB
/// becomes 1 and −12 dB about controller 7's 64. VST3's boost above 0 dB is
/// clamped to 1.
pub(super) fn volume_of_expression(value: f64) -> f64 {
    (4.0 * value.clamp(0.0, 1.0)).sqrt().min(1.0)
}

/// Converts a per-note volume to a volume expression's value, the inverse of
/// [`volume_of_expression`].
pub(super) fn expression_of_volume(volume: f64) -> f64 {
    volume.clamp(0.0, 1.0).powi(2) / 4.0
}

/// Converts a value from 0 to 1, clamped, to 32 bits.
fn bits(value: f64) -> u32 {
    scale::unit_to_32(value)
}

/// Returns whether the component offers note expressions on `bus` and
/// `channel`, as it does on the event bus's 16 channels for a plugin that
/// takes MIDI.
fn offers_expressions<P: Plugin>(bus: int32, channel: int16) -> bool {
    P::INFO.midi_input && bus == 0 && u32::try_from(channel).is_ok_and(|channel| channel < CHANNELS)
}

/// The note expressions that a host may send on every channel of the event
/// bus. Each reaches the plugin as a registered per-note controller, and a
/// plugin that takes no MIDI has none.
impl<P: Plugin> INoteExpressionControllerTrait for Component<P> {
    unsafe fn getNoteExpressionCount(&self, bus: int32, channel: int16) -> int32 {
        if offers_expressions::<P>(bus, channel) {
            EXPRESSIONS.len() as int32
        } else {
            0
        }
    }

    unsafe fn getNoteExpressionInfo(
        &self,
        bus: int32,
        channel: int16,
        index: int32,
        info: *mut NoteExpressionTypeInfo,
    ) -> tresult {
        self.guard(kInternalError, || {
            let expression = usize::try_from(index)
                .ok()
                .filter(|_| offers_expressions::<P>(bus, channel))
                .and_then(|index| EXPRESSIONS.get(index));
            // SAFETY: by the SDK's contract, `info` is null or valid for
            // writing one `NoteExpressionTypeInfo` until this call returns.
            let (Some(expression), Some(info)) = (expression, unsafe { info.as_mut() }) else {
                return kInvalidArgument;
            };
            info.typeId = expression.id;
            copy_utf16(expression.title, &mut info.title);
            copy_utf16(expression.title, &mut info.shortTitle);
            copy_utf16(expression.units(), &mut info.units);
            info.unitId = kRootUnitId;
            info.valueDesc.defaultValue = expression.default;
            info.valueDesc.minimum = 0.0;
            info.valueDesc.maximum = 1.0;
            info.valueDesc.stepCount = 0;
            info.associatedParameterId = 0;
            info.flags = expression.flags;
            kResultOk
        })
    }

    unsafe fn getNoteExpressionStringByValue(
        &self,
        bus: int32,
        channel: int16,
        id: u32,
        value: NoteExpressionValue,
        string: *mut String128,
    ) -> tresult {
        self.guard(kInternalError, || {
            let expression =
                Expression::by_type(id).filter(|_| offers_expressions::<P>(bus, channel));
            // SAFETY: by the SDK's contract, `string` is null or valid for
            // writing one `String128` until this call returns.
            let (Some(expression), Some(string)) = (expression, unsafe { string.as_mut() }) else {
                return kInvalidArgument;
            };
            copy_utf16(&expression.text(value), string);
            kResultOk
        })
    }

    unsafe fn getNoteExpressionValueByString(
        &self,
        bus: int32,
        channel: int16,
        id: u32,
        string: *const TChar,
        value: *mut NoteExpressionValue,
    ) -> tresult {
        self.guard(kInternalError, || {
            let expression =
                Expression::by_type(id).filter(|_| offers_expressions::<P>(bus, channel));
            // SAFETY: by the SDK's contract, `value` is null or valid for
            // writing one value until this call returns.
            let (Some(expression), Some(value)) = (expression, unsafe { value.as_mut() }) else {
                return kInvalidArgument;
            };
            // SAFETY: by the SDK's contract, `string` is null or a
            // NUL-terminated string of at most a `String128`, readable until
            // this call returns, as `read_utf16` requires.
            let Some(text) = (unsafe { read_utf16(string, 128) }) else {
                return kInvalidArgument;
            };
            match expression.parse(&text) {
                Some(parsed) => {
                    *value = parsed;
                    kResultOk
                }
                None => kResultFalse,
            }
        })
    }
}
