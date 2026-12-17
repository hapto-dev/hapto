//! The controllers that a plugin reads from its MIDI and names, which
//! MIDI-CI's controller lists serve, and the list that the engine fills from
//! a plugin's declarations.

#[cfg(doctest)]
mod refusals;

use hapto_ci::{ControllerMessage, Controllers, TypeHint, step_value};
use hapto_params::{Kind, ParamSet};

use crate::info::NoteAddress;
use crate::{NoteController, Plugin, RegisteredController};

/// A controller that a plugin reads from its MIDI, with what a DAW or a
/// keyboard shows for it, which the plugin names in
/// [`Plugin::CONTROLLERS`](crate::Plugin::CONTROLLERS).
///
/// A plugin with a MIDI-CI identity lists each one in MIDI-CI's controller
/// lists, beside the registered controllers that it ties to parameters and
/// the per-note controllers that it reads, which its
/// [`PluginInfo`](crate::PluginInfo) declares. A DAW that reads the lists can
/// name the controller, draw an automation lane for it, and give a knob of
/// its own to it. The declaration changes nothing else: the plugin still
/// reads the controller from its MIDI.
///
/// Each value is a position from 0 to 1, which the lists give as MIDI 2.0's
/// 32 bits.
///
/// # Examples
///
/// A piano names its pedals, its volume and one of its settings:
///
/// ```
/// use hapto_host::Controller;
///
/// const CONTROLLERS: &[Controller] = &[
///     Controller::control_change(64, "Sustain").momentary().with_priority(1).with_group("Pedals"),
///     Controller::control_change(7, "Volume").with_default(100.0 / 127.0).with_priority(2),
///     Controller::registered(0x41, 0x01, "Hammer hardness").with_default(0.5),
///     Controller::control_change(80, "Lid").with_labels(&["Closed", "Half", "Open"]),
/// ];
/// assert_eq!(CONTROLLERS[0].title(), "Sustain");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Controller {
    message: ControllerMessage,
    title: &'static str,
    /// The value it rests at, from 0 to 1, in millionths, so that equality
    /// is total.
    default: u32,
    steps: u32,
    labels: &'static [&'static str],
    hint: Option<TypeHint>,
    /// Its priority from 1 to 5, or 0 for none.
    priority: u8,
    group: &'static str,
}

/// The parts of a million in a default, which stores it as an integer.
const MILLION: f32 = 1_000_000.0;

impl Controller {
    /// Returns a controller that is `message`, titled `title`, resting at
    /// `default`, from 0 to 1.
    const fn new(message: ControllerMessage, title: &'static str, default: f32) -> Controller {
        if title.is_empty() {
            panic!("a controller needs a title for a DAW to show");
        }
        Controller {
            message,
            title,
            default: (default * MILLION) as u32,
            steps: 0,
            labels: &[],
            hint: None,
            priority: 0,
            group: "",
        }
    }

    /// Returns control change `number`, 0 to 127, titled `title`, resting at
    /// 0.
    ///
    /// # Panics
    ///
    /// If `number` is past 127 or `title` is empty. In a plugin's
    /// `CONTROLLERS` each panic is a compile error.
    pub const fn control_change(number: u8, title: &'static str) -> Controller {
        if number > 127 {
            panic!("a control change's number is from 0 to 127");
        }
        Controller::new(ControllerMessage::ControlChange(number), title, 0.0)
    }

    /// Returns the control change of 14 bits whose high half control change
    /// `msb` carries and whose low half `lsb` carries, such as 7 and 39,
    /// titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If either number is past 127, they are the same, or `title` is
    /// empty. In a plugin's `CONTROLLERS` each panic is a compile error.
    pub const fn control_change_14(msb: u8, lsb: u8, title: &'static str) -> Controller {
        if msb > 127 || lsb > 127 || msb == lsb {
            panic!("a control change of 14 bits takes two numbers from 0 to 127");
        }
        Controller::new(ControllerMessage::ControlChange14 { msb, lsb }, title, 0.0)
    }

    /// Returns registered controller `index` of `bank`, MIDI 1.0's RPN, which
    /// the plugin reads from its MIDI, titled `title`, resting at 0. One
    /// that the plugin ties to a parameter goes in its [`PluginInfo`]'s
    /// [`registered_controllers`][tied] instead.
    ///
    /// [`PluginInfo`]: crate::PluginInfo
    /// [tied]: crate::PluginInfo::registered_controllers
    ///
    /// # Panics
    ///
    /// If `bank` or `index` is past 127 or `title` is empty. In a plugin's
    /// `CONTROLLERS` each panic is a compile error.
    pub const fn registered(bank: u8, index: u8, title: &'static str) -> Controller {
        if bank > 127 || index > 127 {
            panic!("a registered controller's bank and index are each from 0 to 127");
        }
        Controller::new(ControllerMessage::Registered { bank, index }, title, 0.0)
    }

    /// Returns assignable controller `index` of `bank`, MIDI 1.0's NRPN,
    /// titled `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `bank` or `index` is past 127 or `title` is empty. In a plugin's
    /// `CONTROLLERS` each panic is a compile error.
    pub const fn assignable(bank: u8, index: u8, title: &'static str) -> Controller {
        if bank > 127 || index > 127 {
            panic!("an assignable controller's bank and index are each from 0 to 127");
        }
        Controller::new(ControllerMessage::Assignable { bank, index }, title, 0.0)
    }

    /// Returns channel pressure, titled `title`, resting at 0.
    pub const fn channel_pressure(title: &'static str) -> Controller {
        Controller::new(ControllerMessage::ChannelPressure, title, 0.0)
    }

    /// Returns poly pressure, a key's own, titled `title`, resting at 0.
    pub const fn poly_pressure(title: &'static str) -> Controller {
        Controller::new(ControllerMessage::PolyPressure, title, 0.0)
    }

    /// Returns pitch bend, titled `title`, resting at the centre.
    pub const fn pitch_bend(title: &'static str) -> Controller {
        Controller::new(ControllerMessage::PitchBend, title, 0.5)
    }

    /// Returns the same controller resting at `default`, from 0 to 1.
    ///
    /// # Panics
    ///
    /// If `default` isn't from 0 to 1. In a plugin's `CONTROLLERS` the panic
    /// is a compile error.
    #[must_use]
    pub const fn with_default(self, default: f32) -> Controller {
        if !(default >= 0.0 && default <= 1.0) {
            panic!("a controller rests at a value from 0 to 1");
        }
        Controller {
            default: (default * MILLION) as u32,
            ..self
        }
    }

    /// Returns the same controller taking `steps` values, spread over its
    /// range as MIDI 2.0's bit scaling spreads them.
    ///
    /// # Panics
    ///
    /// If `steps` is below 2. In a plugin's `CONTROLLERS` the panic is a
    /// compile error.
    #[must_use]
    pub const fn with_steps(self, steps: u32) -> Controller {
        if steps < 2 {
            panic!("a controller with steps takes at least 2");
        }
        Controller { steps, ..self }
    }

    /// Returns the same controller choosing one of `labels`, a step for
    /// each, which MIDI-CI's `CtrlMapList` lists at the value that selects
    /// it, and which a DAW shows as a menu.
    ///
    /// # Panics
    ///
    /// For fewer than 2 labels or an empty one. In a plugin's `CONTROLLERS`
    /// each panic is a compile error.
    #[must_use]
    pub const fn with_labels(self, labels: &'static [&'static str]) -> Controller {
        if labels.len() < 2 {
            panic!("a controller with labels takes at least 2");
        }
        let mut place = 0;
        while place < labels.len() {
            if labels[place].is_empty() {
                panic!("a controller's label can't be empty");
            }
            place += 1;
        }
        Controller {
            steps: labels.len() as u32,
            labels,
            hint: Some(TypeHint::ValueSelect),
            ..self
        }
    }

    /// Returns the same controller played as a switch whose value is on
    /// while it is on, such as a sustain pedal.
    #[must_use]
    pub const fn momentary(self) -> Controller {
        Controller {
            hint: Some(TypeHint::Momentary),
            ..self
        }
    }

    /// Returns the same controller played as a switch that turns the plugin's
    /// setting on and off again at each press.
    #[must_use]
    pub const fn toggle(self) -> Controller {
        Controller {
            hint: Some(TypeHint::Toggle),
            ..self
        }
    }

    /// Returns the same controller with `priority`, from 1, the most
    /// important, which a keyboard with few knobs gives its knobs to first,
    /// to 5, which a DAW hides.
    ///
    /// # Panics
    ///
    /// If `priority` isn't from 1 to 5. In a plugin's `CONTROLLERS` the panic
    /// is a compile error.
    #[must_use]
    pub const fn with_priority(self, priority: u8) -> Controller {
        if priority < 1 || priority > 5 {
            panic!("a controller's priority is from 1, the most important, to 5");
        }
        Controller { priority, ..self }
    }

    /// Returns the same controller in `group`, a `/`-separated path as a
    /// parameter's group is, such as `"Pedals"`, by which a DAW keeps
    /// related controllers together.
    #[must_use]
    pub const fn with_group(self, group: &'static str) -> Controller {
        Controller { group, ..self }
    }

    /// Returns the message that it is.
    pub const fn message(&self) -> ControllerMessage {
        self.message
    }

    /// Returns its title.
    pub const fn title(&self) -> &'static str {
        self.title
    }

    /// Returns the value it rests at, from 0 to 1.
    pub fn default(&self) -> f32 {
        self.default as f32 / MILLION
    }

    /// Returns its labels, which are none unless
    /// [`with_labels`](Self::with_labels) gave some.
    pub const fn labels(&self) -> &'static [&'static str] {
        self.labels
    }
}

/// Checks plugin `P`'s [`Plugin::CONTROLLERS`]: they need MIDI input, and
/// no two name one message, nor one of them a registered controller that
/// the plugin ties to a parameter.
///
/// # Panics
///
/// At the first mistake, with what to change.
pub(crate) const fn check_controllers(
    midi_input: bool,
    controllers: &[Controller],
    registered: &[RegisteredController],
) {
    if !controllers.is_empty() && !midi_input {
        panic!(
            "a plugin reads its controllers from MIDI input: set the plugin's `midi_input`, \
             or list no `CONTROLLERS`"
        );
    }
    let mut place = 0;
    while place < controllers.len() {
        let message = controllers[place].message;
        let mut earlier = 0;
        while earlier < place {
            if same(controllers[earlier].message, message) {
                panic!("two of the plugin's `CONTROLLERS` are one message: name each once");
            }
            earlier += 1;
        }
        if let ControllerMessage::Registered { bank, index } = message {
            let mut tied = 0;
            while tied < registered.len() {
                if registered[tied].bank() == bank && registered[tied].index() == index {
                    panic!(
                        "a registered controller in `CONTROLLERS` is tied to a parameter in \
                         `registered_controllers`, which lists it already: name it once"
                    );
                }
                tied += 1;
            }
        }
        place += 1;
    }
}

/// Returns whether `a` and `b` are one message, which `==` can't say in a
/// constant.
const fn same(a: ControllerMessage, b: ControllerMessage) -> bool {
    use ControllerMessage as M;
    match (a, b) {
        (M::ControlChange(a), M::ControlChange(b))
        | (M::PerNoteRegistered(a), M::PerNoteRegistered(b))
        | (M::PerNoteAssignable(a), M::PerNoteAssignable(b)) => a == b,
        (M::ControlChange14 { msb, lsb }, M::ControlChange14 { msb: b, lsb: c }) => {
            msb == b && lsb == c
        }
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
/// [`Plugin::CONTROLLERS`], each registered controller that it ties to a
/// parameter, titled, resting and stepped as the parameter in `set` is, and
/// each per-note controller that it reads, in that order.
pub(crate) fn declared<P: Plugin>(set: &ParamSet, list: &mut Controllers) {
    let mut path = String::new();
    for controller in P::CONTROLLERS {
        write_path(&mut path, controller.group, controller.title);
        let mut entry = list.push(controller.title, controller.message);
        entry
            .default_value(bits(f64::from(controller.default())))
            .param_path(&path);
        if let Some(hint) = controller.hint {
            entry.hint(hint);
        }
        if controller.priority > 0 {
            entry.priority(controller.priority);
        }
        if controller.steps > 0 {
            entry.steps(controller.steps);
        }
        add_labels(&mut entry, controller.labels.iter().copied());
    }
    for tied in P::INFO.registered_controllers {
        let Some(id) = set.id(tied.key()) else {
            continue;
        };
        let decl = set.decl(id);
        write_path(&mut path, decl.group, decl.name);
        let message = ControllerMessage::Registered {
            bank: tied.bank(),
            index: tied.index(),
        };
        let mut entry = list.push(decl.name, message);
        entry
            .default_value(bits(decl.kind.normalize(decl.default)))
            .param_path(&path);
        match decl.kind {
            Kind::Bool => {
                entry.steps(2).hint(TypeHint::Momentary);
            }
            Kind::Choice(labels) => {
                entry.steps(decl.kind.steps()).hint(TypeHint::ValueSelect);
                add_labels(&mut entry, labels.iter().copied());
            }
            Kind::Continuous(_) => {
                let steps = decl.kind.steps();
                if steps > 1 {
                    entry.steps(steps);
                }
                entry.hint(TypeHint::Continuous);
            }
        }
    }
    for note in P::INFO.note_controllers {
        add_note_controller(list, note);
    }
}

/// Adds a per-note controller that the plugin reads to `list`.
fn add_note_controller(list: &mut Controllers, note: &NoteController) {
    let message = match note.address() {
        NoteAddress::Registered(number) => ControllerMessage::PerNoteRegistered(number),
        NoteAddress::Assignable(index) => ControllerMessage::PerNoteAssignable(index),
    };
    list.push(note.title(), message)
        .default_value(bits(f64::from(note.default())))
        .hint(TypeHint::Continuous);
}

/// Adds each of `labels` to `entry` at the value that selects it.
fn add_labels<'a>(
    entry: &mut hapto_ci::ControllerBuilder<'_>,
    labels: impl ExactSizeIterator<Item = &'a str>,
) {
    let steps = u32::try_from(labels.len()).unwrap_or(u32::MAX);
    for (step, label) in (0..).zip(labels) {
        if let Some(value) = step_value(step, steps) {
            entry.label(value, label);
        }
    }
}

/// Writes into `path` the JSON Pointer of `title` in `group`, a
/// `/`-separated path: `/` and each of the group's parts and the title,
/// with `~` and a title's `/` escaped as JSON Pointer escapes them. It
/// leaves `path` empty past the 256 bytes that the lists allow.
fn write_path(path: &mut String, group: &str, title: &str) {
    path.clear();
    for part in group.split('/').filter(|part| !part.is_empty()) {
        path.push('/');
        path.push_str(&part.replace('~', "~0"));
    }
    path.push('/');
    path.push_str(&title.replace('~', "~0").replace('/', "~1"));
    if path.len() > 256 {
        path.clear();
    }
}

/// Returns `value`, from 0 to 1, as MIDI 2.0's 32 bits, with the centre at
/// `0x8000_0000`.
fn bits(value: f64) -> u32 {
    // The cast saturates, and the clamp keeps it from 0 to the most.
    (value.clamp(0.0, 1.0) * f64::from(u32::MAX)).round() as u32
}
