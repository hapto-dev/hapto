//! The note expressions that the component lists, and the per-note
//! controller that each becomes.
//!
//! The component lists VST3's six note expressions for every plugin that
//! takes MIDI, each a registered per-note controller. After them come the
//! per-note controllers that the plugin declares, each under VST3's type for
//! MIDI 2.0's controller of its number, 201000 and up for an assignable
//! controller and 202000 and up for a registered one. A registered controller
//! that one of the six stands for isn't listed again. The plugin's profiles
//! scope the declared controllers and add the note-on attribute types of its
//! articulations, as [`Plugin::profiles`](crate::Plugin::profiles) says.
//!
//! The audio thread reads no profiles, so it takes and sends every declared
//! controller on every channel, also where a profile leaves it unlisted. A
//! host may send one that it doesn't find listed.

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

use ::vst3::Steinberg::Vst::{
    INoteExpressionControllerTrait, NoteExpressionTypeIDs_, NoteExpressionTypeInfo,
    NoteExpressionTypeInfo_::NoteExpressionTypeFlags_, NoteExpressionValue, String128, TChar,
    kRootUnitId,
};
use ::vst3::Steinberg::{
    int16, int32, kInternalError, kInvalidArgument, kResultFalse, kResultOk, tresult,
};
use hapto_midi::{Articulations, Channel, Classification, Group, controller};
use hapto_ump::{ChannelMessage, scale};

use super::Component;
use super::articulations::{describe, note_on_type, played};
use super::midi::{CHANNELS, Named, bits};
use super::profiles::{Item, Told};
use crate::Plugin;
use crate::info::{NoteAddress, NoteController};
use crate::vst3::text::{copy_utf16, read_utf16};

/// MIDI 1.0's controller for vibrato depth (sound controller 8), which a
/// note's vibrato becomes.
const VIBRATO_DEPTH: u8 = 77;
/// How far VST3's tuning expression reaches either way, in semitones.
const TUNING_REACH: f64 = 120.0;

/// The note expressions that VST3 defines, which the component lists first,
/// in this order.
const EXPRESSIONS: [Expression; 6] = [
    Expression {
        id: NoteExpressionTypeIDs_::kVolumeTypeID,
        title: "Volume",
        address: NoteAddress::Registered(controller::number::VOLUME),
        default: 0.25,
        flags: 0,
        curve: Curve::Volume,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kPanTypeID,
        title: "Pan",
        address: NoteAddress::Registered(controller::number::PAN),
        default: 0.5,
        flags: NoteExpressionTypeFlags_::kIsBipolar as int32,
        curve: Curve::Linear,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kTuningTypeID,
        title: "Tuning",
        address: NoteAddress::Registered(ChannelMessage::PER_NOTE_PITCH),
        default: 0.5,
        flags: NoteExpressionTypeFlags_::kIsBipolar as int32,
        curve: Curve::Tuning,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kVibratoTypeID,
        title: "Vibrato",
        address: NoteAddress::Registered(VIBRATO_DEPTH),
        default: 0.0,
        flags: 0,
        curve: Curve::Linear,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kExpressionTypeID,
        title: "Expression",
        address: NoteAddress::Registered(controller::number::EXPRESSION),
        default: 1.0,
        flags: 0,
        curve: Curve::Linear,
    },
    Expression {
        id: NoteExpressionTypeIDs_::kBrightnessTypeID,
        title: "Brightness",
        address: NoteAddress::Registered(controller::number::BRIGHTNESS),
        default: 0.5,
        flags: 0,
        curve: Curve::Linear,
    },
];

/// A note expression that the component lists.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Expression {
    /// Its VST3 type id.
    pub(super) id: u32,
    title: &'static str,
    /// The per-note controller that it becomes, such as registered
    /// controller 3, absolute pitch, for the tuning.
    address: NoteAddress,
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
    /// Returns the expression whose VST3 type id is `id`, among VST3's six
    /// and the controllers in `declared`, on any channel.
    pub(super) fn by_type(id: u32, declared: &[NoteController]) -> Option<Expression> {
        listed(declared).find(|expression| expression.id == id)
    }

    /// Returns the expression for the per-note controller at `address`,
    /// among VST3's six and the controllers in `declared`, on any channel.
    pub(super) fn by_address(
        address: NoteAddress,
        declared: &[NoteController],
    ) -> Option<Expression> {
        listed(declared).find(|expression| expression.address == address)
    }

    /// Returns the expression for the per-note controller that VST3's type
    /// `id` for MIDI 2.0 names, among VST3's six and the controllers in
    /// `declared`, on any channel.
    pub(super) fn by_midi2_type(id: u32, declared: &[NoteController]) -> Option<Expression> {
        let number = |first: u32| u8::try_from(id.checked_sub(first)?).ok();
        let address = number(NoteExpressionTypeIDs_::kMidi2RegisteredPerNoteControllerStart)
            .map(NoteAddress::Registered)
            .or_else(|| {
                number(NoteExpressionTypeIDs_::kMidi2AssignablePerNoteControllerStart)
                    .map(NoteAddress::Assignable)
            })?;
        Expression::by_address(address, declared)
    }

    /// Returns the message that sets its controller to VST3's `value` on
    /// `note`.
    pub(super) fn message(&self, value: f64, note: &Named) -> ChannelMessage {
        self.controller_message(self.bits(value, note), note)
    }

    /// Returns the message that sets its controller to the 32 bits of `value`
    /// on `note`.
    pub(super) fn controller_message(&self, value: u32, note: &Named) -> ChannelMessage {
        match self.address {
            NoteAddress::Registered(index) => ChannelMessage::RegisteredPerNoteController {
                note: note.place.key,
                index,
                value,
            },
            NoteAddress::Assignable(index) => ChannelMessage::AssignablePerNoteController {
                note: note.place.key,
                index,
                value,
            },
        }
    }

    /// Returns the controller's 32 bits for VST3's `value` on `note`.
    fn bits(&self, value: f64, note: &Named) -> u32 {
        match self.curve {
            Curve::Tuning => {
                let tuned = f64::from(note.place.key) + f64::from(note.cents) / 100.0;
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

/// The note expression for a per-note controller that a plugin declares. One
/// that rests at the centre is bipolar.
impl From<&NoteController> for Expression {
    fn from(controller: &NoteController) -> Expression {
        let (first, number) = match controller.address() {
            NoteAddress::Registered(number) => (
                NoteExpressionTypeIDs_::kMidi2RegisteredPerNoteControllerStart,
                number,
            ),
            NoteAddress::Assignable(index) => (
                NoteExpressionTypeIDs_::kMidi2AssignablePerNoteControllerStart,
                index,
            ),
        };
        let default = controller.default();
        let flags = if default == 0.5 {
            NoteExpressionTypeFlags_::kIsBipolar as int32
        } else {
            0
        };
        Expression {
            id: first.saturating_add(u32::from(number)),
            title: controller.title(),
            address: controller.address(),
            default: f64::from(default),
            flags,
            curve: Curve::Linear,
        }
    }
}

/// A note expression that the component lists on one channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Listed {
    /// One that becomes a per-note controller.
    Controller(Expression),
    /// The note-on attribute type that carries a classification of
    /// orchestral articulations.
    Articulation(Classification),
}

impl Listed {
    /// Returns its VST3 type id.
    fn id(&self) -> u32 {
        match self {
            Listed::Controller(expression) => expression.id,
            Listed::Articulation(classification) => note_on_type(*classification),
        }
    }

    /// Writes its info into `info`.
    fn describe(&self, info: &mut NoteExpressionTypeInfo) {
        let expression = match self {
            Listed::Controller(expression) => expression,
            Listed::Articulation(classification) => return describe(*classification, info),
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
    }
}

/// Returns the note expressions that the component lists on `channel` of
/// `group`'s bus, for a plugin that declares `declared`, as the profiles and
/// articulations in `told` scope them. They are VST3's six, then each
/// declared controller that none of the six stands for and that no profile
/// keeps off the channel, then the note-on attribute type of each
/// classification that the plugin plays there, where its Orchestral
/// Articulation Profile is on.
pub(super) fn listed_on<'a>(
    declared: &'a [NoteController],
    told: Told<'a>,
    group: Group,
    channel: Channel,
) -> impl Iterator<Item = Listed> + 'a {
    let controllers = listed(declared)
        .filter(move |expression| match expression.address {
            NoteAddress::Registered(number) => {
                told.lists(Item::NoteController(number), group, channel)
            }
            NoteAddress::Assignable(_) => true,
        })
        .map(Listed::Controller);
    let articulations = told
        .played(group, channel)
        .filter(|_| told.reaches(Item::Articulations, group, channel))
        .unwrap_or(Articulations::NONE);
    controllers.chain(played(articulations).map(Listed::Articulation))
}

/// Returns the note expressions that the component lists for a plugin that
/// declares `declared`, on a channel that no profile scopes: VST3's six,
/// then each declared controller that none of the six stands for. The audio
/// thread takes and sends these on every channel.
fn listed(declared: &[NoteController]) -> impl Iterator<Item = Expression> + '_ {
    let more = declared
        .iter()
        .filter(|controller| {
            let address = controller.address();
            !EXPRESSIONS.iter().any(|six| six.address == address)
        })
        .map(Expression::from);
    EXPRESSIONS.into_iter().chain(more)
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

/// Converts a volume note expression's value to its per-note volume.
///
/// VST3's gain is four times its value, so 0 dB is at 0.25. The volume
/// follows controller 7's curve, whose gain is the value squared, so 0 dB
/// becomes 1 and −12 dB about controller 7's 64. VST3's boost above 0 dB is
/// clamped to 1.
fn volume_of_expression(value: f64) -> f64 {
    (4.0 * value.clamp(0.0, 1.0)).sqrt().min(1.0)
}

/// Converts a per-note volume to a volume expression's value, the inverse of
/// [`volume_of_expression`].
fn expression_of_volume(volume: f64) -> f64 {
    volume.clamp(0.0, 1.0).powi(2) / 4.0
}

/// Returns the group and channel that `bus` and `channel` name, if `bus` is
/// the event bus of one of the groups that a plugin takes MIDI on, and
/// `channel` one of its 16.
pub(super) fn event_channel<P: Plugin>(bus: int32, channel: int16) -> Option<(Group, Channel)> {
    let wire = u8::try_from(channel)
        .ok()
        .filter(|wire| u32::from(*wire) < CHANNELS)?;
    let group = u8::try_from(bus)
        .ok()
        .filter(|group| P::INFO.midi_input && *group < P::INFO.midi_groups)?;
    Some((Group::from_wire(group), Channel::from_wire(wire)))
}

/// The note expressions that a host may send on each channel of each
/// group's event bus: VST3's six, then the per-note controllers that the
/// plugin declares, as its profiles scope them, then the note-on attribute
/// types of its articulations where its Orchestral Articulation Profile is
/// on. A plugin that takes no MIDI has none.
impl<P: Plugin> INoteExpressionControllerTrait for Component<P> {
    unsafe fn getNoteExpressionCount(&self, bus: int32, channel: int16) -> int32 {
        self.guard(0, || {
            self.on_channel(bus, channel, |listed| listed.count())
                .and_then(|count| int32::try_from(count).ok())
                .unwrap_or(0)
        })
    }

    unsafe fn getNoteExpressionInfo(
        &self,
        bus: int32,
        channel: int16,
        index: int32,
        info: *mut NoteExpressionTypeInfo,
    ) -> tresult {
        self.guard(kInternalError, || {
            let listed = usize::try_from(index)
                .ok()
                .and_then(|index| self.on_channel(bus, channel, |mut listed| listed.nth(index)))
                .flatten();
            // SAFETY: by the SDK's contract, `info` is null or valid for
            // writing one `NoteExpressionTypeInfo` until this call returns.
            let (Some(listed), Some(info)) = (listed, unsafe { info.as_mut() }) else {
                return kInvalidArgument;
            };
            listed.describe(info);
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
            let listed = self.find(bus, channel, id);
            // SAFETY: by the SDK's contract, `string` is null or valid for
            // writing one `String128` until this call returns.
            let (Some(listed), Some(string)) = (listed, unsafe { string.as_mut() }) else {
                return kInvalidArgument;
            };
            // An attribute type's value is the attribute's data, which has no
            // text of its own.
            let Listed::Controller(expression) = listed else {
                return kResultFalse;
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
            let listed = self.find(bus, channel, id);
            // SAFETY: by the SDK's contract, `value` is null or valid for
            // writing one value until this call returns.
            let (Some(listed), Some(value)) = (listed, unsafe { value.as_mut() }) else {
                return kInvalidArgument;
            };
            let Listed::Controller(expression) = listed else {
                return kResultFalse;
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

impl<P: Plugin> Component<P> {
    /// Returns what `read` makes of the note expressions that the component
    /// lists on `bus` and `channel`. Returns `None` off the event buses, and
    /// where [`with_told`](Component::with_told) refuses the call.
    fn on_channel<R>(
        &self,
        bus: int32,
        channel: int16,
        read: impl FnOnce(Box<dyn Iterator<Item = Listed> + '_>) -> R,
    ) -> Option<R> {
        let (group, channel) = event_channel::<P>(bus, channel)?;
        let declared = P::INFO.note_controllers;
        self.with_told(|told| read(Box::new(listed_on(declared, told, group, channel))))
    }

    /// Returns the note expression of VST3 type `id` that the component
    /// lists on `bus` and `channel`, if it lists one.
    fn find(&self, bus: int32, channel: int16, id: u32) -> Option<Listed> {
        self.on_channel(bus, channel, |mut listed| {
            listed.find(|listed| listed.id() == id)
        })
        .flatten()
    }
}
