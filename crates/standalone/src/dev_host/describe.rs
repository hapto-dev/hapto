//! How the settings window's Activity log describes a MIDI packet, in the
//! columns of Windows MIDI Services' monitor.

#[cfg(test)]
mod tests;

use hapto_host::midi::{Channel, Group, Key, Program};
use hapto_ump::{
    ChannelMessage, ChannelVoice, MessageType, Midi1Message, Midi1Voice, SysEx7, SysExForm,
};

/// A label and a value of a message, such as `("Velocity", "100")`.
type Fields = Vec<(&'static str, String)>;

/// A MIDI packet as the Activity log shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Described {
    /// The packet's words in hex, as many as its type has.
    pub(crate) data: String,
    /// Its group, shown as 1 to 16, where it has one.
    pub(crate) group: Option<String>,
    /// Its channel, shown as 1 to 16, where it has one.
    pub(crate) channel: Option<String>,
    /// What kind of message it is.
    pub(crate) kind: String,
    /// What it holds, each a label and a value.
    pub(crate) fields: Fields,
}

/// Returns how the Activity log shows the packet `words`.
pub(crate) fn describe(words: [u32; 4]) -> Described {
    let [first, ..] = words;
    let kind = MessageType::of(first);
    let data = words
        .iter()
        .take(kind.words().max(1))
        .map(|word| format!("{word:08X}"))
        .collect::<Vec<_>>()
        .join(" ");
    let group = kind
        .has_group()
        .then(|| Group::from_wire(nibble(first, 24)).to_string());
    let (channel, kind, fields) = if let Some(voice) = Midi1Voice::decode(words) {
        let (name, fields) = midi_1(voice.message);
        (Some(voice.channel), format!("MIDI 1.0 {name}"), fields)
    } else if let Some(voice) = ChannelVoice::decode(words) {
        let (name, fields) = midi_2(voice.message);
        (Some(voice.channel), format!("MIDI 2.0 {name}"), fields)
    } else if let Some(packet) = SysEx7::decode(words) {
        let form = match packet.form {
            SysExForm::Complete => "Complete",
            SysExForm::Start => "Start",
            SysExForm::Continue => "Continue",
            SysExForm::End => "End",
        };
        let bytes = packet
            .data()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        (None, format!("SysEx7 {form}"), vec![("Bytes", bytes)])
    } else if kind == MessageType::SYSTEM {
        let status = (first >> 16) & 0xFF;
        let fields = vec![("Status", format!("{status:02X}"))];
        (None, "System".to_owned(), fields)
    } else if kind == MessageType::UTILITY {
        (None, "Utility".to_owned(), Vec::new())
    } else {
        (None, format!("Message Type {:X}", kind.get()), Vec::new())
    };
    Described {
        data,
        group,
        channel: channel.map(|channel| Channel::from_wire(channel).to_string()),
        kind,
        fields,
    }
}

/// Returns the name and the fields of a MIDI 1.0 channel voice message.
fn midi_1(message: Midi1Message) -> (&'static str, Fields) {
    match message {
        Midi1Message::NoteOn { note, velocity } => ("Note On", on_key(note, "Velocity", velocity)),
        Midi1Message::NoteOff { note, velocity } => {
            ("Note Off", on_key(note, "Velocity", velocity))
        }
        Midi1Message::PolyPressure { note, value } => {
            ("Poly Pressure", on_key(note, "Pressure", value))
        }
        Midi1Message::ControlChange { controller, value } => {
            ("Control Change", controller_value(controller, value))
        }
        Midi1Message::ProgramChange { program } => ("Program Change", program_number(program)),
        Midi1Message::ChannelPressure { value } => ("Channel Pressure", one("Pressure", value)),
        Midi1Message::PitchBend { value } => ("Pitch Bend", one("Bend", value)),
        _ => ("Channel Voice", Vec::new()),
    }
}

/// Returns the name and the fields of a MIDI 2.0 channel voice message.
fn midi_2(message: ChannelMessage) -> (&'static str, Fields) {
    match message {
        ChannelMessage::NoteOn { note, velocity, .. } => {
            ("Note On", on_key(note, "Velocity", velocity))
        }
        ChannelMessage::NoteOff { note, velocity, .. } => {
            ("Note Off", on_key(note, "Velocity", velocity))
        }
        ChannelMessage::PolyPressure { note, value } => {
            ("Poly Pressure", on_key(note, "Pressure", value))
        }
        ChannelMessage::ControlChange { controller, value } => {
            ("Control Change", controller_value(controller, value))
        }
        ChannelMessage::ProgramChange { program, .. } => {
            ("Program Change", program_number(program))
        }
        ChannelMessage::ChannelPressure { value } => ("Channel Pressure", one("Pressure", value)),
        ChannelMessage::PitchBend { value } => ("Pitch Bend", one("Bend", value)),
        ChannelMessage::RegisteredController { bank, index, value } => (
            "Registered Controller",
            bank_index_value(bank, index, value),
        ),
        ChannelMessage::AssignableController { bank, index, value } => (
            "Assignable Controller",
            bank_index_value(bank, index, value),
        ),
        ChannelMessage::PerNotePitchBend { note, value } => {
            ("Per-Note Pitch Bend", on_key(note, "Bend", value))
        }
        _ => ("Channel Voice", Vec::new()),
    }
}

/// Returns the fields of a message on a key: the key's number and name, then
/// a value under `label`.
fn on_key(note: u8, label: &'static str, value: impl ToString) -> Fields {
    let key = format!("{note} ({})", Key::from_wire(note));
    vec![("Note", key), (label, value.to_string())]
}

fn controller_value(controller: u8, value: impl ToString) -> Fields {
    vec![
        ("Controller", controller.to_string()),
        ("Value", value.to_string()),
    ]
}

/// Returns a program change's field, with the program counted from 1.
fn program_number(program: u8) -> Fields {
    one("Program", Program::from_wire(program))
}

fn bank_index_value(bank: u8, index: u8, value: u32) -> Fields {
    vec![
        ("Bank", bank.to_string()),
        ("Index", index.to_string()),
        ("Value", value.to_string()),
    ]
}

fn one(label: &'static str, value: impl ToString) -> Fields {
    vec![(label, value.to_string())]
}

/// Returns the four bits of `word` that start `shift` bits up.
fn nibble(word: u32, shift: u32) -> u8 {
    u8::try_from((word >> shift) & 0xF).unwrap_or(0)
}
