//! The programs that a device lists for `ProgramList`, in a list that keeps
//! its entries' strings from one read to the next.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// The title of a program that was given an empty one, because
/// `ProgramList` can't serve an empty title (the common rules for Property
/// Exchange, section 8.3).
const UNNAMED: &str = "Unnamed";

/// A program's bank and number, as bank select and Program Change send them:
/// a bank of 14 bits and a program of 7, each counted from 0.
///
/// `ProgramList` and `ChannelList` write it as `bankPC`, the bank's high
/// half, its low half and the program. A keyboard's display usually counts
/// programs from 1, so the program that it shows as 1 is program 0 here.
///
/// # Examples
///
/// ```
/// use hapto_ci::BankPc;
///
/// // Bank 130 is bank select's high half 1 and low half 2.
/// let pad = BankPc::new(130, 48).ok_or("past 7 or 14 bits")?;
/// assert_eq!(pad.to_array(), [1, 2, 48]);
/// // Program Change carries 7 bits.
/// assert_eq!(BankPc::new(0, 128), None);
/// // Place 200 of a list, counted from 0, is program 72 of bank 1.
/// assert_eq!(BankPc::from_place(200), BankPc::new(1, 72));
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

    /// Returns the program at `place` of a list that fills each bank's 128
    /// programs in turn: program `place % 128` of bank `place / 128`. Past
    /// the last bank's last program it returns `None`.
    ///
    /// It numbers a list's programs as hapto-host numbers factory presets
    /// that name no program of their own.
    #[must_use]
    pub const fn from_place(place: usize) -> Option<BankPc> {
        let bank = place / 128;
        if bank < 1 << 14 {
            Some(BankPc {
                bank: bank as u16,
                program: (place % 128) as u8,
            })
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

/// Strings that keep their room: the first `len` are in use, and the rest
/// wait for the next ones.
#[derive(Clone, Default)]
struct Strings {
    room: Vec<String>,
    len: usize,
}

impl Strings {
    /// Returns the strings in use.
    fn as_slice(&self) -> &[String] {
        self.room.get(..self.len).unwrap_or_default()
    }

    /// Adds `text` after the others, into a kept string if there is one.
    fn push(&mut self, text: &str) {
        match self.room.get_mut(self.len) {
            Some(slot) => {
                slot.clear();
                slot.push_str(text);
            }
            None => self.room.push(String::from(text)),
        }
        self.len = self.len.saturating_add(1);
    }

    /// Removes every string, and keeps them for the next ones.
    fn clear(&mut self) {
        self.len = 0;
    }
}

/// One program of a device's [`Programs`]: its title, its bank and number,
/// its categories and its tags.
///
/// [`Programs::push`] adds it, and [`Programs::get`] and [`Programs::iter`]
/// read it.
///
/// # Examples
///
/// ```
/// use hapto_ci::{BankPc, Programs};
///
/// let mut programs = Programs::new();
/// let bank_pc = BankPc::new(0, 4).ok_or("7 bits")?;
/// programs.push("Warm pad", bank_pc).category("SynPad").tag("Warm");
/// let pad = programs.get(0).ok_or("listed")?;
/// assert_eq!(pad.title(), "Warm pad");
/// assert_eq!((pad.categories(), pad.tags()), (&["SynPad".to_owned()][..], &["Warm".to_owned()][..]));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Default)]
pub struct ProgramEntry {
    title: String,
    bank_pc: BankPc,
    categories: Strings,
    tags: Strings,
}

impl ProgramEntry {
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
        self.categories.as_slice()
    }

    /// Returns its tags, the words that a person may search by, which
    /// `ProgramList` lists as its `tags`.
    #[must_use]
    pub fn tags(&self) -> &[String] {
        self.tags.as_slice()
    }

    /// Writes `title` and `bank_pc` over what the entry held, without its
    /// categories and tags, into the strings that it has.
    fn write(&mut self, title: &str, bank_pc: BankPc) {
        self.title.clear();
        self.title
            .push_str(if title.is_empty() { UNNAMED } else { title });
        self.bank_pc = bank_pc;
        self.categories.clear();
        self.tags.clear();
    }
}

impl PartialEq for ProgramEntry {
    fn eq(&self, other: &ProgramEntry) -> bool {
        self.title == other.title
            && self.bank_pc == other.bank_pc
            && self.categories() == other.categories()
            && self.tags() == other.tags()
    }
}

impl Eq for ProgramEntry {}

impl fmt::Debug for ProgramEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProgramEntry")
            .field("title", &self.title)
            .field("bank_pc", &self.bank_pc)
            .field("categories", &self.categories())
            .field("tags", &self.tags())
            .finish()
    }
}

/// The program that [`Programs::push`] added, to which its categories and
/// tags follow.
///
/// Each method writes into the strings that the list kept, and an empty
/// category or tag adds nothing, because `ProgramList` can't serve an empty
/// one (its published schema).
///
/// # Examples
///
/// A sampler adds the categories that it read from an instrument's file:
///
/// ```
/// use hapto_ci::{BankPc, Programs};
///
/// let categories = vec!["Piano".to_owned(), String::new(), "Sampled".to_owned()];
/// let mut programs = Programs::new();
/// let mut grand = programs.push("Grand", BankPc::default());
/// for category in &categories {
///     grand.category(category);
/// }
/// let listed = programs.get(0).map(|program| program.categories().len());
/// assert_eq!(listed, Some(2));
/// ```
#[derive(Debug)]
pub struct ProgramBuilder<'a> {
    entry: Option<&'a mut ProgramEntry>,
}

impl ProgramBuilder<'_> {
    /// Adds `category`, such as `Piano` or `SynPad`, to the program.
    pub fn category(&mut self, category: &str) -> &mut Self {
        if let (Some(entry), false) = (&mut self.entry, category.is_empty()) {
            entry.categories.push(category);
        }
        self
    }

    /// Adds `tag`, a word that a person may search by, such as `Warm`, to
    /// the program.
    pub fn tag(&mut self, tag: &str) -> &mut Self {
        if let (Some(entry), false) = (&mut self.entry, tag.is_empty()) {
            entry.tags.push(tag);
        }
        self
    }
}

/// The programs that a device lists, in order, and the one that it plays
/// now, which [`Device::programs`](crate::Device::programs) writes.
///
/// The list keeps each entry's strings after [`clear`](Self::clear), and
/// [`push`](Self::push) writes into them. So a device that writes the same
/// programs again allocates nothing, and the responder can read the list at
/// each tick while an initiator subscribes to it.
///
/// # Examples
///
/// A synth lists each of its patches as a program of bank 0, and plays the
/// second:
///
/// ```
/// use hapto_ci::{BankPc, Programs};
///
/// let patches = [("Init", "Other"), ("Pluck", "SynComp"), ("Warm pad", "SynPad")];
/// let mut programs = Programs::new();
/// for (place, (name, category)) in patches.into_iter().enumerate() {
///     let bank_pc = BankPc::from_place(place).ok_or("past the last bank")?;
///     programs.push(name, bank_pc).category(category);
/// }
/// programs.set_current(1);
/// assert_eq!(programs.len(), 3);
/// assert_eq!(programs.current_entry().map(|program| program.title()), Some("Pluck"));
/// assert_eq!(programs.place_of(BankPc::new(0, 2).ok_or("7 bits")?), Some(2));
///
/// // The next read writes into the strings that the list kept.
/// programs.clear();
/// programs.push("Init", BankPc::default());
/// assert_eq!((programs.len(), programs.current()), (1, None));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Default)]
pub struct Programs {
    /// Room for the programs, of which the first `len` are listed.
    entries: Vec<ProgramEntry>,
    len: usize,
    current: Option<usize>,
}

impl Programs {
    /// Returns an empty list.
    #[must_use]
    pub const fn new() -> Programs {
        Programs {
            entries: Vec::new(),
            len: 0,
            current: None,
        }
    }

    /// Adds a program after the others, with its `title` and the bank and
    /// the program that select it, and returns it so that its categories and
    /// tags can follow.
    ///
    /// An empty title becomes "Unnamed", because `ProgramList` can't serve
    /// an empty one. The list writes the program into the strings of an
    /// entry that it kept, so it allocates only when a string or the list
    /// grows.
    pub fn push(&mut self, title: &str, bank_pc: impl Into<BankPc>) -> ProgramBuilder<'_> {
        let bank_pc = bank_pc.into();
        let place = self.len;
        match self.entries.get_mut(place) {
            Some(entry) => entry.write(title, bank_pc),
            None => {
                let mut entry = ProgramEntry::default();
                entry.write(title, bank_pc);
                self.entries.push(entry);
            }
        }
        self.len = place.saturating_add(1);
        ProgramBuilder {
            entry: self.entries.get_mut(place),
        }
    }

    /// Makes the program at `place`, counted from 0, the one that the device
    /// plays now, which `ChannelList` names.
    ///
    /// A place past the list when the device's
    /// [`programs`](crate::Device::programs) returns counts as none.
    pub fn set_current(&mut self, place: usize) {
        self.current = Some(place);
    }

    /// Returns the place of the program that the device plays now, or
    /// `None` when it plays none of them.
    #[must_use]
    pub fn current(&self) -> Option<usize> {
        self.current.filter(|&place| place < self.len)
    }

    /// Returns the program that the device plays now, if any.
    #[must_use]
    pub fn current_entry(&self) -> Option<&ProgramEntry> {
        self.current().and_then(|place| self.get(place))
    }

    /// Returns the place of the first program that `bank_pc` selects.
    #[must_use]
    pub fn place_of(&self, bank_pc: BankPc) -> Option<usize> {
        self.iter().position(|program| program.bank_pc == bank_pc)
    }

    /// Removes every program and the current one, and keeps the programs'
    /// strings for the next ones.
    pub fn clear(&mut self) {
        self.len = 0;
        self.current = None;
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

    /// Returns the program at `place`, counted from 0.
    #[must_use]
    pub fn get(&self, place: usize) -> Option<&ProgramEntry> {
        self.as_slice().get(place)
    }

    /// Returns the programs in order.
    #[must_use]
    pub fn as_slice(&self) -> &[ProgramEntry] {
        self.entries.get(..self.len).unwrap_or_default()
    }

    /// Returns an iterator over the programs in order.
    pub fn iter(&self) -> core::slice::Iter<'_, ProgramEntry> {
        self.as_slice().iter()
    }

    /// Writes what `other` lists over what this list held, into the strings
    /// that it kept, so it allocates only where `other` needs more room.
    pub(crate) fn copy_from(&mut self, other: &Programs) {
        self.clear();
        for program in other {
            let mut copy = self.push(program.title(), program.bank_pc());
            for category in program.categories() {
                copy.category(category);
            }
            for tag in program.tags() {
                copy.tag(tag);
            }
        }
        self.current = other.current();
    }
}

impl<'a> IntoIterator for &'a Programs {
    type Item = &'a ProgramEntry;
    type IntoIter = core::slice::Iter<'a, ProgramEntry>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl PartialEq for Programs {
    fn eq(&self, other: &Programs) -> bool {
        self.as_slice() == other.as_slice() && self.current() == other.current()
    }
}

impl Eq for Programs {}

impl fmt::Debug for Programs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Programs")
            .field("entries", &self.as_slice())
            .field("current", &self.current())
            .finish()
    }
}
