//! What the kernel says still waits to go out of a card's port, read from
//! the card's files in `/proc/asound`.

use std::fs::File;
use std::io::{Read, Seek};

use super::Listed;
use super::seq::Version;

/// The ports that the sequencer numbers for each of a card's MIDI devices.
const PORTS_PER_DEVICE: u8 = 32;
/// The most MIDI devices that a card has.
const DEVICES: u8 = 8;

/// The file that tells what waits at a card's port.
#[derive(Debug)]
pub(super) struct Backlog {
    file: File,
    /// The port's number among its device's outputs.
    output: u8,
    /// The file's text as last read, whose room the next read reuses.
    text: String,
}

impl Backlog {
    /// Opens the file of the card's port `listed`, or returns `None` for an
    /// app's port, for a virtual card's, whose file tells of other bytes, or
    /// where the system has no such file.
    pub(super) fn open(listed: &Listed) -> Option<Backlog> {
        let card = listed.card.filter(|_| listed.is_hardware)?;
        let (first, last, output) = match listed.version {
            Version::Legacy => {
                let device = listed.address.port / PORTS_PER_DEVICE;
                (device, device, listed.address.port % PORTS_PER_DEVICE)
            }
            // A MIDI 2.0 device's ports all go out of one output, that of the
            // card's device for packets.
            Version::UmpMidi1 | Version::UmpMidi2 => (0, DEVICES - 1, 0),
        };
        (first..=last).find_map(|device| {
            let file = File::open(format!("/proc/asound/card{card}/midi{device}")).ok()?;
            let mut backlog = Backlog {
                file,
                output,
                text: String::new(),
            };
            backlog.read()?;
            let packets = backlog.text.contains("\nType: UMP\n");
            (packets == (listed.version != Version::Legacy)).then_some(backlog)
        })
    }

    /// Returns how many bytes wait at the port now, or `None` if the file
    /// doesn't tell.
    pub(super) fn waiting(&mut self) -> Option<usize> {
        self.read()?;
        waiting(&self.text, self.output)
    }

    fn read(&mut self) -> Option<()> {
        self.text.clear();
        self.file.rewind().ok()?;
        self.file.read_to_string(&mut self.text).ok()?;
        Some(())
    }
}

/// Returns how many bytes wait at the output numbered `output` in `text`, a
/// MIDI device's file, or `None` if no one has it open.
fn waiting(text: &str, output: u8) -> Option<usize> {
    let title = format!("Output {output}");
    let mut fields = text
        .lines()
        .skip_while(|line| *line != title)
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .filter_map(|line| line.split_once(':'));
    let mut field = |name: &str| -> Option<usize> {
        let (_, value) = fields.find(|(field, _)| field.trim() == name)?;
        value.trim().parse().ok()
    };
    let size = field("Buffer size")?;
    size.checked_sub(field("Avail")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outputs_own_lines_tell_what_waits_there() {
        // As Linux 7.0 writes it, with the second of two outputs open.
        let text = "Keys\n\nType: Legacy\n\
            Output 0\n  Tx bytes     : 7\n\
            Output 1\n  Tx bytes     : 12\n  Owner PID    : 0\n  Mode         : native\n  \
            Buffer size  : 4096\n  Avail        : 3000\n\
            Input 0\n  Rx bytes     : 0\n  Buffer size  : 4096\n  Avail        : 1\n";
        assert_eq!(waiting(text, 1), Some(1096));
        assert_eq!(waiting(text, 0), None, "no one has it open");
        assert_eq!(waiting(text, 2), None, "there is none");
    }
}
