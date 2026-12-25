//! A choice's labels: a list written in the source, or a count and a function
//! that returns each one.

use std::borrow::Cow;
use std::fmt;

use crate::audio_thread;

/// The labels of a choice, one for each of its values, in index order.
///
/// [`new`](Self::new) takes a list written in the source.
/// [`from_fn`](Self::from_fn) takes a count and a function that returns the
/// label at an index, for a choice whose labels follow a rule, such as a
/// number of voices or a MIDI key. Both are `const`, so a declaration that
/// holds the labels stays a constant, and nothing is stored but the count and
/// a pointer.
///
/// Two are equal when they have the same labels in the same order, whichever
/// call made them. Comparing them or printing them with `Debug` calls the
/// function, so neither may happen on the audio thread.
///
/// # Examples
///
/// ```
/// use hapto_params::{Kind, Labels, ParamDecl};
///
/// const SHAPES: Labels = Labels::new(&["Sine", "Saw", "Square"]);
/// assert_eq!(SHAPES.len(), 3);
/// assert_eq!(SHAPES.get(1).as_deref(), Some("Saw"));
///
/// // "1 voice", "2 voices", and so on to "64 voices".
/// const VOICES: Labels = Labels::from_fn(64, |index| match index {
///     0 => "1 voice".to_owned(),
///     _ => format!("{} voices", index + 1),
/// });
/// const POLYPHONY: ParamDecl =
///     ParamDecl::new("voices", "Voices", Kind::Choice(VOICES), 7.0);
/// assert_eq!(POLYPHONY.format_real(7.0), "8 voices");
/// assert_eq!(POLYPHONY.parse_real("64 voices", 7.0), Some(63.0));
/// ```
#[derive(Clone, Copy)]
pub struct Labels {
    /// The number of labels, kept outside `source` because the audio thread
    /// reads it at each host write. A `u32` converts to a float in fewer
    /// instructions than a `usize` does.
    count: u32,
    source: Source,
}

/// The most labels a choice can have. It stores its index as an `f32`, which
/// can't hold every whole number past this one.
const MOST: usize = 1 << 24;

/// Returns `count` as [`Labels`] keeps it.
const fn counted(count: usize) -> u32 {
    assert!(count <= MOST, "a choice has at most 16,777,216 labels");
    count as u32
}

#[derive(Clone, Copy)]
enum Source {
    List(&'static [&'static str]),
    Function(fn(usize) -> String),
}

impl Labels {
    /// Takes the labels as a list, in index order.
    ///
    /// # Panics
    ///
    /// When there are more than 16,777,216 labels, as
    /// [`from_fn`](Self::from_fn) does.
    pub const fn new(labels: &'static [&'static str]) -> Labels {
        Labels {
            count: counted(labels.len()),
            source: Source::List(labels),
        }
    }

    /// Makes `count` labels. `label` returns the one at each index from 0.
    ///
    /// - **The same text each time.** Hapto calls `label` whenever a host or
    ///   the page needs a text, and a host may keep what it read. So `label`
    ///   must return the same text for an index at every call, and must not
    ///   read the plugin's state. The page's labels are written when the page
    ///   is built, so the text can't depend on the computer or its language
    ///   either.
    /// - **The rules.** A label can't be empty, have whitespace at an end, or
    ///   equal another label when ASCII case is ignored.
    ///   [`ParamSetBuilder::add`](crate::ParamSetBuilder::add) calls `label`
    ///   once for each index and refuses labels that break one.
    ///   [`ChoiceDecl::checked`](crate::ChoiceDecl::checked) checks only the
    ///   count, because a constant can't call a function pointer.
    /// - **Panics.** A panic in `label` reaches the call that asked for the
    ///   text, as a panic in [`ParamDecl::with_format`]'s function does.
    ///   Building a set asks for every label, so the set can't be built when
    ///   `label` panics for any index.
    ///
    /// Thread: `label` runs on any thread but audio, and on several at once.
    ///
    /// # Panics
    ///
    /// When `count` is more than 16,777,216. A choice stores its index as an
    /// `f32`, which can't hold every whole number past that. In a constant
    /// this is a compile error.
    ///
    /// [`ParamDecl::with_format`]: crate::ParamDecl::with_format
    ///
    /// # Examples
    ///
    /// A choice of one of MIDI's channels, or all of them:
    ///
    /// ```
    /// use hapto_params::{Choices, Labels};
    ///
    /// /// The channel to play, from 0, or `None` for all 16.
    /// #[derive(Debug, Clone, Copy, PartialEq)]
    /// struct Listen(Option<u8>);
    ///
    /// impl Choices for Listen {
    ///     const LABELS: Labels = Labels::from_fn(17, |index| match index {
    ///         0 => "All".to_owned(),
    ///         channel => format!("Channel {channel}"),
    ///     });
    ///
    ///     fn from_index(index: usize) -> Self {
    ///         Listen(index.checked_sub(1).map(|channel| channel.min(15) as u8))
    ///     }
    ///
    ///     fn index(self) -> usize {
    ///         self.0.map_or(0, |channel| usize::from(channel) + 1)
    ///     }
    /// }
    ///
    /// assert_eq!(Listen::LABELS.iter().next_back().as_deref(), Some("Channel 16"));
    /// assert_eq!(Listen::from_index(10), Listen(Some(9)));
    /// ```
    pub const fn from_fn(count: usize, label: fn(usize) -> String) -> Labels {
        Labels {
            count: counted(count),
            source: Source::Function(label),
        }
    }

    /// Returns the number of labels. It calls no function, so it is safe on
    /// the audio thread.
    pub const fn len(self) -> usize {
        self.count as usize
    }

    /// Returns whether there are no labels. A set refuses a choice with fewer
    /// than two.
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }

    /// Returns the label at `index`, or `None` past the last.
    ///
    /// Thread: any but audio.
    ///
    /// # Panics
    ///
    /// When [`from_fn`](Self::from_fn)'s function panics, and in a debug
    /// build when it would be called on a thread that
    /// [`audio_thread::enter`] marks.
    pub fn get(self, index: usize) -> Option<Cow<'static, str>> {
        if index >= self.len() {
            return None;
        }
        match self.source {
            Source::List(labels) => labels.get(index).copied().map(Cow::Borrowed),
            Source::Function(label) => {
                audio_thread::assert_not_here("a choice's label function");
                Some(Cow::Owned(label(index)))
            }
        }
    }

    /// Returns the labels in index order.
    ///
    /// Thread: any but audio.
    ///
    /// # Panics
    ///
    /// As [`get`](Self::get) does, when the iterator reaches the label.
    pub fn iter(self) -> impl DoubleEndedIterator<Item = Cow<'static, str>> + ExactSizeIterator {
        (0..self.len()).map(move |index| self.get(index).unwrap_or_default())
    }

    /// Returns the list, or `None` when a function gives the labels.
    pub(crate) const fn list(self) -> Option<&'static [&'static str]> {
        match self.source {
            Source::List(labels) => Some(labels),
            Source::Function(_) => None,
        }
    }
}

impl PartialEq for Labels {
    fn eq(&self, other: &Self) -> bool {
        self.count == other.count && self.iter().eq(other.iter())
    }
}

impl Eq for Labels {}

impl fmt::Debug for Labels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}
