//! The controllers that a plugin reads from its MIDI and names, which
//! MIDI-CI's controller lists serve, and the list that the engine fills from
//! a plugin's declarations.

pub(crate) mod claims;
#[cfg(doctest)]
mod refusals;
#[cfg(test)]
mod tests;

use hapto_ci::{ControllerBuilder, ControllerMessage, Controllers, Offer, TypeHint, step_value};
use hapto_params::{Kind, ParamSet};

use crate::info::NoteAddress;
use crate::{NoteController, Plugin, RegisteredController};

/// A controller that a plugin reads from its MIDI, with what a DAW or a
/// keyboard shows for it, which the plugin names in
/// [`Plugin::CONTROLLERS`](crate::Plugin::CONTROLLERS).
///
/// A plugin with a MIDI-CI identity lists each one in MIDI-CI's controller
/// lists, beside the registered controllers that it ties to parameters and
/// the per-note controllers that its [`PluginInfo`](crate::PluginInfo)
/// declares. A DAW that reads the lists can
/// name the controller, draw an automation lane for it, and give a knob of
/// its own to it. The declaration changes nothing else: the plugin still
/// reads the controller from its MIDI, through
/// [`midi::Controller`](crate::midi::controller::Controller) or a match on
/// the message.
///
/// Each value is a position from 0 to 1, which the lists give as MIDI 2.0's
/// 32 bits.
///
/// # Examples
///
/// A piano names its pedals, its volume and one of its settings:
///
/// ```
/// use hapto_host::ListedController;
///
/// const CONTROLLERS: &[ListedController] = &[
///     ListedController::control_change(64, "Sustain")
///         .momentary()
///         .with_priority(1)
///         .with_group("Pedals"),
///     ListedController::control_change(7, "Volume").with_default(100.0 / 127.0).with_priority(2),
///     ListedController::registered(0x41, 0x01, "Hammer hardness").with_default(0.5),
///     ListedController::control_change(80, "Lid").with_labels(&["Closed", "Half", "Open"]),
/// ];
/// assert_eq!(CONTROLLERS[0].title(), "Sustain");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListedController {
    message: ControllerMessage,
    title: &'static str,
    /// The value it rests at, from 0 to 1, in millionths, so that equality
    /// is total, or `None` for a controller without a default.
    default: Option<u32>,
    steps: Option<u32>,
    labels: &'static [&'static str],
    hint: Option<TypeHint>,
    priority: Option<u8>,
    group: Option<&'static str>,
}

/// The parts of a million in a default, which stores it as an integer.
const MILLION: f32 = 1_000_000.0;

/// The most bytes of a `paramPath`.
const MAX_PATH: usize = 256;

/// The most steps that a tied parameter's controller is listed and routed with.
///
/// A MIDI 1.0 sender that puts each step in the middle of its share of the 14
/// bits reaches every step of up to 5,497 after the block scales its RPN up by
/// Min-Center-Max, which moves the values above the centre a little. The cap
/// is the power of two below that.
pub(crate) const MOST_STEPS: u32 = 4_096;

impl ListedController {
    /// Returns a controller that is `message`, titled `title`, resting at
    /// `default`, from 0 to 1.
    const fn new(
        message: ControllerMessage,
        title: &'static str,
        default: f32,
    ) -> ListedController {
        if title.is_empty() {
            panic!("a listed controller needs a title for a DAW to show");
        }
        ListedController {
            message,
            title,
            default: Some((default * MILLION) as u32),
            steps: None,
            labels: &[],
            hint: None,
            priority: None,
            group: None,
        }
    }

    /// Returns control change `number`, 0 to 119, titled `title`, resting at
    /// 0.
    ///
    /// # Panics
    ///
    /// If `number` is past 119, because 120 to 127 are MIDI's channel mode
    /// messages, or `title` is empty. In a plugin's `CONTROLLERS` each panic
    /// is a compile error.
    pub const fn control_change(number: u8, title: &'static str) -> ListedController {
        if number > 119 {
            panic!(
                "a listed control change is from 0 to 119, because 120 to 127 are MIDI's channel \
                 mode messages"
            );
        }
        ListedController::new(ControllerMessage::ControlChange(number), title, 0.0)
    }

    /// Returns the control change of 14 bits whose high half control change
    /// `msb`, 0 to 31, carries and whose low half `msb` + 32 carries, as
    /// MIDI 1.0 pairs them, such as 7 and 39, titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `msb` is past 31, `lsb` isn't `msb` + 32, or `title` is empty. In a
    /// plugin's `CONTROLLERS` each panic is a compile error.
    pub const fn control_change_14(msb: u8, lsb: u8, title: &'static str) -> ListedController {
        if msb > 31 || lsb != msb + 32 {
            panic!(
                "a control change of 14 bits is MIDI 1.0's pair of a number from 0 to 31 and that \
                 number plus 32, such as 7 and 39"
            );
        }
        ListedController::new(ControllerMessage::ControlChange14 { msb, lsb }, title, 0.0)
    }

    /// Returns registered controller `index` of `bank`, MIDI 1.0's RPN,
    /// titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `bank` or `index` is past 127, both are 127, which is MIDI 1.0's
    /// null function, or `title` is empty. In a plugin's `CONTROLLERS` each
    /// panic is a compile error.
    pub const fn registered(bank: u8, index: u8, title: &'static str) -> ListedController {
        if bank > 127 || index > 127 {
            panic!("a registered controller's bank and index are each from 0 to 127");
        }
        if bank == 127 && index == 127 {
            panic!("registered controller 127 of bank 127 is MIDI 1.0's null function");
        }
        ListedController::new(ControllerMessage::Registered { bank, index }, title, 0.0)
    }

    /// Returns assignable controller `index` of `bank`, MIDI 1.0's NRPN,
    /// titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `bank` or `index` is past 127 or `title` is empty. In a plugin's
    /// `CONTROLLERS` each panic is a compile error.
    pub const fn assignable(bank: u8, index: u8, title: &'static str) -> ListedController {
        if bank > 127 || index > 127 {
            panic!("an assignable controller's bank and index are each from 0 to 127");
        }
        ListedController::new(ControllerMessage::Assignable { bank, index }, title, 0.0)
    }

    /// Returns channel pressure, titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `title` is empty. In a plugin's `CONTROLLERS` the panic is a
    /// compile error.
    pub const fn channel_pressure(title: &'static str) -> ListedController {
        ListedController::new(ControllerMessage::ChannelPressure, title, 0.0)
    }

    /// Returns poly pressure, a key's own, titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `title` is empty. In a plugin's `CONTROLLERS` the panic is a
    /// compile error.
    pub const fn poly_pressure(title: &'static str) -> ListedController {
        ListedController::new(ControllerMessage::PolyPressure, title, 0.0)
    }

    /// Returns pitch bend, titled `title`, resting at the centre.
    ///
    /// # Panics
    ///
    /// If `title` is empty. In a plugin's `CONTROLLERS` the panic is a
    /// compile error.
    pub const fn pitch_bend(title: &'static str) -> ListedController {
        ListedController::new(ControllerMessage::PitchBend, title, 0.5)
    }

    /// Returns the same controller resting at `default`, from 0 to 1.
    ///
    /// A controller with steps rests at the step whose share of the range
    /// holds `default`, at that step's value, so step `k` of `n` rests at
    /// `k / (n - 1)`, such as 0.5 for the middle of three labels.
    ///
    /// # Panics
    ///
    /// If `default` isn't from 0 to 1. In a plugin's `CONTROLLERS` the panic
    /// is a compile error.
    #[must_use]
    pub const fn with_default(self, default: f32) -> ListedController {
        if !(default >= 0.0 && default <= 1.0) {
            panic!("a listed controller rests at a value from 0 to 1");
        }
        ListedController {
            default: Some((default * MILLION) as u32),
            ..self
        }
    }

    /// Returns the same controller without a default, so the controller
    /// lists give no value to reset it to.
    ///
    /// Each constructor gives a default, which a DAW may send to reset the
    /// controller, but some controllers have no one value to reset to. The
    /// Piano Profile's highest note with a damper, for example, is the
    /// piano's own until a message sets another, and a reset to 0 would take
    /// the damper off every key above note 0.
    /// [`with_default`](Self::with_default) after this call gives the
    /// controller a default again, and [`ControllerBuilder::default_value`]
    /// gives it one at run time.
    ///
    /// A registered controller that is tied to a parameter has its
    /// parameter's default, and a per-note controller has its own, apart
    /// from the pitch (3), which has none. A plugin removes either in
    /// [`Plugin::controllers`], where [`Controllers::place_of`] finds the
    /// controller, [`Controllers::edit`] changes it, and
    /// [`ControllerBuilder::without_default`] removes its default.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::ListedController;
    /// use hapto_host::ci::Controllers;
    ///
    /// const HIGHEST_DAMPER: ListedController =
    ///     ListedController::registered(0x41, 0x0A, "Highest damper").without_default();
    /// let mut list = Controllers::new();
    /// HIGHEST_DAMPER.add_to(&mut list);
    /// assert_eq!(list.get(0).ok_or("added")?.default_value(), None);
    /// # Ok::<(), &str>(())
    /// ```
    #[must_use]
    pub const fn without_default(self) -> ListedController {
        ListedController {
            default: None,
            ..self
        }
    }

    /// Returns the same controller taking `steps` values, spread over its
    /// range as MIDI 2.0's bit scaling spreads them.
    ///
    /// # Panics
    ///
    /// If `steps` is below 2, or the controller has labels and `steps` isn't
    /// their count. In a plugin's `CONTROLLERS` each panic is a compile error.
    #[must_use]
    pub const fn with_steps(self, steps: u32) -> ListedController {
        if steps < 2 {
            panic!("a listed controller with steps takes at least 2");
        }
        if !self.labels.is_empty() && steps as usize != self.labels.len() {
            panic!("a listed controller with labels takes one step for each label");
        }
        ListedController {
            steps: Some(steps),
            ..self
        }
    }

    /// Returns the same controller choosing one of `labels`, a step for
    /// each, which MIDI-CI's `CtrlMapList` lists at the value that selects
    /// it, and which a DAW shows as a menu.
    ///
    /// # Panics
    ///
    /// For fewer than 2 labels or an empty one, or when the controller has
    /// another count of steps. In a plugin's `CONTROLLERS` each panic is a
    /// compile error.
    #[must_use]
    pub const fn with_labels(self, labels: &'static [&'static str]) -> ListedController {
        if labels.len() < 2 {
            panic!("a listed controller with labels takes at least 2");
        }
        let mut place = 0;
        while place < labels.len() {
            if labels[place].is_empty() {
                panic!("a listed controller's label can't be empty");
            }
            place += 1;
        }
        if let Some(steps) = self.steps
            && steps as usize != labels.len()
        {
            panic!("a listed controller with labels takes one step for each label");
        }
        ListedController {
            steps: Some(labels.len() as u32),
            labels,
            hint: Some(TypeHint::ValueSelect),
            ..self
        }
    }

    /// Returns the same controller played as a switch that is on while it is
    /// held, such as a sustain pedal.
    #[must_use]
    pub const fn momentary(self) -> ListedController {
        ListedController {
            hint: Some(TypeHint::Momentary),
            ..self
        }
    }

    /// Returns the same controller played as a switch that turns the plugin's
    /// setting on and off again at each press.
    #[must_use]
    pub const fn toggle(self) -> ListedController {
        ListedController {
            hint: Some(TypeHint::Toggle),
            ..self
        }
    }

    /// Returns the same controller with `priority`, from 1, the most
    /// important, to 5, which a DAW hides.
    ///
    /// A keyboard with few knobs gives them to the controllers of priority 1
    /// first.
    ///
    /// # Panics
    ///
    /// If `priority` isn't from 1 to 5. In a plugin's `CONTROLLERS` the panic
    /// is a compile error.
    #[must_use]
    pub const fn with_priority(self, priority: u8) -> ListedController {
        if priority < 1 || priority > 5 {
            panic!("a listed controller's priority is from 1, the most important, to 5");
        }
        ListedController {
            priority: Some(priority),
            ..self
        }
    }

    /// Returns the same controller in `group`, a `/`-separated path as a
    /// parameter's group is, such as `"Pedals"`, by which a DAW keeps
    /// related controllers together.
    #[must_use]
    pub const fn with_group(self, group: &'static str) -> ListedController {
        ListedController {
            group: Some(group),
            ..self
        }
    }

    /// Returns the message that it is.
    #[must_use]
    pub const fn message(&self) -> ControllerMessage {
        self.message
    }

    /// Returns its title.
    #[must_use]
    pub const fn title(&self) -> &'static str {
        self.title
    }

    /// Returns the value it rests at, from 0 to 1, if it has a default.
    #[must_use]
    pub fn default(&self) -> Option<f32> {
        self.default.map(|default| default as f32 / MILLION)
    }

    /// Returns its labels, which are none unless
    /// [`with_labels`](Self::with_labels) gave some.
    #[must_use]
    pub const fn labels(&self) -> &'static [&'static str] {
        self.labels
    }

    /// Adds it to `list`, as the engine adds each of a plugin's
    /// `CONTROLLERS`, and returns it there so that the rest of what it is
    /// can follow.
    ///
    /// A plugin uses it in [`Plugin::controllers`] to add a controller at
    /// run time in the words that `CONTROLLERS` uses.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::ListedController;
    /// use hapto_host::ci::Controllers;
    ///
    /// const MODE: ListedController =
    ///     ListedController::control_change(80, "Mode").with_labels(&["Soft", "Hard"]);
    /// let mut list = Controllers::new();
    /// MODE.add_to(&mut list).priority(3);
    /// let mode = list.get(0).ok_or("added")?;
    /// assert_eq!((mode.title(), mode.labels().len(), mode.priority()), ("Mode", 2, Some(3)));
    /// # Ok::<(), &str>(())
    /// ```
    pub fn add_to<'a>(&self, list: &'a mut Controllers) -> ControllerBuilder<'a> {
        let path = Pointer::new(self.group.unwrap_or_default(), self.title);
        let mut entry = list.push(self.title, self.message);
        entry.param_path(path.as_str());
        if let Some(default) = self.default() {
            entry.default_value(rest(default, self.steps));
        }
        if let Some(hint) = self.hint {
            entry.hint(hint);
        }
        if let Some(priority) = self.priority {
            entry.priority(priority);
        }
        if let Some(steps) = self.steps {
            entry.steps(steps);
        }
        add_labels(&mut entry, self.labels.iter().copied());
        entry
    }
}

/// Checks a plugin's [`Plugin::CONTROLLERS`], `controllers`, by the rules
/// that `CONTROLLERS` states, for a plugin that takes MIDI input if
/// `midi_input`, has a MIDI-CI identity if `midi_ci`, and ties `registered`
/// to its parameters.
///
/// # Panics
///
/// At the first mistake, with what to change.
pub(crate) const fn check_controllers(
    midi_input: bool,
    midi_ci: bool,
    controllers: &[ListedController],
    registered: &[RegisteredController],
) {
    if controllers.is_empty() {
        return;
    }
    if !midi_input {
        panic!(
            "a plugin reads its listed controllers from MIDI input: set the plugin's \
             `midi_input`, or list no `CONTROLLERS`"
        );
    }
    if !midi_ci {
        panic!(
            "MIDI-CI's controller lists serve a plugin's `CONTROLLERS`: give the plugin a \
             `MIDI_CI` identity, or list no `CONTROLLERS`"
        );
    }
    let mut place = 0;
    while place < controllers.len() {
        let message = controllers[place].message;
        let mut earlier = 0;
        while earlier < place {
            if overlap(controllers[earlier].message, message) {
                panic!(
                    "two of the plugin's `CONTROLLERS` are one message, or share a control \
                     change: name each once"
                );
            }
            earlier += 1;
        }
        if let ControllerMessage::Registered { bank, index } = message {
            let mut tied = 0;
            while tied < registered.len() {
                if registered[tied].bank() == bank && registered[tied].index() == index {
                    panic!(
                        "a registered controller in `CONTROLLERS` is also tied to a parameter \
                         in `registered_controllers`, which lists it and moves the parameter, \
                         so remove it from `CONTROLLERS` and read the parameter instead of \
                         the message"
                    );
                }
                tied += 1;
            }
        }
        place += 1;
    }
}

/// Returns whether `a` and `b` are one message, or two control changes that
/// share a number, which `==` can't say in a constant.
const fn overlap(a: ControllerMessage, b: ControllerMessage) -> bool {
    use ControllerMessage as M;
    match (a, b) {
        (M::ControlChange(a), M::ControlChange(b))
        | (M::PerNoteRegistered(a), M::PerNoteRegistered(b))
        | (M::PerNoteAssignable(a), M::PerNoteAssignable(b)) => a == b,
        (M::ControlChange(number), M::ControlChange14 { msb, lsb })
        | (M::ControlChange14 { msb, lsb }, M::ControlChange(number)) => {
            number == msb || number == lsb
        }
        // Each pair is a number below 32 and that number plus 32, so two
        // share a number only when they share the first.
        (M::ControlChange14 { msb, .. }, M::ControlChange14 { msb: other, .. }) => msb == other,
        (M::Registered { bank, index }, M::Registered { bank: b, index: c })
        | (M::Assignable { bank, index }, M::Assignable { bank: b, index: c }) => {
            bank == b && index == c
        }
        (M::ChannelPressure, M::ChannelPressure)
        | (M::PolyPressure, M::PolyPressure)
        | (M::PitchBend, M::PitchBend)
        | (M::PerNotePitchBend, M::PerNotePitchBend) => true,
        _ => false,
    }
}

/// Adds to `list` the controllers that plugin `P` declares: those of its
/// [`Plugin::CONTROLLERS`], then each registered controller that it ties to a
/// parameter in `set`, and then each per-note controller that it reads.
///
/// A tied controller is titled as its parameter is, with a path from the
/// parameter's group, and rests at the parameter's default. A bool is
/// `momentary` with 2 steps, a choice is `valueSelect` with its labels, and
/// any other parameter is `continuous`, with the steps of
/// [`listed_steps`] if it has them, the steps that the engine routes it by.
pub(crate) fn declared<P: Plugin>(set: &ParamSet, list: &mut Controllers) {
    for controller in P::CONTROLLERS {
        controller.add_to(list);
    }
    for tied in P::INFO.registered_controllers {
        if let Some(id) = set.id(tied.key()) {
            let decl = set.decl(id);
            add_tied(list, tied, decl.name, decl.group, &decl.kind, decl.default);
        }
    }
    for note in P::INFO.note_controllers {
        add_note_controller(list, note);
    }
}

/// Adds registered controller `tied` to `list`, titled `name` in `group` as
/// its parameter is, of `kind`, resting at `default` in real units.
fn add_tied(
    list: &mut Controllers,
    tied: &RegisteredController,
    name: &str,
    group: &str,
    kind: &Kind,
    default: f32,
) {
    let message = ControllerMessage::Registered {
        bank: tied.bank(),
        index: tied.index(),
    };
    let steps = listed_steps(kind);
    let normalized = kind.normalize(default);
    let rests_at = match steps {
        // The step that the default is, at its own value.
        Some(steps) => {
            let last = steps.saturating_sub(1);
            let step = (normalized * f64::from(last)).round() as u32;
            step_value(step.min(last), steps).unwrap_or_default()
        }
        None => bits(normalized),
    };
    let path = Pointer::new(group, name);
    let mut entry = list.push(name, message);
    entry.default_value(rests_at).param_path(path.as_str());
    if let Some(steps) = steps {
        entry.steps(steps);
    }
    match kind {
        Kind::Bool => {
            entry.hint(TypeHint::Momentary);
        }
        Kind::Choice(labels) => {
            entry.hint(TypeHint::ValueSelect);
            add_labels(&mut entry, labels.iter().copied());
        }
        _ => {
            entry.hint(TypeHint::Continuous);
        }
    }
}

/// Returns the steps that a parameter of `kind` takes when a controller moves
/// it, by the bins of MIDI 2.0's bit scaling: 2 for a bool, one for each of a
/// choice's labels, and those of a linear range whose steps run evenly to its
/// end, at most [`MOST_STEPS`]. It is `None` for any other parameter, which
/// takes the controller's 32 bits as its 0 to 1, because its steps would land
/// on other values than its own.
pub(crate) fn listed_steps(kind: &Kind) -> Option<u32> {
    let steps = kind.steps();
    match kind {
        Kind::Bool | Kind::Choice(_) => (steps >= 2).then_some(steps),
        Kind::Continuous(range) => {
            if !(2..=MOST_STEPS).contains(&steps) || range.skew_centre().is_some() {
                return None;
            }
            let span =
                (f64::from(range.end()) - f64::from(range.start())) / f64::from(range.interval());
            let last = f64::from(steps - 1);
            ((span - last).abs() <= 1e-6 * last).then_some(steps)
        }
    }
}

/// Limits each controller in `list` that a profile claims, while one of
/// `offers` is of that profile, to the channels that an offer of the
/// profile that is on reaches, and removes it while no such offer is on, as
/// the VST3 exporter lists a claimed controller. It allocates nothing.
pub(crate) fn limit_claimed(list: &mut Controllers, offers: &[Offer]) {
    let offered = |message: ControllerMessage| {
        claimant(message).filter(|&profile| offers.iter().any(|offer| claims::is(offer, profile)))
    };
    list.retain(|entry| match offered(entry.message()) {
        Some(profile) => offers
            .iter()
            .any(|offer| offer.on && claims::is(offer, profile)),
        None => true,
    });
    for place in 0..list.len() {
        let Some(profile) = list.get(place).and_then(|entry| offered(entry.message())) else {
            continue;
        };
        if let Some(mut entry) = list.edit(place) {
            claims::reached(offers, profile, |group, channels| {
                entry.only_on(group, channels);
            });
        }
    }
}

/// Returns the profile that claims `message`, if one does.
fn claimant(message: ControllerMessage) -> Option<hapto_ci::ProfileId> {
    match message {
        ControllerMessage::Registered { bank, index } => claims::registered(bank, index),
        ControllerMessage::PerNoteRegistered(number) => claims::note_controller(number),
        _ => None,
    }
}

/// Adds a per-note controller that the plugin reads to `list`.
fn add_note_controller(list: &mut Controllers, note: &NoteController) {
    let message = match note.address() {
        NoteAddress::Registered(number) => ControllerMessage::PerNoteRegistered(number),
        NoteAddress::Assignable(index) => ControllerMessage::PerNoteAssignable(index),
    };
    let mut entry = list.push(note.title(), message);
    entry.hint(TypeHint::Continuous);
    if let Some(default) = note.default() {
        entry.default_value(bits(f64::from(default)));
    }
}

/// Adds each of `labels` to `entry` at the value that selects it.
fn add_labels<'a>(
    entry: &mut ControllerBuilder<'_>,
    labels: impl ExactSizeIterator<Item = &'a str>,
) {
    let steps = u32::try_from(labels.len()).unwrap_or(u32::MAX);
    for (step, label) in (0..).zip(labels) {
        if let Some(value) = step_value(step, steps) {
            entry.label(value, label);
        }
    }
}

/// Returns the 32 bits that a controller resting at `default`, from 0 to 1,
/// rests at: those of the step whose share of the range holds it, for one
/// with `steps`, as MIDI 2.0's bit scaling selects a step, and otherwise
/// `default` as it is.
fn rest(default: f32, steps: Option<u32>) -> u32 {
    let Some(steps) = steps.filter(|&steps| steps > 0) else {
        return bits(f64::from(default));
    };
    // The cast saturates, and the step past the last is the last.
    let step = ((f64::from(default) * f64::from(steps)) as u32).min(steps.saturating_sub(1));
    step_value(step, steps).unwrap_or_default()
}

/// A controller's `paramPath`, written into room for the most bytes that
/// the lists allow, so that writing one allocates nothing.
struct Pointer {
    bytes: [u8; MAX_PATH],
    len: usize,
    /// Whether the whole path fitted.
    fits: bool,
}

impl Pointer {
    /// Returns the JSON Pointer of `title` in `group`, a `/`-separated path:
    /// `/` and each of the group's parts and the title, with `~` and a
    /// title's `/` escaped as JSON Pointer escapes them.
    fn new(group: &str, title: &str) -> Pointer {
        let mut path = Pointer {
            bytes: [0; MAX_PATH],
            len: 0,
            fits: true,
        };
        for part in group.split('/').filter(|part| !part.is_empty()) {
            path.push("/");
            part.chars().for_each(|char| path.escape(char, false));
        }
        path.push("/");
        title.chars().for_each(|char| path.escape(char, true));
        path
    }

    /// Adds `char`, with `~` escaped, and `/` too if `slash`.
    fn escape(&mut self, char: char, slash: bool) {
        match char {
            '~' => self.push("~0"),
            '/' if slash => self.push("~1"),
            _ => self.push(char.encode_utf8(&mut [0; 4])),
        }
    }

    /// Adds `text`, or marks the path as too long for it.
    fn push(&mut self, text: &str) {
        let end = self.len.saturating_add(text.len());
        match self.bytes.get_mut(self.len..end) {
            Some(room) if self.fits => {
                room.copy_from_slice(text.as_bytes());
                self.len = end;
            }
            _ => self.fits = false,
        }
    }

    /// Returns the path, which is empty for one past the 256 bytes that the
    /// lists allow.
    fn as_str(&self) -> &str {
        if !self.fits {
            return "";
        }
        self.bytes
            .get(..self.len)
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .unwrap_or_default()
    }
}

/// Returns `value`, from 0 to 1, as MIDI 2.0's 32 bits, with the centre at
/// `0x8000_0000`.
fn bits(value: f64) -> u32 {
    // The cast saturates, and the clamp keeps it from 0 to the most.
    (value.clamp(0.0, 1.0) * f64::from(u32::MAX)).round() as u32
}
