//! Turns the host's events, and the controllers it sends through hidden
//! proxy parameters, into Universal MIDI Packets for the engine.
//!
//! The event buses carry the plugin's groups in order, so the first bus
//! carries the first group. Notes become MIDI 2.0, each packet with the
//! host's `noteId` in its
//! [`Origin::Note`], so the decoder identifies notes by that id too. A note
//! expression gives only its bus and the id, so the component keeps each
//! such note's group, channel and key, and the expression module says which
//! per-note controller each type becomes.
//!
//! A note-on and a note-off take the MIDI 2.0 attributes that the attribute
//! module reads from the block's integer note expressions. An integer note
//! expression of a per-note controller's type becomes that controller, at the
//! 32 bits that it holds.
//!
//! A note-on at velocity 0 ends the note on its key, as MIDI 1.0 reads one,
//! because a host may turn MIDI 1.0's release into VST3 that way. MIDI 2.0
//! reads it as a note, which would sound one that nobody played.
//!
//! VST3 sends a controller only as a parameter change, so the component lists
//! a hidden proxy for each channel and controller of each group (16 by 130
//! for each), in the id range that no key's hash takes, and maps them
//! through `IMidiMapping` and `IMidiMapping2`. The host divides a proxy's
//! MIDI 1.0 value by 127, or 16383 for the pitch bend. The component rounds
//! it back, and the engine upgrades it like any MIDI 1.0, so learn narrows it
//! back exactly. A MIDI 2.0 assignable controller comes through a proxy of
//! the pool, which carries only the ones that learn listens to, each on its
//! own group.
//!
//! A legacy controller event on the input list comes in as the MIDI 1.0 it
//! carries, which is how a host built on JUCE sends a program change. A host
//! that routes Program Change through the program list sets the program
//! parameter instead, which `program.rs` handles.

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
    ControllerNumbers_, Event, IEventList, IEventListTrait, IParamValueQueue,
    IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, LegacyMIDICCOutEvent,
    NoteExpressionIntValueEvent, NoteExpressionValueEvent, NoteOnEvent, ParamID, ParameterInfo,
    ParameterInfo_::ParameterFlags_, kRootUnitId,
};
use ::vst3::Steinberg::{int16, int32, kResultOk, uint32};
use hapto_midi::{Channel, Group, controller};
use hapto_params::RESERVED_HOST_IDS;
use hapto_ump::{Attribute, ChannelMessage, ChannelVoice, Midi1Message, Midi1Voice, Origin, scale};

use super::super::events::{
    DATA, EXPRESSION, INT_EXPRESSION, LEGACY_CC_OUT, NOTE_OFF, NOTE_ON, POLY_PRESSURE, SYSEX, blank,
};
use super::Buses;
use super::attribute::{Attributes, Edge};
use super::expression::Expression;
use super::pool::{POOL, Pool, PoolProxy};
use crate::Plugin;
use crate::engine::{MidiIn, Rank, Role, sysex_data};
use crate::info::NoteController;
use crate::vst3::text::copy_utf16;
use hapto_ump::controller::{NRPN_LSB, RPN_MSB};

/// The channels of each group, which its grid covers.
pub(super) const CHANNELS: u32 = 16;
/// Each channel's controllers as VST3 numbers them, MIDI 1.0's 128 then
/// channel pressure and the pitch bend.
pub(in crate::vst3) const CONTROLLERS: u32 = ControllerNumbers_::kCountCtrlNumber as uint32;
// A proxy's id counts channels in this width, and a host saves a mapping by
// that id, so an SDK that counted more controllers would renumber channels 2
// to 16. The width is pinned instead.
const _: () = assert!(CONTROLLERS == 130);
/// VST3's number for channel pressure.
pub(in crate::vst3) const PRESSURE: u8 = ControllerNumbers_::kAfterTouch as u8;
/// VST3's number for the pitch bend.
pub(in crate::vst3) const BEND: u8 = ControllerNumbers_::kPitchBend as u8;
/// How many proxies the grid has.
pub(super) const GRID: u32 = CHANNELS * CONTROLLERS;
/// The first proxy's id, which starts the reserved range.
pub(super) const FIRST_PROXY: u32 = *RESERVED_HOST_IDS.start();
const _: () = assert!(FIRST_PROXY + (GRID - 1) <= *RESERVED_HOST_IDS.end());
/// The first id of the grids of groups 2 to 16, which follow the pool, so
/// the first group's grid and the pool keep the ids that a host saved.
const LATER_GRIDS: u32 = FIRST_PROXY + GRID + POOL;
/// The last proxy's id, of the sixteenth group's grid.
pub(super) const LAST_PROXY: u32 = LATER_GRIDS + (15 * GRID - 1);
const _: () = assert!(LAST_PROXY <= *RESERVED_HOST_IDS.end());
// The later groups' grids follow the pool, and a host saves a mapping by
// its id, so a larger pool would renumber them. Its size is pinned instead.
const _: () = assert!(POOL == 128);

/// Returns how many proxies the component lists after plugin `P`'s own
/// parameters. A plugin that takes MIDI has the first group's grid, the
/// pool, and then a grid for each other group that it takes. One that
/// doesn't take MIDI has none.
pub(super) const fn proxies<P: Plugin>() -> u32 {
    if P::INFO.midi_input {
        GRID.saturating_mul(P::INFO.midi_groups as u32)
            .saturating_add(POOL)
    } else {
        0
    }
}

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
    /// takes MIDI, and a grid for each group that it takes.
    pub(super) fn of<P: Plugin>(id: ParamID) -> Option<Proxy> {
        P::INFO
            .midi_input
            .then(|| Proxy::named(id))
            .flatten()
            .filter(|proxy| proxy.within(P::INFO.midi_groups))
    }

    /// Returns whether it is the pool's, or a grid's on one of the first
    /// `groups` groups.
    fn within(self, groups: u8) -> bool {
        match self {
            Proxy::Grid(grid) => grid.group < groups,
            Proxy::Pool(_) => true,
        }
    }

    /// Returns the proxy `id`, if it is one.
    fn named(id: ParamID) -> Option<Proxy> {
        GridProxy::named(id)
            .map(Proxy::Grid)
            .or_else(|| PoolProxy::named(id).map(Proxy::Pool))
    }

    /// Returns the `index`th proxy that plugin `P` lists after its own
    /// parameters. The proxies are listed in the order of their ids, so it
    /// is the one whose id is `index` past the first proxy's.
    pub(super) fn at<P: Plugin>(index: usize) -> Option<Proxy> {
        let index = u32::try_from(index).ok()?;
        Proxy::of::<P>(FIRST_PROXY.checked_add(index)?)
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

/// A proxy of a group's grid, which carries a host's MIDI 1.0 controller
/// on one channel of that group's event bus, as JUCE's wrapper maps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GridProxy {
    group: u8,
    channel: u8,
    controller: u8,
}

impl GridProxy {
    /// Returns the grid proxy `id`, of any of the 16 groups, if it is one.
    fn named(id: ParamID) -> Option<GridProxy> {
        let index = id.checked_sub(FIRST_PROXY)?;
        if index < GRID {
            return GridProxy::at(0, index);
        }
        let later = id.checked_sub(LATER_GRIDS)?;
        let group = u8::try_from(later.checked_div(GRID)?.checked_add(1)?).ok()?;
        GridProxy::at(group, later.checked_rem(GRID)?)
    }

    /// Returns the `index`th proxy of `group`'s grid, or `None` past the
    /// grid or the 16 groups.
    pub(super) fn at(group: u8, index: u32) -> Option<GridProxy> {
        if group >= 16 || index >= GRID {
            return None;
        }
        Some(GridProxy {
            group,
            channel: u8::try_from(index.checked_div(CONTROLLERS)?).ok()?,
            controller: u8::try_from(index.checked_rem(CONTROLLERS)?).ok()?,
        })
    }

    /// Returns the proxy for `controller`, as VST3 numbers it, on `channel`
    /// of `group`.
    pub(super) fn mapped(group: Group, channel: Channel, controller: int16) -> Option<GridProxy> {
        let controller = u8::try_from(controller)
            .ok()
            .filter(|c| u32::from(*c) < CONTROLLERS)?;
        Some(GridProxy {
            group: group.wire(),
            channel: channel.wire(),
            controller,
        })
    }

    /// Returns its group, 0 to 15.
    pub(super) fn group(self) -> u8 {
        self.group
    }

    /// Returns its channel, 0 to 15.
    pub(super) fn channel(self) -> u8 {
        self.channel
    }

    /// Returns its controller, as VST3 numbers it.
    pub(super) fn controller(self) -> u8 {
        self.controller
    }

    /// Returns its parameter id. The first group's grid starts the reserved
    /// range, and the later groups' grids follow the pool.
    pub(super) fn id(self) -> ParamID {
        // `index` is below the grid's size, which fits the reserved range.
        let index = u32::from(self.channel)
            .saturating_mul(CONTROLLERS)
            .saturating_add(u32::from(self.controller));
        match self.group.checked_sub(1) {
            None => FIRST_PROXY.saturating_add(index),
            Some(later) => LATER_GRIDS
                .saturating_add(GRID.saturating_mul(u32::from(later)))
                .saturating_add(index),
        }
    }

    /// Returns its title, which names its controller and its channel, and
    /// its group past the first.
    ///
    /// Each starts with "MIDI CC ", as JUCE's do. Ardour leaves such a
    /// parameter out of its list. It sends the plugin back the value of every
    /// other one after a preset, and a proxy keeps no value to send.
    fn title(self) -> String {
        let channel = Channel::from_wire(self.channel);
        let place = match self.group {
            0 => format!("channel {channel}"),
            group => format!("group {}, channel {channel}", Group::from_wire(group)),
        };
        let name = match self.controller {
            PRESSURE => " (Channel Pressure)",
            BEND => " (Pitch Bend)",
            _ => "",
        };
        format!("MIDI CC {}, {place}{name}", self.controller)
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

    /// Returns the rank of its point at `value`, which has `place` points of
    /// its queue before it at its frame, the null number's aside, as [`Rank`]
    /// says.
    fn rank(self, value: f64, place: u32) -> Rank {
        use controller::number::RESET_ALL_CONTROLLERS;
        let role = match self.controller {
            RESET_ALL_CONTROLLERS => return Rank::Reset,
            // Either byte tells the null number, because no number that the
            // MIDI Association has assigned has a 127.
            100..=RPN_MSB if steps(value, 127) == 127 => return Rank::Null,
            NRPN_LSB..=RPN_MSB => Role::Address,
            // The high bytes of MIDI 1.0's 14-bit controllers, data entry's
            // (6) among them.
            0..=31 => Role::HighByte,
            _ => Role::Rest,
        };
        Rank::Queued { place, role }
    }
}

/// The most notes that [`Notes`] holds. Fewer under Miri, which takes minutes
/// to fill it, because each note is compared with every other.
pub(in crate::vst3) const NOTES: usize = if cfg!(miri) { 32 } else { hapto_midi::NOTES };

/// The notes that the host gave ids, with their place and tuning, for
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

/// A note under the host's id.
#[derive(Debug, Clone, Copy)]
pub(super) struct Named {
    pub(super) id: int32,
    pub(super) place: Place,
    /// The note-on's tuning, in cents.
    pub(super) cents: f32,
}

/// Where a note sounds: its group, its channel and its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) group: u8,
    pub(super) channel: u8,
    pub(super) key: u8,
}

impl Place {
    /// Returns the place on `group` of a VST3 event's `channel` and
    /// `pitch`, if both are in range.
    fn of(group: u8, channel: int16, pitch: int16) -> Option<Place> {
        let channel = u8::try_from(channel).ok().filter(|channel| *channel < 16)?;
        let key = u8::try_from(pitch).ok().filter(|key| *key < 128)?;
        Some(Place {
            group,
            channel,
            key,
        })
    }
}

impl Notes {
    /// Allocates its room.
    pub(crate) fn new() -> Self {
        Notes {
            entries: Vec::with_capacity(NOTES),
            offs: 0,
        }
    }

    /// Removes every note, as at an activation.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.offs = 0;
    }

    pub(super) fn start(&mut self, note: Named) {
        self.entries
            .retain(|entry| (entry.note.place.group, entry.note.id) != (note.place.group, note.id));
        if self.entries.len() >= NOTES {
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

    /// Marks the note under `id` that sounds at `place` ended, or every note
    /// that sounds there when `id` names none of them, as [`Notes`] says, and
    /// keeps them for their release.
    pub(super) fn end(&mut self, place: Place, id: int32) {
        let off = self.offs;
        self.offs = self.offs.saturating_add(1);
        let sounds_on_key = |entry: &Entry| entry.ended.is_none() && entry.note.place == place;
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

    pub(super) fn find(&self, group: u8, id: int32) -> Option<Named> {
        self.entries
            .iter()
            .find(|entry| (entry.note.place.group, entry.note.id) == (group, id))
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
/// frame and its controller, as [`Rank`] says. A null number that another point
/// of its queue follows is left out. A grid proxy's controller is MIDI 1.0, and
/// a pool proxy's is the MIDI 2.0 assignable controller that `pool` binds it
/// to.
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
    groups: u8,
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
        .filter(|&index| unsafe { queue_at(changes, index, groups) }.is_some())
        .count();
    for index in queues {
        // SAFETY: as above.
        let Some((queue, proxy, points)) = (unsafe { queue_at(changes, index, groups) }) else {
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
            let read = unsafe { read_point(queue, point, proxy, &mut place, pool) };
            // A null number goes after every other point at its frame, so here
            // it would close the number that its queue's next point selects.
            if let Some((event, rank)) = read.filter(|&(_, rank)| rank != Rank::Null) {
                midi.push_ranked(event, rank);
            }
        }
        if let Some(left) = reads.checked_sub(1) {
            reads = left;
        } else if !(proxy.may_end_a_sound() && midi.has_room()) {
            midi.add_dropped(1);
            continue;
        }
        // SAFETY: as above.
        let read = unsafe { read_point(queue, last, proxy, &mut place, pool) };
        if let Some((event, rank)) = read {
            midi.push_ranked(event, rank);
        }
    }
}

/// Returns the queue at `index` in `changes`, with its proxy and how many
/// points it claims, if it is a proxy's, of the pool or of one of the first
/// `groups` groups, and claims one point at least.
///
/// # Safety
///
/// As [`read_controllers`].
unsafe fn queue_at<'a>(
    changes: ComRef<'a, IParameterChanges>,
    index: usize,
    groups: u8,
) -> Option<(ComRef<'a, IParamValueQueue>, Proxy, int32)> {
    let index = int32::try_from(index).ok()?;
    // SAFETY: the caller's contract, for each call below.
    let queue = unsafe { ComRef::from_raw(changes.getParameterData(index)) }?;
    // SAFETY: as above.
    let proxy =
        Proxy::named(unsafe { queue.getParameterId() }).filter(|proxy| proxy.within(groups))?;
    // SAFETY: as above.
    let points = unsafe { queue.getPointCount() };
    (points > 0).then_some((queue, proxy, points))
}

/// Returns `queue`'s `point` as `proxy`'s controller, ranked by its place among
/// the points before it at its frame, the null number's aside. `place` tracks
/// that as the frame of the last such point and its place there. Returns
/// `None` for a point that the host cannot give, and for one of a pool proxy
/// that `pool` freed after the host sent it.
///
/// # Safety
///
/// `queue` is alive until this call returns.
unsafe fn read_point(
    queue: ComRef<'_, IParamValueQueue>,
    point: int32,
    proxy: Proxy,
    place: &mut Option<(u32, u32)>,
    pool: &Pool,
) -> Option<(hapto_ump::Event, Rank)> {
    let (mut offset, mut value) = (0, 0.0);
    // SAFETY: the caller's contract, and `offset` and `value` have room for
    // one point.
    if unsafe { queue.getPoint(point, &mut offset, &mut value) } != kResultOk {
        return None;
    }
    let frame = u32::try_from(offset).unwrap_or(0);
    let at = match *place {
        Some((last, at)) if last == frame => at.saturating_add(1),
        _ => 0,
    };
    let (event, rank) = match proxy {
        Proxy::Grid(grid) => {
            let voice = Midi1Voice {
                group: grid.group,
                channel: grid.channel,
                message: grid.message(value),
            };
            (voice.event(frame), grid.rank(value, at))
        }
        Proxy::Pool(slot) => {
            let controller = pool.controller(slot)?;
            let voice = ChannelVoice {
                group: controller.group,
                channel: controller.channel,
                message: controller.message(bits(value)),
            };
            let role = Role::Rest;
            (voice.event(frame), Rank::Queued { place: at, role })
        }
    };
    if rank != Rank::Null {
        *place = Some((frame, at));
    }
    Some((event, rank))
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
/// each event bus in `buses` as packets on its group, for a plugin that
/// declares the per-note controllers `declared`.
///
/// Chords, scales, text and the rest carry nothing a plugin reads. `notes` is
/// `None` while the main thread holds them, which no host causes during
/// processing, and a note expression then finds no note. Once the block has
/// no room, the events left are counted as dropped, and so are the attributes
/// past those that a block keeps.
///
/// # Safety
///
/// `events` and each SysEx event's bytes are alive until this call returns,
/// as the SDK promises for the events that `process` receives.
pub(in crate::vst3) unsafe fn read_events(
    events: ComRef<'_, IEventList>,
    buses: Buses,
    declared: &[NoteController],
    mut notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    // SAFETY: the caller's contract, for each call below.
    let count = unsafe { event_count(events) };
    let block = (0..count).filter_map(|index| {
        // SAFETY: as above.
        unsafe { event_at(events, index, buses) }
    });
    let (attributes, lost) = Attributes::read(block);
    midi.add_dropped(lost);
    for index in 0..count {
        if !midi.has_room() {
            midi.add_dropped(u32::try_from(count.saturating_sub(index)).unwrap_or(u32::MAX));
            break;
        }
        let after = count.saturating_sub(index).saturating_sub(1);
        // SAFETY: as above.
        let Some((group, event)) = (unsafe { event_at(events, index, buses) }) else {
            continue;
        };
        let notes = notes.as_deref_mut();
        // SAFETY: by the caller's contract, a SysEx event's bytes are alive
        // until this call returns.
        unsafe { read_event(group, &event, after, &attributes, declared, notes, midi) };
    }
}

/// Returns the event at `index` of `events` with the group of its bus, or
/// `None` for one that the host doesn't give or that is on no bus in
/// `buses`.
///
/// # Safety
///
/// `events` is alive until this call returns.
unsafe fn event_at(
    events: ComRef<'_, IEventList>,
    index: usize,
    buses: Buses,
) -> Option<(u8, Event)> {
    let index = int32::try_from(index).ok()?;
    let mut event = blank(0, 0);
    // SAFETY: the caller's contract, and `event` has room for one event.
    if unsafe { events.getEvent(index, &mut event) } != kResultOk {
        return None;
    }
    let group = u8::try_from(event.busIndex)
        .ok()
        .filter(|bus| buses.carry(*bus))?;
    Some((group, event))
}

/// Reads one event on `group`, as [`read_events`] does, with `after` events
/// still to read and the block's `attributes` for its notes.
///
/// # Safety
///
/// A SysEx event's bytes are null or valid for reading `size` bytes until
/// this call returns.
unsafe fn read_event(
    group: u8,
    event: &Event,
    after: usize,
    attributes: &Attributes,
    declared: &[NoteController],
    notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    let offset = u32::try_from(event.sampleOffset).unwrap_or(0);
    match event.r#type {
        NOTE_ON => {
            // SAFETY: the type says which of the union's fields is set.
            let on = unsafe { event.__field0.noteOn };
            note_on(&on, offset, group, attributes, notes, midi);
        }
        NOTE_OFF => {
            // SAFETY: as above.
            let off = unsafe { event.__field0.noteOff };
            if let Some(place) = Place::of(group, off.channel, off.pitch) {
                let velocity = sixteen(off.velocity);
                let attribute = attributes.get(group, off.noteId, Edge::Off);
                note_off(offset, place, velocity, attribute, off.noteId, notes, midi);
            }
        }
        POLY_PRESSURE => {
            // SAFETY: as above.
            let pressure = unsafe { event.__field0.polyPressure };
            let Some(place) = Place::of(group, pressure.channel, pressure.pitch) else {
                return;
            };
            let message = ChannelMessage::PolyPressure {
                note: place.key,
                value: bits(f64::from(pressure.pressure)),
            };
            send(
                midi,
                offset,
                (group, place.channel),
                pressure.noteId,
                message,
            );
        }
        EXPRESSION => {
            // SAFETY: as above.
            let value = unsafe { event.__field0.noteExpressionValue };
            if let Some(notes) = notes {
                expression(&value, offset, group, notes, declared, midi);
            }
        }
        INT_EXPRESSION => {
            // SAFETY: as above.
            let value = unsafe { event.__field0.noteExpressionIntValue };
            if let Some(notes) = notes {
                int_expression(&value, offset, group, notes, declared, midi);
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
            sysex(bytes, offset, group, after, midi);
        }
        LEGACY_CC_OUT => {
            // SAFETY: as above.
            let legacy = unsafe { event.__field0.midiCCOut };
            push_legacy(&legacy, offset, group, midi);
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
fn push_legacy(event: &LegacyMIDICCOutEvent, offset: u32, group: u8, midi: &mut MidiIn<'_>) {
    let [value, value2] = [event.value, event.value2].map(|byte| byte.cast_unsigned() & 0x7F);
    if let Some(&(status, _)) = SYSTEM
        .iter()
        .find(|(_, number)| *number == event.controlNumber)
    {
        let [first, second] = system_data(status, [value, value2]);
        let word = 0x1000_0000
            | u32::from(group & 0xF) << 24
            | u32::from(status) << 16
            | u32::from(first) << 8
            | u32::from(second);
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
        group,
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
fn send(
    midi: &mut MidiIn<'_>,
    offset: u32,
    (group, channel): (u8, u8),
    id: int32,
    message: ChannelMessage,
) {
    let voice = ChannelVoice {
        group,
        channel,
        message,
    };
    let origin = u32::try_from(id).map_or(Origin::Midi2, |id| Origin::Note { id });
    midi.push(hapto_ump::Event {
        origin,
        ..voice.event(offset)
    });
}

/// Pushes a note-on with the host's attribute from `attributes`, or with its
/// tuning as its pitch attribute where the host gave none, and keeps the note
/// for its expressions.
///
/// A note-on has one attribute, so a tuning beside the host's attribute
/// follows the note-on as the note's own pitch, at the same frame. A plugin
/// that reads only the note-on's pitch, or that sends the note-on on alone,
/// then has the key without the tuning.
fn note_on(
    on: &NoteOnEvent,
    offset: u32,
    group: u8,
    attributes: &Attributes,
    notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    let Some(place) = Place::of(group, on.channel, on.pitch) else {
        return;
    };
    let Place { channel, key, .. } = place;
    let velocity = sixteen(on.velocity);
    // A host may turn MIDI 1.0's release into a note-on at velocity 0, which
    // MIDI 2.0 reads as a note that nobody played, so it ends the note on its
    // key as MIDI 1.0 reads it, with the velocity that the upgrade gives one
    // and the attribute that the host gives a note-off.
    if velocity == 0 {
        let attribute = attributes.get(group, on.noteId, Edge::Off);
        note_off(
            offset,
            place,
            RELEASE_VELOCITY,
            attribute,
            on.noteId,
            notes,
            midi,
        );
        return;
    }
    let tuning = if on.tuning.is_finite() {
        on.tuning
    } else {
        0.0
    };
    let tuned = (tuning != 0.0).then(|| f64::from(key) + f64::from(tuning) / 100.0);
    let (attribute, pitch) = match (attributes.get(group, on.noteId, Edge::On), tuned) {
        (Some(attribute), tuned) => (attribute, tuned),
        (None, Some(tuned)) => (Attribute::pitch(tuned), None),
        (None, None) => (Attribute::NONE, None),
    };
    let message = ChannelMessage::NoteOn {
        note: key,
        velocity,
        attribute,
    };
    send(midi, offset, (group, channel), on.noteId, message);
    if let Some(pitch) = pitch {
        let message = ChannelMessage::RegisteredPerNoteController {
            note: key,
            index: ChannelMessage::PER_NOTE_PITCH,
            value: scale::pitch_7_25(pitch),
        };
        send(midi, offset, (group, channel), on.noteId, message);
    }
    // The note's expressions move it from its tuning, or from the host's pitch
    // attribute where it has no tuning.
    let cents = match attribute.semitones() {
        Some(semitones) if tuned.is_none() => ((semitones - f64::from(key)) * 100.0) as f32,
        _ => tuning,
    };
    if let Some(notes) = notes.filter(|_| on.noteId >= 0) {
        notes.start(Named {
            id: on.noteId,
            place,
            cents,
        });
    }
}

/// Pushes a note-off at `place` with `velocity` and the host's `attribute`,
/// under the host's note `id`, and marks the note ended in the table.
fn note_off(
    offset: u32,
    place: Place,
    velocity: u16,
    attribute: Option<Attribute>,
    id: int32,
    notes: Option<&mut Notes>,
    midi: &mut MidiIn<'_>,
) {
    let Place {
        group,
        channel,
        key,
    } = place;
    let message = ChannelMessage::NoteOff {
        note: key,
        velocity,
        attribute: attribute.unwrap_or(Attribute::NONE),
    };
    send(midi, offset, (group, channel), id, message);
    if let Some(notes) = notes {
        notes.end(place, id);
    }
}

/// Pushes a note expression on `group` as its per-note controller, among
/// VST3's six and the controllers in `declared`, on any channel.
///
/// An expression for a note without a host id, or of a type that is neither
/// one of the six nor declared, is dropped. A note-on's attribute that comes
/// as a note expression's value is read with the block's attributes
/// (`Attributes::read`).
fn expression(
    value: &NoteExpressionValueEvent,
    offset: u32,
    group: u8,
    notes: &Notes,
    declared: &[NoteController],
    midi: &mut MidiIn<'_>,
) {
    let (Some(note), Some(expression)) = (
        notes.find(group, value.noteId),
        Expression::by_type(value.typeId, declared),
    ) else {
        return;
    };
    let message = expression.message(value.value, &note);
    send(
        midi,
        offset,
        (group, note.place.channel),
        value.noteId,
        message,
    );
}

/// Pushes an integer note expression on `group` as the per-note controller
/// that its type for MIDI 2.0 names, among those that [`expression`] takes.
///
/// The low 32 bits of its value are the controller's own, which is how Cubase
/// 16 sends a per-note controller, live and from a recording. A note's
/// attribute comes as one of these too, and is read with the block's
/// attributes (`Attributes::read`), so its type names no controller here.
fn int_expression(
    value: &NoteExpressionIntValueEvent,
    offset: u32,
    group: u8,
    notes: &Notes,
    declared: &[NoteController],
    midi: &mut MidiIn<'_>,
) {
    let (Some(note), Some(expression)) = (
        notes.find(group, value.noteId),
        Expression::by_midi2_type(value.typeId, declared),
    ) else {
        return;
    };
    let bits = (value.value & u64::from(u32::MAX)) as u32;
    send(
        midi,
        offset,
        (group, note.place.channel),
        value.noteId,
        expression.controller_message(bits, &note),
    );
}

/// Pushes a SysEx message's bytes, with or without F0 and F7, as one 7-bit
/// SysEx message on `group`, because a format's SysEx event holds one.
///
/// Each byte is masked to 7 bits. One too long, or one that would leave no
/// room for the `after` events still to read, is dropped whole and counted
/// once, before a packet is built, as [`MidiIn::admit_sysex`] says.
fn sysex(bytes: &[u8], offset: u32, group: u8, after: usize, midi: &mut MidiIn<'_>) {
    midi.push_sysex(offset, group, sysex_data(bytes), after);
}

/// Converts a value from 0 to 1, clamped, to 16 bits.
fn sixteen(value: f32) -> u16 {
    scale::unit_to_16(f64::from(value))
}

/// Converts a value from 0 to 1, clamped, to 32 bits.
pub(super) fn bits(value: f64) -> u32 {
    scale::unit_to_32(value)
}
