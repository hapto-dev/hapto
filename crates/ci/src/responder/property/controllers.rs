//! The controllers that a device lists for `ChCtrlList` and `AllCtrlList`,
//! and the labels of their values for `CtrlMapList`, in a list that keeps its
//! entries' strings from one read to the next.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// The title of a controller that was given an empty one, because the
/// controller lists can't serve an empty title.
const UNNAMED: &str = "Unnamed";

/// A message that a controller list names, by its `ctrlType` and its
/// `ctrlIndex` (the Property Exchange Controller Resources, section 2.1.1).
///
/// The numbers are those that the message carries, each counted from 0.
///
/// # Examples
///
/// ```
/// use hapto_ci::ControllerMessage;
///
/// let sustain = ControllerMessage::ControlChange(64);
/// assert_eq!(sustain.ctrl_type(), "cc");
/// let fine_tuning = ControllerMessage::Registered { bank: 0, index: 1 };
/// assert_eq!(fine_tuning.ctrl_type(), "rpn");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ControllerMessage {
    /// A control change, by its number.
    ControlChange(u8),
    /// A control change of 14 bits, by the numbers of the control changes
    /// that carry its high and its low half, such as 7 and 39.
    ControlChange14 {
        /// The number of the control change of the high half.
        msb: u8,
        /// The number of the control change of the low half.
        lsb: u8,
    },
    /// Channel pressure.
    ChannelPressure,
    /// Poly pressure, a key's own.
    PolyPressure,
    /// A registered controller, MIDI 1.0's RPN.
    Registered {
        /// The bank.
        bank: u8,
        /// The index in the bank.
        index: u8,
    },
    /// An assignable controller, MIDI 1.0's NRPN.
    Assignable {
        /// The bank.
        bank: u8,
        /// The index in the bank.
        index: u8,
    },
    /// Pitch bend.
    PitchBend,
    /// A registered per-note controller, by its number.
    PerNoteRegistered(u8),
    /// An assignable per-note controller, by its index.
    PerNoteAssignable(u8),
    /// A note's own pitch bend.
    PerNotePitchBend,
}

impl ControllerMessage {
    /// Returns its `ctrlType`, such as `cc` or `rpn`.
    #[must_use]
    pub const fn ctrl_type(self) -> &'static str {
        match self {
            ControllerMessage::ControlChange(_) | ControllerMessage::ControlChange14 { .. } => "cc",
            ControllerMessage::ChannelPressure => "chPress",
            ControllerMessage::PolyPressure => "pPress",
            ControllerMessage::Registered { .. } => "rpn",
            ControllerMessage::Assignable { .. } => "nrpn",
            ControllerMessage::PitchBend => "pBend",
            ControllerMessage::PerNoteRegistered(_) => "pnrc",
            ControllerMessage::PerNoteAssignable(_) => "pnac",
            ControllerMessage::PerNotePitchBend => "pnp",
        }
    }

    /// Returns its `ctrlIndex`: the numbers that it carries, which are none
    /// for pressure and pitch bend.
    #[must_use]
    pub fn ctrl_index(self) -> Vec<u8> {
        match self {
            ControllerMessage::ControlChange(number)
            | ControllerMessage::PerNoteRegistered(number)
            | ControllerMessage::PerNoteAssignable(number) => alloc::vec![number],
            ControllerMessage::ControlChange14 { msb, lsb } => alloc::vec![msb, lsb],
            ControllerMessage::Registered { bank, index }
            | ControllerMessage::Assignable { bank, index } => alloc::vec![bank, index],
            ControllerMessage::ChannelPressure
            | ControllerMessage::PolyPressure
            | ControllerMessage::PitchBend
            | ControllerMessage::PerNotePitchBend => Vec::new(),
        }
    }

    /// Returns the `ctrlMapId` of the labels of its values, its `ctrlType`
    /// in lower case and its numbers, such as `cc74` or `rpn0_5`, which is
    /// the `resId` of its `CtrlMapList`.
    #[must_use]
    pub fn map_id(self) -> String {
        let mut id = self.ctrl_type().to_ascii_lowercase();
        for (place, number) in self.ctrl_index().iter().enumerate() {
            if place > 0 {
                id.push('_');
            }
            id.push_str(&alloc::format!("{number}"));
        }
        id
    }
}

/// How a control that sends a controller is played, its `typeHint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TypeHint {
    /// A slider, a dial or another control with a range of values.
    Continuous,
    /// A switch whose value is on while it is on, such as a sustain pedal.
    Momentary,
    /// A switch that turns the receiver on and off again at each press.
    Toggle,
    /// An encoder or buttons that send relative values.
    Relative,
    /// One of the values that the controller's labels name.
    ValueSelect,
}

impl TypeHint {
    /// Returns its name in a controller list.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            TypeHint::Continuous => "continuous",
            TypeHint::Momentary => "momentary",
            TypeHint::Toggle => "toggle",
            TypeHint::Relative => "relative",
            TypeHint::ValueSelect => "valueSelect",
        }
    }
}

/// Which values of a controller a device sends or reads, its `transmit` or
/// its `recognize`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Usage {
    /// Absolute values, which the lists take when they say nothing.
    #[default]
    Absolute,
    /// Relative values, through the relative registered and assignable
    /// controllers.
    Relative,
    /// Both.
    Both,
    /// Neither.
    None,
}

impl Usage {
    /// Returns its name in a controller list.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Usage::Absolute => "absolute",
            Usage::Relative => "relative",
            Usage::Both => "both",
            Usage::None => "none",
        }
    }
}

/// One controller of a device's [`Controllers`]: what it is, how a person
/// sees it, and the labels of its values.
///
/// [`Controllers::push`] adds it, and [`Controllers::get`] and
/// [`Controllers::iter`] read it. Its values are MIDI 2.0's 32 bits, as the
/// controller lists give every value (section 1.5).
#[derive(Clone)]
pub struct ControllerEntry {
    title: String,
    message: ControllerMessage,
    priority: Option<u8>,
    default: Option<u32>,
    steps: Option<u32>,
    min_max: Option<(u32, u32)>,
    path: String,
    hint: Option<TypeHint>,
    transmit: Usage,
    recognize: Usage,
    /// Room for the labels, of which the first `labels_len` are its own.
    labels: Vec<(u32, String)>,
    labels_len: usize,
}

impl Default for ControllerEntry {
    fn default() -> ControllerEntry {
        ControllerEntry {
            title: String::new(),
            message: ControllerMessage::ChannelPressure,
            priority: None,
            default: None,
            steps: None,
            min_max: None,
            path: String::new(),
            hint: None,
            transmit: Usage::None,
            recognize: Usage::Absolute,
            labels: Vec::new(),
            labels_len: 0,
        }
    }
}

impl ControllerEntry {
    /// Returns its title, which a person reads.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the message that it is.
    #[must_use]
    pub const fn message(&self) -> ControllerMessage {
        self.message
    }

    /// Returns its priority, from 1, the most important, to 5, if it has
    /// one.
    #[must_use]
    pub const fn priority(&self) -> Option<u8> {
        self.priority
    }

    /// Returns the value that it rests at, if it has one.
    #[must_use]
    pub const fn default_value(&self) -> Option<u32> {
        self.default
    }

    /// Returns how many steps it takes, if it takes a number of them.
    #[must_use]
    pub const fn steps(&self) -> Option<u32> {
        self.steps
    }

    /// Returns the least and the most value that it takes, if it takes a
    /// part of the range.
    #[must_use]
    pub const fn min_max(&self) -> Option<(u32, u32)> {
        self.min_max
    }

    /// Returns its `paramPath`, which is empty when it has none.
    #[must_use]
    pub fn param_path(&self) -> &str {
        &self.path
    }

    /// Returns how a control that sends it is played, if that is said.
    #[must_use]
    pub const fn hint(&self) -> Option<TypeHint> {
        self.hint
    }

    /// Returns which of its values the device sends.
    #[must_use]
    pub const fn transmit(&self) -> Usage {
        self.transmit
    }

    /// Returns which of its values the device reads.
    #[must_use]
    pub const fn recognize(&self) -> Usage {
        self.recognize
    }

    /// Returns the labels of its values, each value with its title, which
    /// `CtrlMapList` lists.
    #[must_use]
    pub fn labels(&self) -> &[(u32, String)] {
        self.labels.get(..self.labels_len).unwrap_or_default()
    }

    /// Writes `title` and `message` over what the entry held, with nothing
    /// else said, into the strings that it has.
    fn write(&mut self, title: &str, message: ControllerMessage) {
        self.title.clear();
        self.title
            .push_str(if title.is_empty() { UNNAMED } else { title });
        self.message = message;
        self.priority = None;
        self.default = None;
        self.steps = None;
        self.min_max = None;
        self.path.clear();
        self.hint = None;
        self.transmit = Usage::None;
        self.recognize = Usage::Absolute;
        self.labels_len = 0;
    }

    /// Writes what `other` holds over what the entry held, into the strings
    /// that it has.
    fn copy_from(&mut self, other: &ControllerEntry) {
        self.write(&other.title, other.message);
        self.priority = other.priority;
        self.default = other.default;
        self.steps = other.steps;
        self.min_max = other.min_max;
        self.path.push_str(&other.path);
        self.hint = other.hint;
        self.transmit = other.transmit;
        self.recognize = other.recognize;
        for (value, title) in other.labels() {
            self.push_label(*value, title);
        }
    }

    /// Adds the label `title` of `value`, into a kept string if there is
    /// one.
    fn push_label(&mut self, value: u32, title: &str) {
        match self.labels.get_mut(self.labels_len) {
            Some((kept, slot)) => {
                *kept = value;
                slot.clear();
                slot.push_str(title);
            }
            None => self.labels.push((value, String::from(title))),
        }
        self.labels_len = self.labels_len.saturating_add(1);
    }
}

impl PartialEq for ControllerEntry {
    fn eq(&self, other: &ControllerEntry) -> bool {
        self.title == other.title
            && self.message == other.message
            && self.priority == other.priority
            && self.default == other.default
            && self.steps == other.steps
            && self.min_max == other.min_max
            && self.path == other.path
            && self.hint == other.hint
            && self.transmit == other.transmit
            && self.recognize == other.recognize
            && self.labels() == other.labels()
    }
}

impl Eq for ControllerEntry {}

impl fmt::Debug for ControllerEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControllerEntry")
            .field("title", &self.title)
            .field("message", &self.message)
            .field("priority", &self.priority)
            .field("default", &self.default)
            .field("steps", &self.steps)
            .field("min_max", &self.min_max)
            .field("path", &self.path)
            .field("hint", &self.hint)
            .field("transmit", &self.transmit)
            .field("recognize", &self.recognize)
            .field("labels", &self.labels())
            .finish()
    }
}

/// A controller of [`Controllers`] that [`Controllers::push`] added or
/// [`Controllers::edit`] reached, which its methods describe.
///
/// Each method writes into the strings that the list kept. An entry starts
/// as one that the device reads as absolute values and doesn't send, as a
/// plugin reads its controllers, with nothing else said.
#[derive(Debug)]
pub struct ControllerBuilder<'a> {
    entry: Option<&'a mut ControllerEntry>,
}

impl ControllerBuilder<'_> {
    /// Gives it `title`, or "Unnamed" for an empty one.
    pub fn title(&mut self, title: &str) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.title.clear();
            entry
                .title
                .push_str(if title.is_empty() { UNNAMED } else { title });
        }
        self
    }

    /// Gives it `priority`, from 1, the most important, to 5, the least,
    /// which an initiator uses to choose the controllers that it shows. A
    /// priority past either end is taken as that end.
    pub fn priority(&mut self, priority: u8) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.priority = Some(priority.clamp(1, 5));
        }
        self
    }

    /// Gives it the value that it rests at, of 32 bits.
    pub fn default_value(&mut self, value: u32) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.default = Some(value);
        }
        self
    }

    /// Says that it takes `steps` values, spread over its range as MIDI
    /// 2.0's bit scaling spreads them. The lists can't say both this and
    /// [`min_max`](Self::min_max), so it takes the place of a range.
    pub fn steps(&mut self, steps: u32) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.steps = Some(steps);
            entry.min_max = None;
        }
        self
    }

    /// Says that it takes the values from `min` to `max` alone. It takes the
    /// place of a number of [`steps`](Self::steps).
    pub fn min_max(&mut self, min: u32, max: u32) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.min_max = Some((min, max));
            entry.steps = None;
        }
        self
    }

    /// Gives it `path`, a JSON Pointer such as `/Pedals/Sustain`, which an
    /// initiator groups controllers by.
    pub fn param_path(&mut self, path: &str) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.path.clear();
            entry.path.push_str(path);
        }
        self
    }

    /// Says how a control that sends it is played.
    pub fn hint(&mut self, hint: TypeHint) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.hint = Some(hint);
        }
        self
    }

    /// Says which of its values the device sends.
    pub fn transmit(&mut self, usage: Usage) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.transmit = usage;
        }
        self
    }

    /// Says which of its values the device reads.
    pub fn recognize(&mut self, usage: Usage) -> &mut Self {
        if let Some(entry) = &mut self.entry {
            entry.recognize = usage;
        }
        self
    }

    /// Adds `title` as the label of `value`, which `CtrlMapList` lists. An
    /// empty title adds nothing, because the list can't serve one.
    pub fn label(&mut self, value: u32, title: &str) -> &mut Self {
        if let (Some(entry), false) = (&mut self.entry, title.is_empty()) {
            entry.push_label(value, title);
        }
        self
    }
}

/// The controllers that a device reads and sends, in order, which
/// [`Device::controllers`](crate::Device::controllers) writes and the
/// responder serves as `ChCtrlList` and `AllCtrlList`, with the labels of
/// their values as `CtrlMapList`.
///
/// The list keeps each entry's strings after [`clear`](Self::clear), and
/// [`push`](Self::push) writes into them. So a device that writes the same
/// controllers again allocates nothing, and the responder can read the list
/// at each tick while an initiator subscribes to it.
///
/// # Examples
///
/// A synth lists its modulation wheel and a filter mode with three labels:
///
/// ```
/// use hapto_ci::{ControllerMessage, Controllers, TypeHint};
///
/// let mut controllers = Controllers::new();
/// controllers
///     .push("Modulation", ControllerMessage::ControlChange(1))
///     .priority(1)
///     .hint(TypeHint::Continuous);
/// controllers
///     .push("Filter mode", ControllerMessage::ControlChange(80))
///     .steps(3)
///     .hint(TypeHint::ValueSelect)
///     .label(715_827_882, "Low pass")
///     .label(2_147_483_648, "Band pass")
///     .label(3_579_139_413, "High pass");
/// assert_eq!(controllers.len(), 2);
/// let mode = controllers.get(1).ok_or("listed")?;
/// assert_eq!(mode.labels().len(), 3);
///
/// // A plugin drops the modulation wheel when a patch doesn't use it.
/// controllers.retain(|controller| controller.title() != "Modulation");
/// assert_eq!(controllers.get(0).map(|controller| controller.title()), Some("Filter mode"));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Default)]
pub struct Controllers {
    /// Room for the controllers, of which the first `len` are listed.
    entries: Vec<ControllerEntry>,
    len: usize,
}

impl Controllers {
    /// Returns an empty list.
    #[must_use]
    pub const fn new() -> Controllers {
        Controllers {
            entries: Vec::new(),
            len: 0,
        }
    }

    /// Adds a controller after the others, with its `title` and the message
    /// that it is, and returns it so that the rest of what it is can
    /// follow.
    ///
    /// An empty title becomes "Unnamed", because the lists can't serve an
    /// empty one. The list writes the controller into the strings of an
    /// entry that it kept, so it allocates only when a string or the list
    /// grows.
    pub fn push(&mut self, title: &str, message: ControllerMessage) -> ControllerBuilder<'_> {
        let place = self.len;
        match self.entries.get_mut(place) {
            Some(entry) => entry.write(title, message),
            None => {
                let mut entry = ControllerEntry::default();
                entry.write(title, message);
                self.entries.push(entry);
            }
        }
        self.len = place.saturating_add(1);
        ControllerBuilder {
            entry: self.entries.get_mut(place),
        }
    }

    /// Returns the controller at `place`, counted from 0, to change what it
    /// is, or `None` past the list. A label that it adds comes after those
    /// that it has.
    pub fn edit(&mut self, place: usize) -> Option<ControllerBuilder<'_>> {
        let listed = self.entries.get_mut(..self.len)?;
        listed
            .get_mut(place)
            .map(|entry| ControllerBuilder { entry: Some(entry) })
    }

    /// Keeps the controllers for which `keep` returns true, in order, and
    /// keeps the strings of the others for the next ones.
    pub fn retain(&mut self, mut keep: impl FnMut(&ControllerEntry) -> bool) {
        let Some(listed) = self.entries.get_mut(..self.len) else {
            return;
        };
        let mut kept = 0;
        for place in 0..listed.len() {
            if listed.get(place).is_some_and(&mut keep) {
                listed.swap(kept, place);
                kept = kept.saturating_add(1);
            }
        }
        self.len = kept;
    }

    /// Removes every controller, and keeps their strings for the next ones.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Returns how many controllers it lists.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns whether it lists no controller.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the controller at `place`, counted from 0.
    #[must_use]
    pub fn get(&self, place: usize) -> Option<&ControllerEntry> {
        self.as_slice().get(place)
    }

    /// Returns the place of the first controller that is `message`.
    #[must_use]
    pub fn position(&self, message: ControllerMessage) -> Option<usize> {
        self.iter()
            .position(|controller| controller.message == message)
    }

    /// Returns the controllers in order.
    #[must_use]
    pub fn as_slice(&self) -> &[ControllerEntry] {
        self.entries.get(..self.len).unwrap_or_default()
    }

    /// Returns an iterator over the controllers in order.
    pub fn iter(&self) -> core::slice::Iter<'_, ControllerEntry> {
        self.as_slice().iter()
    }

    /// Writes what `other` lists over what this list held, into the strings
    /// that it kept, so it allocates only where `other` needs more room.
    pub fn copy_from(&mut self, other: &Controllers) {
        self.clear();
        for controller in other {
            let place = self.len;
            self.push(controller.title(), controller.message());
            if let Some(entry) = self.entries.get_mut(place) {
                entry.copy_from(controller);
            }
        }
    }
}

impl<'a> IntoIterator for &'a Controllers {
    type Item = &'a ControllerEntry;
    type IntoIter = core::slice::Iter<'a, ControllerEntry>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl PartialEq for Controllers {
    fn eq(&self, other: &Controllers) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for Controllers {}

impl fmt::Debug for Controllers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

/// Returns the value of 32 bits that step `step` of `steps` sends, in the
/// middle of the step's share of the range, as MIDI 2.0's bit scaling
/// sends a stepped value (its section 5.1). Of two steps, the first is 0 and
/// the second the most value. `None` for no steps or a step past them.
///
/// # Examples
///
/// ```
/// use hapto_ci::step_value;
///
/// // Three labels share the range in thirds, each at its third's middle.
/// assert_eq!(step_value(0, 3), Some(715_827_882));
/// assert_eq!(step_value(1, 3), Some(2_147_483_648));
/// assert_eq!(step_value(2, 2), None);
/// assert_eq!(step_value(1, 2), Some(u32::MAX));
/// ```
#[must_use]
pub fn step_value(step: u32, steps: u32) -> Option<u32> {
    if step >= steps {
        return None;
    }
    if steps == 2 {
        return Some(if step == 0 { 0 } else { u32::MAX });
    }
    let range = 1_u64 << 32;
    let steps = u64::from(steps);
    let start = range
        .checked_mul(u64::from(step))?
        .checked_add(steps.checked_sub(1)?)?
        .checked_div(steps)?;
    let middle = range.checked_div(steps.checked_mul(2)?)?;
    u32::try_from(start.checked_add(middle)?).ok()
}
