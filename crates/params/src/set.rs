//! The parameter set: declarations checked once, then frozen into one value
//! cell and one change counter per parameter.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

#[cfg(loom)]
use loom::sync::atomic::{AtomicBool, Ordering};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) use param_cell::{LISTED, ParamCell};

use crate::declare::rules;
use crate::host_events::{HostEventDrain, HostQueue};
use crate::live::LiveValues;
use crate::param::Naming;
use crate::param::sealed::Token;
use crate::program::ProgramParams;
use crate::shown::Shown;
use crate::ui::UiParams;
use crate::{
    Kind, Origin, ParamDecl, ParamId, ParamRef, RangeError, Reading, RestoreClock, Writable,
    audio_thread, host_id,
};

/// The longest key, in bytes: AAX truncates longer ones, which would merge
/// two keys that share a prefix.
pub const MAX_KEY_LEN: usize = 31;

/// Why a declaration was refused.
///
/// # Examples
///
/// ```
/// use hapto_params::{DeclError, Kind, ParamDecl, ParamSet};
///
/// let error = ParamSet::from_decls([ParamDecl::new("a/b", "A", Kind::Bool, 0.0)]).unwrap_err();
/// assert_eq!(error, DeclError::KeyHasSlash("a/b"));
/// assert_eq!(error.to_string(), r#"key "a/b" contains '/'"#);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DeclError {
    /// The key is empty.
    EmptyKey,
    /// The key contains `/`, which separates group names.
    KeyHasSlash(&'static str),
    /// The key is longer than [`MAX_KEY_LEN`] bytes.
    KeyTooLong(&'static str),
    /// Another parameter already has this key.
    DuplicateKey(&'static str),
    /// A key and a group share this name: keys and group names share one
    /// namespace.
    KeyIsGroup(&'static str),
    /// The group path has an empty name in it: a leading, trailing or
    /// doubled `/`.
    EmptyGroupName {
        /// The parameter declared with it.
        key: &'static str,
        /// The path.
        group: &'static str,
    },
    /// A choice needs at least two labels.
    TooFewChoices(&'static str),
    /// A choice's label is empty or only whitespace, so no typed text reads
    /// as it.
    EmptyChoiceLabel(&'static str),
    /// A choice's label starts or ends with whitespace. Typed text is trimmed
    /// before it is read, so no typed text reads as it either.
    PaddedChoiceLabel {
        /// The choice.
        key: &'static str,
        /// The label.
        label: &'static str,
    },
    /// Two of a choice's labels are equal, or differ only in ASCII case:
    /// [`ParamDecl::parse_real`] reads a label in any case, so text that
    /// matches both reads as the first.
    DuplicateChoiceLabel {
        /// The choice.
        key: &'static str,
        /// The later of the two labels.
        label: &'static str,
    },
    /// Another parameter is already the bypass.
    SecondBypass(&'static str),
    /// The bypass is not a bool: VST3 drives it as a toggle.
    BypassNotBool(&'static str),
    /// The key's host id falls in the range the VST3 exporter keeps for its
    /// own proxy parameters. Rename the key.
    ReservedHostId(&'static str),
    /// Two keys share one host id, so a host could not tell them apart.
    /// Rename one of them.
    HostIdCollision {
        /// The parameter declared second.
        key: &'static str,
        /// The parameter declared first.
        other: &'static str,
    },
    /// A typed declaration's range is one [`Range::new`](crate::Range::new)
    /// refuses.
    RangeRefused {
        /// The parameter declared with it.
        key: &'static str,
        /// The rule the range breaks.
        error: RangeError,
    },
    /// A typed declaration's default is outside its range, or not one of a
    /// choice's values. A plain [`ParamDecl`] snaps its default instead.
    DefaultOutsideRange(&'static str),
    /// A bool or a choice has a [`format`](ParamDecl::format) or a
    /// [`parse`](ParamDecl::parse), but its text is On and Off, or its
    /// labels.
    TextNotContinuous(&'static str),
    /// A parameter has a unit, and its format's text already ends with it,
    /// so hosts and the page would show the unit twice.
    UnitInText(&'static str),
}

impl DeclError {
    /// The rule broken, in words that name no key, for a refusal while
    /// compiling, where a message cannot be formatted.
    pub(crate) const fn rule(&self) -> &'static str {
        match self {
            DeclError::EmptyKey => "a parameter's key is empty",
            DeclError::KeyHasSlash(_) => "a parameter's key contains '/'",
            DeclError::KeyTooLong(_) => "a parameter's key is longer than 31 bytes",
            DeclError::DuplicateKey(_) => "two parameters have one key",
            DeclError::KeyIsGroup(_) => "a key and a group share a name",
            DeclError::EmptyGroupName { .. } => "a group path has an empty name in it",
            DeclError::TooFewChoices(_) => "a choice has fewer than two labels",
            DeclError::EmptyChoiceLabel(_) => "a choice has an empty label",
            DeclError::PaddedChoiceLabel { .. } => "a choice has a label with whitespace at an end",
            DeclError::DuplicateChoiceLabel { .. } => {
                "a choice has two labels that differ only in case"
            }
            DeclError::SecondBypass(_) => "a second parameter is the bypass",
            DeclError::BypassNotBool(_) => "the bypass is not a bool",
            DeclError::ReservedHostId(_) => {
                "a parameter's key has a host id the VST3 exporter reserves"
            }
            DeclError::HostIdCollision { .. } => "two keys share one host id",
            DeclError::RangeRefused { error, .. } => error.rule(),
            DeclError::DefaultOutsideRange(_) => "a parameter's default is outside its range",
            DeclError::TextNotContinuous(_) => "a bool or a choice has a format or a parse",
            DeclError::UnitInText(_) => {
                "a parameter has a unit, and its format's text already ends with it"
            }
        }
    }
}

impl fmt::Display for DeclError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeclError::EmptyKey => write!(f, "a parameter key is empty"),
            DeclError::KeyHasSlash(key) => write!(f, "key {key:?} contains '/'"),
            DeclError::KeyTooLong(key) => {
                write!(f, "key {key:?} is longer than {MAX_KEY_LEN} bytes")
            }
            DeclError::DuplicateKey(key) => write!(f, "key {key:?} is declared twice"),
            DeclError::KeyIsGroup(name) => {
                write!(f, "{name:?} names both a parameter and a group")
            }
            DeclError::EmptyGroupName { key, group } => {
                write!(f, "parameter {key:?} has an empty name in group {group:?}")
            }
            DeclError::TooFewChoices(key) => {
                write!(f, "choice {key:?} has fewer than two labels")
            }
            DeclError::EmptyChoiceLabel(key) => write!(f, "choice {key:?} has an empty label"),
            DeclError::PaddedChoiceLabel { key, label } => {
                write!(
                    f,
                    "choice {key:?} has the label {label:?}, with whitespace at an end"
                )
            }
            DeclError::DuplicateChoiceLabel { key, label } => {
                write!(
                    f,
                    "choice {key:?} has the label {label:?} twice, ignoring case"
                )
            }
            DeclError::SecondBypass(key) => {
                write!(f, "{key:?} would be a second bypass parameter")
            }
            DeclError::BypassNotBool(key) => write!(f, "bypass {key:?} is not a bool"),
            DeclError::ReservedHostId(key) => {
                write!(f, "key {key:?} has a host id the VST3 exporter reserves")
            }
            DeclError::HostIdCollision { key, other } => {
                write!(f, "keys {other:?} and {key:?} share one host id")
            }
            DeclError::RangeRefused { key, error } => {
                write!(f, "parameter {key:?} has a range that is refused: {error}")
            }
            DeclError::DefaultOutsideRange(key) => {
                write!(f, "parameter {key:?} has a default outside its range")
            }
            DeclError::TextNotContinuous(key) => write!(
                f,
                "parameter {key:?} is a bool or a choice, so it can't have a format or a parse"
            ),
            DeclError::UnitInText(key) => write!(
                f,
                "parameter {key:?} has a unit, and its format's text already ends with it"
            ),
        }
    }
}

impl std::error::Error for DeclError {}

/// Refuses a declaration whose format's text already ends with its unit, at
/// the range's start, the default or the end, which no `const fn` can check
/// because it calls the format.
pub(crate) fn unit_shown_once(decl: &ParamDecl) -> Result<(), DeclError> {
    if decl.format.is_none() || decl.unit.is_empty() {
        return Ok(());
    }
    let ends_in_unit =
        |value: f32| crate::text::ends_with_unit(decl.format_real(value).trim_end(), decl.unit);
    let values = [decl.kind.start(), decl.default_value(), decl.kind.end()];
    if values.into_iter().any(ends_in_unit) {
        return Err(DeclError::UnitInText(decl.key));
    }
    Ok(())
}

/// Collects declarations and freezes them into a [`ParamSet`].
///
/// # Examples
///
/// ```
/// use hapto_params::{Kind, ParamDecl, ParamSetBuilder};
///
/// let gain = ParamDecl::new("gain", "Gain", Kind::continuous(-60.0, 12.0, 0.0, None), 0.0)
///     .with_unit("dB");
/// let bypass = ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0).as_bypass();
///
/// let mut builder = ParamSetBuilder::new();
/// builder.add(gain)?.add(bypass)?;
/// let set = builder.build();
/// assert_eq!(set.len(), 2);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug, Default)]
pub struct ParamSetBuilder {
    /// In the order added. Each store is made here, so a typed parameter
    /// can carry it before the set is built.
    cells: Vec<Arc<ParamCell>>,
    keys: HashSet<&'static str>,
    groups: HashSet<&'static str>,
    host_ids: HashMap<u32, &'static str>,
    bypass: bool,
}

impl ParamSetBuilder {
    /// Creates a builder with no declarations.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one parameter after checking everything about it.
    ///
    /// On `Err` nothing changed, in every build, so later declarations go on
    /// as if this one had never been made.
    ///
    /// # Errors
    ///
    /// Returns the [`DeclError`] naming the first rule the declaration breaks;
    /// its variants are the rules.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{DeclError, Kind, ParamDecl, ParamSetBuilder};
    ///
    /// const GAIN: ParamDecl = ParamDecl::new(
    ///     "gain",
    ///     "Gain",
    ///     Kind::continuous(-60.0, 12.0, 0.1, None),
    ///     0.0,
    /// )
    ///     .with_unit("dB");
    ///
    /// let mut builder = ParamSetBuilder::new();
    /// assert!(builder.add(GAIN).is_ok());
    /// // A second "gain" is refused and the builder is unchanged.
    /// assert!(matches!(builder.add(GAIN), Err(DeclError::DuplicateKey("gain"))));
    /// assert_eq!(builder.build().len(), 1);
    /// ```
    pub fn add(&mut self, decl: ParamDecl) -> Result<&mut Self, DeclError> {
        self.add_cell(decl)?;
        Ok(self)
    }

    /// [`add`](Self::add), handing back the parameter's store.
    pub(crate) fn add_cell(&mut self, decl: ParamDecl) -> Result<Arc<ParamCell>, DeclError> {
        self.check(&decl)?;
        self.keys.insert(decl.key);
        self.host_ids.insert(host_id(decl.key), decl.key);
        self.groups.extend(group_names(decl.group));
        self.bypass |= decl.bypass;
        let cell = Arc::new(ParamCell::new(decl));
        self.cells.push(Arc::clone(&cell));
        Ok(cell)
    }

    /// The rules a declaration can break on its own, then the ones only the
    /// declarations before it show.
    fn check(&self, decl: &ParamDecl) -> Result<(), DeclError> {
        let key = decl.key;
        rules::key(key)?;
        rules::group(key, decl.group)?;
        if let Kind::Choice(labels) = decl.kind {
            rules::labels(key, labels)?;
        }
        if decl.bypass && !decl.kind.is_boolean() {
            return Err(DeclError::BypassNotBool(key));
        }
        if decl.kind.is_discrete() && (decl.format.is_some() || decl.parse.is_some()) {
            return Err(DeclError::TextNotContinuous(key));
        }
        unit_shown_once(decl)?;
        if self.keys.contains(key) {
            return Err(DeclError::DuplicateKey(key));
        }
        if self.groups.contains(key) {
            return Err(DeclError::KeyIsGroup(key));
        }
        if let Some(&other) = self.host_ids.get(&host_id(key)) {
            return Err(DeclError::HostIdCollision { key, other });
        }
        if let Some(name) = group_names(decl.group).find(|name| self.keys.contains(name)) {
            return Err(DeclError::KeyIsGroup(name));
        }
        if decl.bypass && self.bypass {
            return Err(DeclError::SecondBypass(key));
        }
        Ok(())
    }

    /// Freezes the declarations into a set, in declaration order.
    ///
    /// The order is groups depth-first, a group's own parameters before its
    /// subgroups, each in the order declared. Every store starts at its
    /// parameter's snapped default.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Kind, ParamDecl, ParamSetBuilder};
    ///
    /// let mut builder = ParamSetBuilder::new();
    /// builder.add(ParamDecl::new("late", "Late", Kind::Bool, 0.0).with_group("Fx"))?;
    /// builder.add(ParamDecl::new("early", "Early", Kind::Bool, 0.0))?;
    ///
    /// // Declaration order lists the top level first, then each group.
    /// let set = builder.build();
    /// let keys: Vec<_> = set.ids().map(|id| set.decl(id).key).collect();
    /// assert_eq!(keys, ["early", "late"]);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn build(self) -> Arc<ParamSet> {
        let order = declaration_order(&self.cells);
        let cells: Box<[Arc<ParamCell>]> = order
            .iter()
            .filter_map(|&i| self.cells.get(i).cloned())
            .collect();
        for (index, cell) in cells.iter().enumerate() {
            cell.place(ParamId::from_index(index));
        }
        let by_key = cells
            .iter()
            .map(|cell| (cell.decl().key, cell.id()))
            .collect();
        let bypass = cells
            .iter()
            .find(|cell| cell.decl().bypass)
            .map(|cell| cell.id());
        let host_ids: Box<[u32]> = cells.iter().map(|cell| host_id(cell.decl().key)).collect();
        let by_host_id = host_ids
            .iter()
            .enumerate()
            .map(|(index, &id)| (id, ParamId::from_index(index)))
            .collect();
        let host = HostQueue::new(cells.len());
        let shown = Shown::new(cells.len());
        Arc::new(ParamSet {
            cells,
            by_key,
            host_ids,
            by_host_id,
            bypass,
            host,
            shown,
            ui_taken: AtomicBool::new(false),
            clock: RestoreClock::new(),
            live: LiveValues::default(),
            instance: next_instance(),
        })
    }
}

/// A number no other live set has. Past `u32::MAX` sets it wraps, skipping
/// the listed cells' word.
fn next_instance() -> u32 {
    loop {
        let instance = INSTANCES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if instance != LISTED {
            return instance;
        }
    }
}

/// The entry of `cells` that `id` names. An id from another set is the
/// caller's bug that [`ParamSet`] documents.
#[expect(
    clippy::indexing_slicing,
    reason = "an id from the owning set is in range; a foreign one is the caller bug ParamSet documents"
)]
pub(crate) fn cell<T>(cells: &[T], id: ParamId) -> &T {
    &cells[id.index()]
}

/// The names along a group path; none for the top level.
fn group_names(group: &'static str) -> impl Iterator<Item = &'static str> {
    group.split('/').filter(move |_| !group.is_empty())
}

/// Each group along a path, named by the path up to it: `Mix`, then
/// `Mix/Sides`. None for the top level.
fn group_paths(group: &'static str) -> impl Iterator<Item = &'static str> {
    let ends = group.match_indices('/').map(|(slash, _)| slash);
    ends.chain([group.len()])
        .filter(move |_| !group.is_empty())
        .filter_map(move |end| group.get(..end))
}

/// The declaration indices in declaration order.
#[expect(
    clippy::indexing_slicing,
    reason = "runs once, on the main thread, when a set is built; the indices are ones it just made"
)]
fn declaration_order(cells: &[Arc<ParamCell>]) -> Vec<usize> {
    #[derive(Default)]
    struct Group {
        params: Vec<usize>,
        children: Vec<usize>,
    }
    let mut groups = vec![Group::default()];
    let mut by_path: HashMap<&str, usize> = HashMap::new();
    for (index, cell) in cells.iter().enumerate() {
        let mut node = 0;
        for path in group_paths(cell.decl().group) {
            node = *by_path.entry(path).or_insert_with(|| {
                let child = groups.len();
                groups.push(Group::default());
                groups[node].children.push(child);
                child
            });
        }
        groups[node].params.push(index);
    }
    let mut order = Vec::with_capacity(cells.len());
    let mut stack = vec![0];
    while let Some(node) = stack.pop() {
        order.extend(&groups[node].params);
        // Pushed in reverse so the first child is visited first.
        stack.extend(groups[node].children.iter().rev());
    }
    order
}

/// The frozen parameters and their stores: one cell each, holding a value in
/// real units and a change counter, which every thread reads without locks.
///
/// A [`ParamId`] names a parameter of the set that minted it. Passing one from
/// another set is a bug: a method panics when the index is out of range and
/// otherwise names another parameter.
///
/// # Examples
///
/// ```
/// use hapto_params::{Kind, ParamDecl, ParamSet};
///
/// let set = ParamSet::from_decls([
///     ParamDecl::new("bypass", "Bypass", Kind::Bool, 1.0).as_bypass(),
/// ])?;
///
/// let id = set.id("bypass").expect("declared above");
/// assert_eq!(set.value(id), 1.0);
/// assert_eq!(set.bypass(), Some(id));
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug)]
pub struct ParamSet {
    /// In declaration order: the cell at an id's index is that parameter's.
    cells: Box<[Arc<ParamCell>]>,
    by_key: HashMap<&'static str, ParamId>,
    host_ids: Box<[u32]>,
    by_host_id: HashMap<u32, ParamId>,
    bypass: Option<ParamId>,
    host: HostQueue,
    /// The values that the host is shown and doesn't record.
    shown: Shown,
    ui_taken: AtomicBool,
    clock: Arc<RestoreClock>,
    /// The plugin's live values, which each tick takes.
    live: LiveValues,
    /// The instance's number, which each parameter it makes at run time
    /// carries.
    instance: u32,
}

/// The number the next set takes, from 1, after [`LISTED`]. Not a modelled
/// atomic: it only hands out numbers, and orders nothing.
static INSTANCES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

impl ParamSet {
    /// Declares a whole plugin's parameters at once: checks each, in order, as
    /// [`ParamSetBuilder::add`] does, and freezes them.
    ///
    /// This is the usual way to make a set; [`ParamSetBuilder`] adds
    /// declarations from several places.
    ///
    /// # Errors
    ///
    /// Returns the [`DeclError`] of the first declaration refused.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{DeclError, Kind, ParamDecl, ParamSet};
    ///
    /// const PARAMS: &[ParamDecl] = &[
    ///     ParamDecl::new("on", "On", Kind::Bool, 1.0),
    ///     ParamDecl::new("gain", "Gain", Kind::continuous(-24.0, 24.0, 0.1, None), 0.0)
    ///         .with_unit("dB"),
    /// ];
    ///
    /// let set = ParamSet::from_decls(PARAMS.iter().copied())?;
    /// assert_eq!(set.len(), 2);
    ///
    /// let twice = [PARAMS[0], PARAMS[0]];
    /// assert_eq!(
    ///     ParamSet::from_decls(twice).unwrap_err(),
    ///     DeclError::DuplicateKey("on")
    /// );
    /// # Ok::<(), DeclError>(())
    /// ```
    pub fn from_decls(
        decls: impl IntoIterator<Item = ParamDecl>,
    ) -> Result<Arc<ParamSet>, DeclError> {
        let mut builder = ParamSetBuilder::new();
        for decl in decls {
            builder.add(decl)?;
        }
        Ok(builder.build())
    }

    /// Returns how many parameters there are.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Returns whether there are none.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Returns every parameter, in declaration order.
    pub fn ids(&self) -> impl ExactSizeIterator<Item = ParamId> + use<> {
        (0..self.len()).map(ParamId::from_index)
    }

    /// Returns the parameter declared under this key, or `None` when there is
    /// none. Look an id up once and keep it.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Kind, ParamDecl, ParamSet};
    ///
    /// let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
    ///
    /// assert!(set.id("gain").is_some());
    /// // Only the key finds it: the display name does not.
    /// assert!(set.id("Gain").is_none());
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn id(&self, key: &str) -> Option<ParamId> {
        self.by_key.get(key).copied()
    }

    /// Returns the id hosts know the parameter by, the
    /// [`host_id`](fn@crate::host_id) of its key.
    /// [`by_host_id`](Self::by_host_id) reads it back.
    pub fn host_id(&self, id: ParamId) -> u32 {
        *cell(&self.host_ids, id)
    }

    /// Returns the parameter a host id names, or `None` for an id no
    /// parameter has. It only reads, so the audio thread may call it.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Kind, ParamDecl, ParamSet, host_id};
    ///
    /// let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
    /// let gain = set.id("gain").ok_or("declared")?;
    ///
    /// // The host id is a hash of the key, so it does not depend on the order.
    /// assert_eq!(set.host_id(gain), host_id("gain"));
    /// assert_eq!(set.by_host_id(host_id("gain")), Some(gain));
    /// assert_eq!(set.by_host_id(host_id("other")), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn by_host_id(&self, host_id: u32) -> Option<ParamId> {
        self.by_host_id.get(&host_id).copied()
    }

    /// Returns the parameter at a host's index, its declaration-order
    /// position, or `None` past the last.
    pub fn id_at(&self, index: usize) -> Option<ParamId> {
        (index < self.len()).then(|| ParamId::from_index(index))
    }

    /// Returns a parameter's declaration.
    pub fn decl(&self, id: ParamId) -> &ParamDecl {
        self.cell(id).decl()
    }

    /// Returns the bypass parameter, if one is declared.
    pub fn bypass(&self) -> Option<ParamId> {
        self.bypass
    }

    /// Returns the current value, in real units.
    ///
    /// Plugin code holds a typed parameter instead, which reads its own value
    /// as its own type: [`Float::get`](crate::Float::get). A reader that
    /// keeps a count, as a [`Watch`](crate::Watch) does, reads both through
    /// [`read`](Self::read).
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn value(&self, id: ParamId) -> f32 {
        self.cell(id).value()
    }

    /// Returns the change count, then the value and the origin of the write
    /// that stored it, from one load, as a [`Reading`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Kind, Origin, ParamDecl, ParamSet};
    ///
    /// let set = ParamSet::from_decls([
    ///     ParamDecl::new("gain", "Gain", Kind::continuous(-60.0, 12.0, 0.0, None), 0.0),
    /// ])?;
    /// let gain = set.id("gain").ok_or("declared")?;
    ///
    /// // Before any write: the default, which counts as a restore's.
    /// let first = set.read(gain);
    /// assert_eq!((first.changes, first.value, first.origin), (0, 0.0, Origin::Restore));
    ///
    /// set.audio().host_write(gain, 1.0);
    /// let second = set.read(gain);
    /// assert_eq!((second.changes, second.value, second.origin), (1, 12.0, Origin::Host));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn read(&self, id: ParamId) -> Reading<f32> {
        self.cell(id).read()
    }

    /// Returns the current value as a host's 0..1, computed from the store
    /// each time, never cached.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Kind, ParamDecl, ParamSet};
    ///
    /// let set = ParamSet::from_decls([
    ///     ParamDecl::new("gain", "Gain", Kind::continuous(-60.0, 12.0, 0.0, None), -24.0),
    /// ])?;
    /// let gain = set.id("gain").ok_or("declared")?;
    ///
    /// assert_eq!(set.value(gain), -24.0); // real units
    /// assert_eq!(set.normalized(gain), 0.5); // the host's 0..1
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn normalized(&self, id: ParamId) -> f64 {
        self.decl(id).kind.normalize(self.value(id))
    }

    /// Returns how many writes have reached this parameter, a repeated value
    /// included. Compare it with the count you last saw; the
    /// [crate overview](crate#examples) shows the pattern.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn changes(&self, id: ParamId) -> u64 {
        self.cell(id).changes()
    }

    /// Returns whether a [`ProgramParams::sync`] has asked the host to re-read
    /// every value since the last call, clearing the request.
    ///
    /// The exporter calls it where VST3's restart and CLAP's rescan may be
    /// made.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Kind, ParamDecl, ParamSet};
    ///
    /// let set = ParamSet::from_decls([
    ///     ParamDecl::new("gain", "Gain", Kind::continuous(-60.0, 12.0, 0.1, None), 0.0),
    /// ])?;
    /// let gain = set.id("gain").ok_or("declared")?;
    ///
    /// assert!(!set.take_rescan()); // nothing asked yet
    /// set.program().sync(gain, 3.0); // a preset recall asks the host to re-read
    /// assert!(set.take_rescan());
    /// assert!(!set.take_rescan()); // taking it cleared the request
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn take_rescan(&self) -> bool {
        self.host.take_rescan()
    }

    /// Asks the host to re-read every value at the next tick, as a
    /// [`ProgramParams::sync`] does, where the host shows a program that the
    /// plugin didn't load. Any thread.
    #[doc(hidden)]
    pub fn request_rescan(&self) {
        self.host.request_rescan();
    }

    /// Returns whether an edit has written a parameter this instance made at
    /// run time since the last call, clearing the mark: a user's gesture,
    /// the plugin's own [`Edit`](crate::Edit) or an undo replay, each of
    /// which would have told the host of a listed parameter. A restore leaves
    /// no mark, and neither does a value that MIDI changed, which
    /// [`HostEventDrain::take_midi_change`] returns.
    ///
    /// Plumbing for an exporter, which tells the host that state it does not
    /// list changed.
    ///
    /// Thread: any.
    #[doc(hidden)]
    pub fn take_unlisted(&self) -> bool {
        self.host.take_unlisted()
    }

    /// Marks that MIDI changed what a save writes, for a preset that a Program
    /// Change loaded. The host then hears of it as of a value that MIDI
    /// changed.
    ///
    /// Thread: any.
    #[doc(hidden)]
    pub fn mark_midi_change(&self) {
        self.host.mark_midi_change();
    }

    /// Forgets the changes that the host hasn't been told of with no edit to
    /// hear: an edit to a parameter made at run time, and what MIDI changed. A
    /// load of the state replaces them.
    ///
    /// Thread: any.
    #[doc(hidden)]
    pub fn forget_untold(&self) {
        self.host.take_unlisted();
        self.host.take_midi_change();
    }

    /// Returns the handle the audio thread holds, which can make only
    /// host-shaped writes.
    pub fn audio(self: &Arc<Self>) -> AudioParams {
        AudioParams {
            set: Arc::clone(self),
        }
    }

    /// Returns the handle for writes from any thread but audio: syncs and
    /// restores.
    pub fn program(self: &Arc<Self>) -> ProgramParams {
        ProgramParams::new(Arc::clone(self))
    }

    /// Takes the UI thread's handle: user writes, program edits and undo
    /// replays, with the gesture count they share.
    ///
    /// There is one per set, since two would count gestures apart; `None`
    /// while one, or a clone of it, is alive. Make it once and clone it.
    ///
    /// Thread: UI.
    ///
    /// # Panics
    ///
    /// In a build with `debug_assertions`, while the thread holds an
    /// [`audio_thread`] mark: making the handle allocates.
    ///
    /// # Examples
    ///
    /// ```
    /// # let set = hapto_params::ParamSet::from_decls([])?;
    /// let ui = set.take_ui().expect("the first UI handle");
    /// assert!(set.take_ui().is_none()); // one per set, clones included
    ///
    /// let also = ui.clone();
    /// drop(ui);
    /// assert!(set.take_ui().is_none()); // a clone is alive
    /// drop(also);
    /// assert!(set.take_ui().is_some());
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn take_ui(self: &Arc<Self>) -> Option<UiParams> {
        audio_thread::assert_not_here("ParamSet::take_ui");
        let taken = self.ui_taken.swap(true, Ordering::AcqRel);
        (!taken).then(|| UiParams::new(Arc::clone(self), self.clock.reader()))
    }

    /// Takes the newest value that the audio thread wrote to each
    /// [`LiveValue`](crate::LiveValue) made with the set, or each one's resting
    /// value where `playing`, which says whether the host runs blocks, is
    /// false.
    ///
    /// Plumbing for the plugin's tick, which calls it once.
    ///
    /// Thread: main.
    #[doc(hidden)]
    pub fn tick_live(&self, playing: bool) {
        self.live.tick(playing);
    }

    /// The plugin's live values, which a new one adds itself to.
    pub(crate) fn live(&self) -> &LiveValues {
        &self.live
    }

    /// The plugin's one clock, made with the set.
    #[doc(hidden)]
    pub fn clock(&self) -> &Arc<RestoreClock> {
        &self.clock
    }

    /// Takes the exporter's drain of what edits tell the host. There is one
    /// per set; `None` while one is alive. [`HostEventDrain`] shows how it is
    /// used.
    ///
    /// # Panics
    ///
    /// In a build with `debug_assertions`, while the thread holds an
    /// [`audio_thread`] mark: making the drain allocates.
    pub fn take_host_event_drain(self: &Arc<Self>) -> Option<HostEventDrain> {
        audio_thread::assert_not_here("ParamSet::take_host_event_drain");
        HostEventDrain::new(self)
    }

    /// The cell `id` names.
    pub(crate) fn cell(&self, id: ParamId) -> &Arc<ParamCell> {
        cell(&self.cells, id)
    }

    /// Whether `cell` is one of this set's, and not another set's.
    pub(crate) fn owns(&self, cell: &Arc<ParamCell>) -> bool {
        cell.placed()
            .and_then(|id| self.cells.get(id.index()))
            .is_some_and(|own| Arc::ptr_eq(own, cell))
    }

    /// The instance's number, which a parameter it makes at run time
    /// carries.
    pub(crate) fn instance(&self) -> u32 {
        self.instance
    }

    /// Whether `cell` is a parameter this instance made at run time.
    pub(crate) fn made(&self, cell: &ParamCell) -> bool {
        cell.is_run_time() && cell.instance() == self.instance
    }

    pub(crate) fn host(&self) -> &HostQueue {
        &self.host
    }

    pub(crate) fn shown(&self) -> &Shown {
        &self.shown
    }

    pub(crate) fn release_ui(&self) {
        self.ui_taken.store(false, Ordering::Release);
    }

    /// [`store_then_publish`](Self::store_then_publish) with nothing between.
    pub(crate) fn store(&self, id: ParamId, value: f32, origin: Origin) {
        self.store_then_publish(id, value, origin, || {});
    }

    /// Every write, in its one order, as
    /// [`ParamCell::store_then_publish`] gives it.
    pub(crate) fn store_then_publish(
        &self,
        id: ParamId,
        value: f32,
        origin: Origin,
        between: impl FnOnce(),
    ) {
        self.cell(id).store_then_publish(value, origin, between);
    }
}

/// The audio thread's handle to the parameters.
///
/// Its writes are constant-time, and none blocks or allocates. The host hears
/// the processor's own [`edit`](Self::edit) at the next tick, and can record
/// it. It shows a [`sync`](Self::sync) and a
/// [`learned_write`](Self::learned_write) and records neither, but counts its
/// project as changed. It never hears [`host_write`](Self::host_write), which
/// carries its own automation. Drop this off the audio thread, because if it
/// holds the set's last reference, dropping it frees the set.
///
/// # Examples
///
/// ```
/// use hapto_params::{Kind, ParamDecl, ParamSet};
///
/// let set = ParamSet::from_decls([
///     ParamDecl::new("mix", "Mix", Kind::continuous(0.0, 100.0, 0.0, None), 100.0)
///         .with_unit("%"),
/// ])?;
/// let mix = set.id("mix").expect("declared above");
///
/// // The host automates the parameter to the middle of its range.
/// let audio = set.audio();
/// audio.host_write(mix, 0.5);
/// assert_eq!(audio.value(mix), 50.0);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// # Panics
///
/// In a build with `debug_assertions`, dropping it panics while the thread
/// holds an [`audio_thread`] mark.
#[derive(Debug, Clone)]
pub struct AudioParams {
    set: Arc<ParamSet>,
}

impl Drop for AudioParams {
    fn drop(&mut self) {
        audio_thread::assert_not_here("dropping AudioParams");
    }
}

impl AudioParams {
    /// Returns the set these writes reach.
    pub fn set(&self) -> &ParamSet {
        &self.set
    }

    /// Returns the current value, in real units, as [`ParamSet::value`] does.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn value(&self, id: ParamId) -> f32 {
        self.set.value(id)
    }

    /// Returns the change count, as [`ParamSet::changes`] does. The
    /// [crate overview](crate#examples) shows a processor comparing it.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn changes(&self, id: ParamId) -> u64 {
        self.set.changes(id)
    }

    /// Returns the change count, the value and its origin, as
    /// [`ParamSet::read`] does.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn read(&self, id: ParamId) -> Reading<f32> {
        self.set.read(id)
    }

    /// Writes a host's automation value, as its 0..1, storing what
    /// [`ParamDecl::host_value`] makes of it.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_params as sp;
    /// # let set = sp::ParamSet::from_decls([
    /// #     sp::ParamDecl::new("gain", "Gain", sp::Kind::continuous(-60.0, 12.0, 0.1, None), 0.0),
    /// # ])?;
    /// # let gain = set.id("gain").expect("declared");
    ///
    /// let audio = set.audio();
    ///
    /// audio.host_write(gain, 0.5); // the middle of -60..12, snapped
    /// assert_eq!(audio.value(gain), -24.0);
    /// audio.host_write(gain, f64::NAN); // not finite: the range start
    /// assert_eq!(audio.value(gain), -60.0);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn host_write(&self, id: ParamId, normalized: f64) {
        // One cell, fetched once, for the declaration and the write.
        let cell = self.set.cell(id);
        let value = cell.decl().host_value(normalized);
        cell.store_then_publish(value, Origin::Host, || {});
    }

    /// Writes a host's value as [`host_write`](Self::host_write) does, for a
    /// parameter that the host may move by a MIDI controller which it maps to
    /// the parameter itself. A change of the value reaches the host as a
    /// [`sync`](Self::sync) does.
    #[doc(hidden)]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn mapped_write(&self, id: ParamId, normalized: f64) {
        let cell = self.set.cell(id);
        let value = cell.decl().host_value(normalized);
        let before = cell.value();
        cell.store_then_publish(value, Origin::Mapped, || {});
        if value.to_bits() != before.to_bits() {
            self.changed_by_midi(cell, Some(id));
        }
    }

    /// Writes a learned controller's value, as its 0..1 after the mapping's
    /// curve, storing what [`ParamDecl::learned_value`] makes of it: NaN
    /// writes nothing. A change of the value reaches the host as a
    /// [`sync`](Self::sync) does.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_params as sp;
    /// # let set = sp::ParamSet::from_decls([
    /// #     sp::ParamDecl::new("gain", "Gain", sp::Kind::continuous(-60.0, 12.0, 0.1, None), 0.0),
    /// # ])?;
    /// # let gain = set.id("gain").expect("declared");
    ///
    /// let audio = set.audio();
    ///
    /// audio.learned_write(gain, 1.0); // a controller at its top
    /// assert_eq!(audio.value(gain), 12.0);
    /// audio.learned_write(gain, f64::NAN); // writes nothing
    /// assert_eq!(audio.value(gain), 12.0);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn learned_write(&self, id: ParamId, normalized: f64) {
        let cell = self.set.cell(id);
        if cell.learned_write(normalized) {
            self.changed_by_midi(cell, Some(id));
        }
    }

    /// Writes a learned controller's value as
    /// [`learned_write`](Self::learned_write) does, to a parameter made at run
    /// time, which the host doesn't list and so isn't shown.
    #[doc(hidden)]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn learned_write_made(&self, param: &ParamRef, normalized: f64) {
        if param.0.learned_write(normalized) {
            self.changed_by_midi(&param.0, None);
        }
    }

    /// Writes a learned controller's value as
    /// [`learned_write`](Self::learned_write) does when it changes the value,
    /// and the host hears it as it hears an [`edit`](Self::edit). Learn
    /// writes this way while its `Config::tell_host` is on. It takes the
    /// learned 0 to 1, not real units.
    #[doc(hidden)]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn learned_edit(&self, id: ParamId, normalized: f64) {
        let cell = self.set.cell(id);
        let Some(value) = cell.decl().learned_value(normalized) else {
            return;
        };
        if value.to_bits() == cell.value().to_bits() {
            return;
        }
        let changes = cell.store_then_publish(value, Origin::Learn, || {});
        self.set.host().relay(id, changes);
    }

    /// Writes `value` as the plugin's own edit from the audio thread, as a
    /// processor does when it changes one of its own parameters. Returns
    /// whether it changed the value. A value that isn't finite is refused, a
    /// value that changes nothing writes nothing, and so does a typed
    /// parameter of another instance.
    ///
    /// It does what JUCE's `setValueNotifyingHost` does from `processBlock`,
    /// but it takes real units, and the host hears it at the main thread's
    /// next tick as a gesture. Edits close together are one gesture: a begin,
    /// the newest value at each tick, and an end at the
    /// [`RELAY_IDLE_TICKS`](crate::RELAY_IDLE_TICKS)th tick with no new value,
    /// about a second. The host can then record it as automation. While the
    /// user holds the parameter, the host hears none of a burst that begins
    /// then, and stops hearing one when they take hold of it. Undo records
    /// none of it, and the page shows the value at its next tick. A change
    /// that follows from MIDI that the host records itself is a
    /// [`sync`](Self::sync) instead.
    ///
    /// `param` is a typed parameter, by reference, or a [`ParamId`], and
    /// `value` is of its type, as [`UiParams::write`](crate::UiParams::write)
    /// takes it. A parameter made at run time is stored, and the host, which
    /// doesn't list it, hears only that its project changed.
    ///
    /// Thread: any, the audio thread included.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_params as sp;
    /// # let set = sp::ParamSet::from_decls([
    /// #     sp::ParamDecl::new("gain", "Gain", sp::Kind::continuous(-60.0, 12.0, 0.1, None), 0.0),
    /// # ])?;
    /// # let gain = set.id("gain").expect("declared");
    /// use hapto_params::{HostEvent, RELAY_IDLE_TICKS};
    ///
    /// let mut drain = set.take_host_event_drain().expect("the first drain");
    /// let audio = set.audio();
    ///
    /// // A message in the block sets the gain twice.
    /// assert!(audio.edit(gain, -6.04)); // snapped to -6
    /// assert!(audio.edit(gain, -12.0));
    /// assert!(!audio.edit(gain, -12.0), "no change");
    ///
    /// // The tick after the block tells the host the newest value.
    /// let mut heard = Vec::new();
    /// drain.drain(|event| heard.push(event));
    /// drain.tick(|event| heard.push(event));
    /// let newest = HostEvent::Value {
    ///     id: gain,
    ///     normalized: set.decl(gain).kind.normalize(-12.0),
    /// };
    /// assert_eq!(heard, [HostEvent::Begin(gain), newest]);
    ///
    /// // The gesture ends once the value has rested for about a second.
    /// heard.clear();
    /// for _ in 0..RELAY_IDLE_TICKS {
    ///     drain.drain(|event| heard.push(event));
    ///     drain.tick(|event| heard.push(event));
    /// }
    /// assert_eq!(heard, [HostEvent::End(gain)]);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    #[doc(alias = "setValueNotifyingHost")]
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn edit<P: Writable>(&self, param: P, value: P::Value) -> bool {
        self.write_own(param, value, Own::Edit)
    }

    /// Writes `value` as the plugin's own sync from the audio thread, so the
    /// host shows the value and records no automation. Returns whether it
    /// changed the value, and takes `param` and `value` as
    /// [`edit`](Self::edit) does.
    ///
    /// Use it for a change that follows from MIDI that the host records
    /// itself, such as a message that changes an instrument's setting. A
    /// change that the host should record as automation is an
    /// [`edit`](Self::edit). A relayed value of the parameter that waits for
    /// the tick then goes untold, because the store no longer holds it.
    ///
    /// A save writes the new value, so the host also counts its project as
    /// changed. It hears so at the main thread's next tick, and at most about
    /// once a second while such changes go on. Of a parameter made at run
    /// time, which it doesn't list, it hears only that.
    ///
    /// The host is told of this parameter alone, so a sync suits a value that
    /// moves in every block too. A VST3 host is told in the block's output
    /// parameter changes, and an Audio Units host at the main thread's next
    /// tick. If no block runs for half a second, as while the host
    /// doesn't process, a VST3 host is asked to re-read every value instead,
    /// and it may record that. While the user holds the parameter, the host is
    /// told once they let go.
    ///
    /// A plugin that moves its parameters on another thread, for a preset say,
    /// uses [`ProgramParams::sync`], after which the host always re-reads
    /// every value.
    ///
    /// Thread: any, the audio thread included.
    ///
    /// # Examples
    ///
    /// ```
    /// # use hapto_params as sp;
    /// # let set = sp::ParamSet::from_decls([
    /// #     sp::ParamDecl::new("gain", "Gain", sp::Kind::continuous(-60.0, 12.0, 0.1, None), 0.0),
    /// # ])?;
    /// # let gain = set.id("gain").expect("declared");
    /// let mut drain = set.take_host_event_drain().expect("the first drain");
    /// // A controller in the block set the gain.
    /// assert!(set.audio().sync(gain, -6.0));
    /// assert_eq!(set.value(gain), -6.0);
    ///
    /// // The host hears no gesture, which it would record, and it isn't
    /// // asked to re-read every value.
    /// drain.drain(|event| panic!("no gesture: {event:?}"));
    /// assert!(!set.take_rescan());
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn sync<P: Writable>(&self, param: P, value: P::Value) -> bool {
        self.write_own(param, value, Own::Sync)
    }

    /// Whether the host hears a relayed burst of the parameter now. A shell
    /// whose host sends each told value back to the plugin ignores the host's
    /// writes of it meanwhile, so an old value never steps the parameter
    /// back.
    #[doc(hidden)]
    pub fn relaying(&self, id: ParamId) -> bool {
        self.set.host().telling(id)
    }

    /// The plugin's own write from the audio thread: an edit, which the relay
    /// tells the host, or a sync, which the host is shown.
    fn write_own<P: Writable>(&self, param: P, value: P::Value, own: Own) -> bool {
        let named = param.named(Token(()));
        let (cell, listed) = match named.0 {
            Naming::Id(id) => (self.set.cell(id), Some(id)),
            Naming::Store(cell) if self.set.owns(cell) => (cell, Some(cell.id())),
            Naming::Store(cell) if self.set.made(cell) => (cell, None),
            Naming::Store(_) => return false,
        };
        let Some(value) = cell.decl().edit_value(P::encode(value, Token(()))) else {
            return false;
        };
        if value.to_bits() == cell.value().to_bits() {
            return false;
        }
        let host = self.set.host();
        let changes = cell.store_then_publish(value, Origin::Program, || {
            if (listed, own) == (None, Own::Edit) {
                host.mark_unlisted();
            }
        });
        match (listed, own) {
            (Some(id), Own::Edit) => host.relay(id, changes),
            (None, Own::Edit) => {}
            (_, Own::Sync) => self.changed_by_midi(cell, listed),
        }
        true
    }

    /// Tells the host of a value that MIDI changed, which the caller has
    /// stored: the host shows it, if it lists the parameter, and counts its
    /// project as changed.
    fn changed_by_midi(&self, cell: &ParamCell, listed: Option<ParamId>) {
        if let Some(id) = listed {
            self.set.shown.wait(cell, id);
        }
        self.set.host().mark_midi_change();
    }
}

/// How the plugin's own write from the audio thread reaches the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Own {
    /// The relay tells the host, as a gesture.
    Edit,
    /// The host shows it, records nothing and counts its project as changed.
    Sync,
}

mod param_cell;
#[cfg(test)]
mod tests;
mod value_cell;
