//! The orchestral articulations that a receiver plays, as the Orchestral
//! Articulation Profile declares them.

/// A classification of orchestral articulation, which a note-on carries as
/// its attribute type, from 0x10 to 0x1F.
///
/// The Orchestral Articulation Profile names eight, and leaves six to a
/// manufacturer's or a library's own sounds. Types 0x18 and 0x19 are reserved.
///
/// # Examples
///
/// ```
/// use hapto_midi::Classification;
///
/// assert_eq!(Classification::SHORTS.attribute_type(), 0x11);
/// assert_eq!(Classification::custom(1).attribute_type(), 0x1A);
/// assert_eq!(Classification::from_attribute_type(0x18), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Classification(u8);

impl Classification {
    /// Core sounds, the sustains and strikes (0x10).
    pub const CORE: Classification = Classification(0x10);
    /// Staccatos and shorts (0x11).
    pub const SHORTS: Classification = Classification(0x11);
    /// Same-note trills, repeats and tremolo (0x12).
    pub const SAME_NOTE_TRILLS: Classification = Classification(0x12);
    /// Intervallic trills and tremolo (0x13).
    pub const INTERVALLIC_TRILLS: Classification = Classification(0x13);
    /// Additional sustained colours (0x14).
    pub const ADDITIONAL_COLOURS: Classification = Classification(0x14);
    /// Pitch and dynamic gestures (0x15).
    pub const GESTURES: Classification = Classification(0x15);
    /// Scales, runs and arpeggios (0x16).
    pub const RUNS: Classification = Classification(0x16);
    /// Effects and noises (0x17).
    pub const EFFECTS: Classification = Classification(0x17);

    /// Returns custom classification `number`, 1 to 6, for a manufacturer's or
    /// a library's own sounds, which is attribute type 0x1A to 0x1F. The
    /// profile shows these to users as classifications 11 to 16.
    ///
    /// # Panics
    ///
    /// If `number` is not 1 to 6. In a `const`, the panic is a compile error.
    pub const fn custom(number: u8) -> Classification {
        assert!(
            number >= 1 && number <= 6,
            "custom classifications are 1 to 6"
        );
        Classification(number.saturating_add(0x19))
    }

    /// Returns the classification that attribute type `kind` carries, or
    /// `None` for a type that carries none.
    pub const fn from_attribute_type(kind: u8) -> Option<Classification> {
        match kind {
            0x10..=0x17 | 0x1A..=0x1F => Some(Classification(kind)),
            _ => None,
        }
    }

    /// Returns the attribute type that carries the classification.
    pub const fn attribute_type(self) -> u8 {
        self.0
    }

    /// Returns the classification's place among the 16 attribute types from
    /// 0x10, for indexing a table.
    const fn index(self) -> usize {
        (self.0 & 0xF) as usize
    }
}

/// The orchestral articulations that a receiver plays on a channel, as the
/// Orchestral Articulation Profile declares them, by the number of variations,
/// 0 to 16, of each subclass in each classification.
///
/// A subclass is numbered 0x0 to 0xF, as the profile's tables number them,
/// and a user sees it as 1 to 16. A subclass with no variations is a sound
/// that the receiver doesn't play. [`with`](Self::with) builds a table that
/// the code spells out, and [`checked_with`](Self::checked_with) one that
/// comes from data, such as the patch that a sampler loads.
///
/// # Examples
///
/// ```
/// use hapto_midi::{Articulations, Classification};
///
/// // Sustains in two variations, and a spiccato.
/// const STRINGS: Articulations = Articulations::NONE
///     .with(Classification::CORE, 0x0, 2)
///     .with(Classification::SHORTS, 0x5, 1);
/// assert_eq!(STRINGS.variations(Classification::CORE, 0x0), 2);
/// assert_eq!(STRINGS.variations(Classification::SHORTS, 0x0), 0);
/// // A patch's data may name a subclass that doesn't exist.
/// assert_eq!(STRINGS.checked_with(Classification::SHORTS, 0x10, 1), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Articulations {
    /// By classification, from attribute type 0x10, then by subclass.
    variations: [[u8; 16]; 16],
}

impl Articulations {
    /// None, for a channel where the receiver plays no articulation.
    pub const NONE: Articulations = Articulations {
        variations: [[0; 16]; 16],
    };

    /// Returns these articulations with `variations` variations of `subclass`
    /// in `classification`, in place of the number before.
    ///
    /// # Panics
    ///
    /// If `subclass` is past 0xF or `variations` is past 16. In a `const`, the
    /// panic is a compile error.
    #[must_use]
    pub const fn with(self, classification: Classification, subclass: u8, variations: u8) -> Self {
        assert!(subclass <= 0xF, "subclasses are 0x0 to 0xF");
        assert!(variations <= 16, "a subclass has 0 to 16 variations");
        self.set(classification, subclass, variations)
    }

    /// Returns these articulations with `variations` variations of `subclass`
    /// in `classification`, as [`with`](Self::with) does, or `None` if
    /// `subclass` is past 0xF or `variations` is past 16.
    #[must_use]
    pub const fn checked_with(
        self,
        classification: Classification,
        subclass: u8,
        variations: u8,
    ) -> Option<Self> {
        if subclass > 0xF || variations > 16 {
            return None;
        }
        Some(self.set(classification, subclass, variations))
    }

    /// Returns these articulations with `variations` variations of `subclass`,
    /// 0x0 to 0xF, in `classification`.
    #[cfg_attr(
        not(test),
        expect(
            clippy::indexing_slicing,
            reason = "a classification's place and a subclass are each masked below 16"
        )
    )]
    const fn set(mut self, classification: Classification, subclass: u8, variations: u8) -> Self {
        self.variations[classification.index()][(subclass & 0xF) as usize] = variations;
        self
    }

    /// Returns the number of variations of `subclass` in `classification`, or
    /// 0 for a subclass past 0xF.
    #[cfg_attr(
        not(test),
        expect(
            clippy::indexing_slicing,
            reason = "a classification's place and a subclass are each masked below 16"
        )
    )]
    pub const fn variations(&self, classification: Classification, subclass: u8) -> u8 {
        if subclass > 0xF {
            return 0;
        }
        self.variations[classification.index()][(subclass & 0xF) as usize]
    }

    /// Returns the number of variations of each of `classification`'s 16
    /// subclasses, as the profile's details reply and VST3 carry them.
    #[cfg_attr(
        not(test),
        expect(
            clippy::indexing_slicing,
            reason = "a classification's place is masked below 16"
        )
    )]
    pub const fn subclasses(&self, classification: Classification) -> [u8; 16] {
        self.variations[classification.index()]
    }
}
