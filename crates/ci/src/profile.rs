//! The five bytes that name a profile, and lists of them.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::iter::FusedIterator;
use core::slice::Iter;

/// The five bytes that name a MIDI-CI profile (the profiles' common rules,
/// section 2.2).
///
/// A standard profile's first byte is `0x7E`, followed by its bank, its
/// number, its version and the level that a device supports. A
/// manufacturer's profile starts with the manufacturer's SysEx ID instead,
/// and its last two bytes are the manufacturer's to define.
///
/// # Examples
///
/// ```
/// use hapto_ci::ProfileId;
///
/// // The Piano Profile at level 0x01, "meets the minimum requirements".
/// let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// assert_eq!(piano.0, [0x7E, 0x20, 0x00, 0x01, 0x01]);
/// assert!(piano.is_standard());
/// assert_eq!(piano.with_level(0x00).level(), 0x00);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProfileId(pub [u8; 5]);

impl ProfileId {
    /// The first byte of a standard profile's ID.
    const STANDARD: u8 = 0x7E;

    /// Returns the ID of a standard profile, from its bank, number, version
    /// and level.
    #[must_use]
    pub const fn standard(bank: u8, number: u8, version: u8, level: u8) -> ProfileId {
        ProfileId([Self::STANDARD, bank, number, version, level])
    }

    /// Returns whether a standard of the MIDI Association and AMEI defines the
    /// profile, rather than a manufacturer.
    #[must_use]
    pub const fn is_standard(self) -> bool {
        self.0[0] == Self::STANDARD
    }

    /// Returns the last byte, which is a standard profile's level.
    #[must_use]
    pub const fn level(self) -> u8 {
        self.0[4]
    }

    /// Returns the same profile at another level.
    #[must_use]
    pub const fn with_level(self, level: u8) -> ProfileId {
        let [a, b, c, d, _] = self.0;
        ProfileId([a, b, c, d, level])
    }

    /// Returns whether two IDs name the same profile, at any level for a
    /// standard profile.
    ///
    /// An initiator names a level when it turns a profile on, such as `0x7F`
    /// for the highest that the device supports, so a responder matches the
    /// request with this. A manufacturer's profile has no level, so all five
    /// bytes must match.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::ProfileId;
    ///
    /// let supported = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
    /// assert!(supported.same_profile(supported.with_level(0x7F)));
    /// let theirs = ProfileId([0x00, 0x21, 0x09, 0x00, 0x01]);
    /// assert!(!theirs.same_profile(ProfileId([0x00, 0x21, 0x09, 0x00, 0x02])));
    /// ```
    #[must_use]
    pub const fn same_profile(self, other: ProfileId) -> bool {
        let [a, b, c, d, e] = self.0;
        let [v, w, x, y, z] = other.0;
        a == v && b == w && c == x && d == y && (self.is_standard() || e == z)
    }
}

/// The levels of a standard profile that the profiles' common rules define,
/// for the last byte of its [`ProfileId`] (their Table 13).
///
/// A profile may define more between [`MINIMUM`](crate::level::MINIMUM) and
/// [`HIGHEST`](crate::level::HIGHEST), for its optional features, and its
/// module in [`profiles`](crate::profiles) names them.
pub mod level {
    /// Part of the profile, short of its minimum requirements.
    pub const PARTIAL: u8 = 0x00;
    /// The profile's minimum requirements.
    pub const MINIMUM: u8 = 0x01;
    /// The highest level that the device supports, which an initiator names
    /// in Set Profile On to turn on every feature that the device has.
    pub const HIGHEST: u8 = 0x7F;
}

impl fmt::Debug for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e] = self.0;
        write!(f, "ProfileId({a:02X} {b:02X} {c:02X} {d:02X} {e:02X})")
    }
}

/// A list of profile IDs, as a Reply to Profile Inquiry carries them.
///
/// A message that was read keeps its list as the wire's bytes, so reading
/// allocates nothing, and a message to write takes its list from a slice.
/// Two lists are equal when they hold the same IDs in the same order.
///
/// # Examples
///
/// ```
/// use hapto_ci::{ProfileId, ProfileIds};
///
/// let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
/// let list = [piano];
/// let enabled = ProfileIds::new(&list);
/// assert_eq!(enabled.len(), 1);
/// assert_eq!(enabled.iter().next(), Some(piano));
/// assert!(ProfileIds::NONE.is_empty());
/// ```
#[derive(Clone, Copy)]
pub struct ProfileIds<'a>(Ids<'a>);

/// Where a list's IDs are.
#[derive(Clone, Copy)]
enum Ids<'a> {
    /// Five bytes for each, as the wire carries them.
    Wire(&'a [u8]),
    /// A slice of the caller's.
    Slice(&'a [ProfileId]),
}

impl<'a> ProfileIds<'a> {
    /// An empty list.
    pub const NONE: ProfileIds<'static> = ProfileIds(Ids::Slice(&[]));

    /// Returns a list of the IDs in `ids`.
    #[must_use]
    pub const fn new(ids: &'a [ProfileId]) -> ProfileIds<'a> {
        ProfileIds(Ids::Slice(ids))
    }

    /// Returns the list that `bytes` carries, five bytes an ID, or `None` if
    /// its length isn't a multiple of five.
    pub(crate) fn from_wire(bytes: &'a [u8]) -> Option<ProfileIds<'a>> {
        bytes
            .len()
            .is_multiple_of(5)
            .then_some(ProfileIds(Ids::Wire(bytes)))
    }

    /// Returns how many IDs the list holds.
    #[must_use]
    pub fn len(&self) -> usize {
        match self.0 {
            Ids::Wire(bytes) => bytes.len() / 5,
            Ids::Slice(ids) => ids.len(),
        }
    }

    /// Returns whether the list holds no ID.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the IDs in order.
    #[must_use]
    pub fn iter(&self) -> ProfileIter<'a> {
        ProfileIter(match self.0 {
            Ids::Wire(bytes) => IterInner::Wire(bytes.as_chunks::<5>().0.iter()),
            Ids::Slice(ids) => IterInner::Slice(ids.iter()),
        })
    }
}

impl PartialEq for ProfileIds<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for ProfileIds<'_> {}

// Hashes the IDs themselves, as equality compares them, so a list read from
// the wire and one from a slice hash the same.
impl Hash for ProfileIds<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len().hash(state);
        for id in self.iter() {
            id.hash(state);
        }
    }
}

impl fmt::Debug for ProfileIds<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<'a> IntoIterator for ProfileIds<'a> {
    type Item = ProfileId;
    type IntoIter = ProfileIter<'a>;

    fn into_iter(self) -> ProfileIter<'a> {
        self.iter()
    }
}

/// The IDs of a [`ProfileIds`], in order.
///
/// # Examples
///
/// ```
/// use hapto_ci::{ProfileId, ProfileIds};
///
/// let list = [ProfileId::standard(0x20, 0x00, 0x01, 0x01), ProfileId::standard(0x21, 0x01, 0x01, 0x01)];
/// let levels: Vec<u8> = ProfileIds::new(&list).iter().map(ProfileId::level).collect();
/// assert_eq!(levels, [0x01, 0x01]);
/// ```
#[derive(Clone, Debug)]
pub struct ProfileIter<'a>(IterInner<'a>);

/// Where the iterator reads its IDs.
#[derive(Clone, Debug)]
enum IterInner<'a> {
    Wire(Iter<'a, [u8; 5]>),
    Slice(Iter<'a, ProfileId>),
}

impl Iterator for ProfileIter<'_> {
    type Item = ProfileId;

    fn next(&mut self) -> Option<ProfileId> {
        match &mut self.0 {
            IterInner::Wire(chunks) => chunks.next().copied().map(ProfileId),
            IterInner::Slice(ids) => ids.next().copied(),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match &self.0 {
            IterInner::Wire(chunks) => chunks.size_hint(),
            IterInner::Slice(ids) => ids.size_hint(),
        }
    }
}

impl DoubleEndedIterator for ProfileIter<'_> {
    fn next_back(&mut self) -> Option<ProfileId> {
        match &mut self.0 {
            IterInner::Wire(chunks) => chunks.next_back().copied().map(ProfileId),
            IterInner::Slice(ids) => ids.next_back().copied(),
        }
    }
}

impl ExactSizeIterator for ProfileIter<'_> {}

impl FusedIterator for ProfileIter<'_> {}
