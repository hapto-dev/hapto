//! The programs that a device lists for `ProgramList`, in a list that keeps
//! its entries' strings from one read to the next.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// A program's bank and number, as bank select and Program Change send them:
/// a bank of 14 bits and a program of 7, each counted from 0.
///
/// `ProgramList` and `ChannelList` write it as `bankPC`, the bank's high
/// half, its low half and the program.
///
/// # Examples
///
/// ```
/// use hapto_ci::BankPc;
///
/// // Bank 130 is bank select's high half 1 and low half 2.
/// let strings = BankPc::new(130, 48).ok_or("past 7 or 14 bits")?;
/// assert_eq!(strings.to_array(), [1, 2, 48]);
/// // Program Change carries 7 bits.
/// assert_eq!(BankPc::new(0, 128), None);
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BankPc {
    bank: u16,
    program: u8,
}

impl BankPc {
    /// Returns the program `program`, 0 to 127, in `bank`, 0 to 16,383, or
    /// `None` past either.
    #[must_use]
    pub const fn new(bank: u16, program: u8) -> Option<BankPc> {
        if bank < 1 << 14 && program < 1 << 7 {
            Some(BankPc { bank, program })
        } else {
            None
        }
    }

    /// Returns the bank: bank select's high half times 128, plus its low
    /// half.
    #[must_use]
    pub const fn bank(self) -> u16 {
        self.bank
    }

    /// Returns the program that Program Change sends.
    #[must_use]
    pub const fn program(self) -> u8 {
        self.program
    }

    /// Returns bank select's high half, its low half and the program, as
    /// `bankPC` lists them.
    #[must_use]
    pub const fn to_array(self) -> [u8; 3] {
        [
            (self.bank >> 7) as u8 & 0x7F,
            self.bank as u8 & 0x7F,
            self.program,
        ]
    }
}

/// One program of a device's [`Programs`]: its title, its bank and number,
/// and its categories.
///
/// [`Programs::push`] writes it, and [`Programs::get`] and
/// [`Programs::iter`] read it.
///
/// # Examples
///
/// ```
/// use hapto_ci::{BankPc, Programs};
///
/// let mut programs = Programs::new();
/// programs.push("Warm pad", BankPc::new(0, 4).ok_or("7 bits")?, &["SynPad"]);
/// let pad = programs.get(0).ok_or("listed")?;
/// assert_eq!((pad.title(), pad.categories()), ("Warm pad", &["SynPad".to_owned()][..]));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Default)]
pub struct Program {
    title: String,
    bank_pc: BankPc,
    /// Room for the categories, of which the first `in_use` are the
    /// program's, so a later program in this slot reuses the strings.
    categories: Vec<String>,
    in_use: usize,
}

impl Program {
    /// Returns its title, which a person reads.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns the bank and the program that select it.
    #[must_use]
    pub const fn bank_pc(&self) -> BankPc {
        self.bank_pc
    }

    /// Returns its categories, such as `Piano` or `SynPad`, which
    /// `ProgramList` lists as its `category`.
    #[must_use]
    pub fn categories(&self) -> &[String] {
        self.categories.get(..self.in_use).unwrap_or_default()
    }

    /// Writes `title`, `bank_pc` and `categories` over what the program
    /// held, into the strings that it has.
    fn write(&mut self, title: &str, bank_pc: BankPc, categories: &[&str]) {
        self.title.clear();
        self.title.push_str(title);
        self.bank_pc = bank_pc;
        for (index, category) in categories.iter().enumerate() {
            match self.categories.get_mut(index) {
                Some(slot) => {
                    slot.clear();
                    slot.push_str(category);
                }
                None => self.categories.push(String::from(*category)),
            }
        }
        self.in_use = categories.len();
    }
}

impl PartialEq for Program {
    fn eq(&self, other: &Program) -> bool {
        self.title == other.title
            && self.bank_pc == other.bank_pc
            && self.categories() == other.categories()
    }
}

impl Eq for Program {}

impl fmt::Debug for Program {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Program")
            .field("title", &self.title)
            .field("bank_pc", &self.bank_pc)
            .field("categories", &self.categories())
            .finish()
    }
}

/// The programs that a device lists, in order, which the responder serves as
/// `ProgramList` and which [`Device::programs`](crate::Device::programs)
/// writes.
///
/// The list keeps each entry's strings after [`clear`](Self::clear), and
/// [`push`](Self::push) writes into them. So a device that writes the same
/// programs again allocates nothing, which lets the responder read the list
/// at each tick while an initiator subscribes to it.
///
/// `ProgramList` lists the programs as one collection, whose `resId` is
/// `programs`. While the device lists at least one program, `ResourceList`
/// lists `ProgramList`, and `ChannelList` has an entry for the device in
/// MIDI's Mode 1, Omni On, that links to it.
///
/// # Examples
///
/// A synth lists each of its patches as a program of bank 0:
///
/// ```
/// use hapto_ci::{BankPc, Programs};
///
/// let patches = [("Init", "Other"), ("Pluck", "SynComp"), ("Warm pad", "SynPad")];
/// let mut programs = Programs::new();
/// for (place, (name, category)) in (0u8..).zip(patches) {
///     programs.push(name, BankPc::new(0, place).ok_or("7 bits")?, &[category]);
/// }
/// assert_eq!(programs.len(), 3);
/// assert_eq!(programs.get(2).map(|program| program.bank_pc().to_array()), Some([0, 0, 2]));
///
/// // The next read writes into the strings that the list kept.
/// programs.clear();
/// programs.push("Init", BankPc::default(), &[]);
/// assert_eq!(programs.len(), 1);
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Default)]
pub struct Programs {
    /// Room for the programs, of which the first `len` are listed.
    entries: Vec<Program>,
    len: usize,
}

impl Programs {
    /// Returns an empty list.
    #[must_use]
    pub const fn new() -> Programs {
        Programs {
            entries: Vec::new(),
            len: 0,
        }
    }

    /// Adds a program after the others, with its `title`, the bank and the
    /// program that select it, and its `categories`, which may be none.
    ///
    /// The list writes it into the strings of an entry that it kept, so it
    /// allocates only when a string or the list grows.
    pub fn push(&mut self, title: &str, bank_pc: BankPc, categories: &[&str]) {
        match self.entries.get_mut(self.len) {
            Some(entry) => entry.write(title, bank_pc, categories),
            None => {
                let mut entry = Program::default();
                entry.write(title, bank_pc, categories);
                self.entries.push(entry);
            }
        }
        self.len = self.len.saturating_add(1);
    }

    /// Removes every program, and keeps their strings for the next ones.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Returns how many programs it lists.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns whether it lists no program.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns the program at `index`, counted from 0.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Program> {
        self.as_slice().get(index)
    }

    /// Returns the programs in order.
    #[must_use]
    pub fn as_slice(&self) -> &[Program] {
        self.entries.get(..self.len).unwrap_or_default()
    }

    /// Returns an iterator over the programs in order.
    pub fn iter(&self) -> core::slice::Iter<'_, Program> {
        self.as_slice().iter()
    }
}

impl<'a> IntoIterator for &'a Programs {
    type Item = &'a Program;
    type IntoIter = core::slice::Iter<'a, Program>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl PartialEq for Programs {
    fn eq(&self, other: &Programs) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for Programs {}

impl fmt::Debug for Programs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}
