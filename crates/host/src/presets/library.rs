//! One instance's presets: the factory presets and the user's own, which it
//! lists, loads and saves, and the preset that it loaded last.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use hapto_learn::SESSION_KEY as LEARN;
use hapto_params::{ParamId, ParamSet};
use hapto_session::{ApplyError, Participant, Registration, Section, SessionUi};
use serde_json::Value as Json;

use super::files::{self, same_name};
use super::{CurrentPreset, Mark, PresetError, PresetRef, Presets, SECTION, load_factory};
use crate::{LoadError, SavedState, data_folder};

/// The captures that a tick takes of state that changed since the last one,
/// which a preset's load or save takes first, so that it reads the state as
/// it is now.
pub(crate) trait Pending {
    /// Captures what changed since the last tick, and applies nothing.
    fn capture_pending(&self);
}

/// The presets of one instance of a plugin: its factory presets, the user's
/// own in a folder, and the preset that it loaded last.
///
/// The plugin's [`Parts`](crate::Parts) and its editor's
/// [`EditorParts`](crate::EditorParts) give it, and the page's `usePresets`
/// hook reaches it through them. Clones share it.
///
/// - **Listing.** The factory presets come first, in the order that the plugin
///   declares them, then the user's, sorted by name without regard to case.
///   [`user`](Self::user) returns the names read last, and
///   [`refresh`](Self::refresh) reads the folder again, as the page does when
///   it starts. The library reads it again after each change that it makes.
/// - **Loading.** A preset loads as a host's block does, through the plugin's
///   migration, and keeps the state that [`Presets::with_kept`] says. The
///   parameters change at once, and the sections at the next tick. A load
///   or a save first takes what changed since the last tick, as the tick
///   would, so it keeps or saves a value set just before it.
/// - **The current preset.** The preset loaded last, whether it is modified,
///   and the program that a host's list shows go into the saved block, in a
///   section of Hapto's own, so a project shows them again when it opens. A
///   preset that a host loads through its program list, or that MIDI Program
///   Change loads, is current too.
/// - **Modified.** Once its load has applied, a tick marks the preset
///   modified when a listed parameter that it doesn't keep holds another
///   value than the preset gave it, or a section that it doesn't keep reports
///   a change. It stays modified until a preset loads or the user saves one.
///
/// The user's presets are in `presets` in the plugin's data folder unless
/// [`set_folder`](Self::set_folder) names another, one `<name>.json` each,
/// which holds the saved block without Hapto's own section. A save writes a
/// temporary file of its own and renames it, so a crash or another instance
/// saving at once never leaves half a preset.
///
/// A name can be a file's name on every system: at most 100 characters and
/// 200 bytes of UTF-8, with no control character and none of
/// `\ / : * ? " < > |`, not starting or ending with a space or a dot, and
/// not a name that Windows keeps for a device, such as `CON`, `COM1` or
/// `LPT¹`, with or without an extension. Names that differ only in case are
/// one preset's, and a request takes the one of exactly its name first.
///
/// Thread: main.
///
/// # Examples
///
/// A synth's user saves the current sound, loads a factory preset, and loads
/// their own again:
///
/// ```
#[doc = include_str!("../../doc/presets.rs")]
/// use hapto_host::{Driver, PresetRef};
///
/// let (params, parts) = Parts::for_plugin::<Synth>()?;
/// let driver = Driver::of(&parts);
/// let (library, ui) = (parts.presets().clone(), parts.ui().clone());
/// # let name = format!("hapto-library-doc-{}", std::process::id());
/// # let folder = std::env::temp_dir().join(name);
/// library.set_folder(folder.clone());
/// let synth = Synth::new(params, parts);
///
/// ui.write(&synth.params.cutoff, 300.0);
/// library.save("Dark")?;
/// assert_eq!(library.user(), ["Dark"]);
///
/// library.load(&PresetRef::Factory("Bright".into()))?;
/// driver.tick();
/// assert_eq!(synth.params.cutoff.get(), 8_000.0);
/// let current = library.current().map(|current| current.to_string());
/// assert_eq!(current.as_deref(), Some("Bright"));
///
/// library.load(&PresetRef::User("Dark".into()))?;
/// assert_eq!(synth.params.cutoff.get(), 300.0);
/// # std::fs::remove_dir_all(folder)?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct PresetLibrary {
    inner: Rc<Library>,
}

struct Library {
    presets: Presets,
    /// The plugin's id, which names its data folder.
    id: &'static str,
    saved: Arc<SavedState>,
    set: Arc<ParamSet>,
    /// The folder of the user's presets, once it is known: `None` when the
    /// user's data folder is unknown.
    folder: RefCell<Option<Option<PathBuf>>>,
    /// The user's presets' names, as the folder was read last.
    user: RefCell<Vec<String>>,
    /// The registration of Hapto's own section, for a plugin with presets,
    /// and its participant, which the registration holds weakly.
    registration: Option<(Registration, Rc<RefCell<Marked>>)>,
    /// What the parts' tick would capture, which a load or a save takes
    /// first.
    pending: Weak<dyn Pending>,
    /// Set by the section's apply, so the next tick takes a new baseline.
    rebase: Rc<Cell<bool>>,
    /// What the current preset's load left, which a tick compares with.
    baseline: RefCell<Option<Baseline>>,
    /// The sections that a preset keeps, Hapto's own among them, whose
    /// changes don't make it modified. Made once, so a tick allocates
    /// nothing.
    kept_sections: Vec<&'static str>,
    /// The marks' counts that a tick saw last.
    seen_loads: Cell<u64>,
    seen_revision: Cell<u64>,
    changes: Cell<u64>,
}

/// The state that a preset's load left, which a change from marks it
/// modified.
struct Baseline {
    /// Each listed parameter that the preset doesn't keep, with its value.
    values: Vec<(ParamId, f32)>,
    /// The session's count of changes to the sections that it doesn't keep.
    sections: u64,
    /// The marks' count of loads when it was taken. A load on another
    /// thread since then makes it stale.
    loads: u64,
}

/// Hapto's own section: the marks of the saved state, captured and applied.
struct Marked {
    saved: Arc<SavedState>,
    rebase: Rc<Cell<bool>>,
}

impl Participant for Marked {
    fn capture(&self) -> Section {
        self.saved.marks().get().section()
    }

    /// Takes a new baseline at the next tick. The load that stored the
    /// section set the marks from it already, and a save of the user's
    /// preset since may have set them again, which the capture after this
    /// apply keeps.
    fn apply(&mut self, _section: Option<&Section>) -> Result<(), ApplyError> {
        self.rebase.set(true);
        Ok(())
    }
}

/// Writes `value`, a number that holds an `f32` exactly, as a save writes
/// one, as the shortest number that loads as the same `f32`. Any other value
/// stays as it is.
fn shortest(value: &mut Json) {
    let Some(wide) = value.as_f64().filter(|_| value.is_f64()) else {
        return;
    };
    let narrow = wide as f32;
    if f64::from(narrow) != wide {
        return;
    }
    let short = narrow
        .to_string()
        .parse::<f64>()
        .ok()
        .filter(|short| (*short as f32).to_bits() == narrow.to_bits())
        .and_then(serde_json::Number::from_f64);
    if let Some(short) = short {
        *value = Json::Number(short);
    }
}

/// Returns the name in `names` that `name` names: the one of exactly that
/// name, or else the first one in another case, as a folder where case
/// matters may hold both.
pub(super) fn named<'a>(names: &'a [String], name: &str) -> Option<&'a str> {
    names
        .iter()
        .find(|found| *found == name)
        .or_else(|| names.iter().find(|found| same_name(found, name)))
        .map(String::as_str)
}

impl std::fmt::Debug for PresetLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresetLibrary")
            .field("factory", &self.inner.presets.factory().len())
            .field("user", &self.inner.user.borrow().len())
            .finish_non_exhaustive()
    }
}

impl PresetLibrary {
    /// Returns the library of the plugin whose id is `id` and whose presets
    /// are `presets`, over its saved state, and registers Hapto's own section
    /// with `session` for a plugin with presets. A load or a save runs
    /// `pending` first.
    pub(crate) fn new(
        presets: Presets,
        id: &'static str,
        saved: &Arc<SavedState>,
        session: &SessionUi,
        pending: Weak<dyn Pending>,
    ) -> PresetLibrary {
        let rebase = Rc::new(Cell::new(false));
        let registration = (!presets.is_none()).then(|| {
            saved.marks().turn_on();
            let marked = Rc::new(RefCell::new(Marked {
                saved: Arc::clone(saved),
                rebase: Rc::clone(&rebase),
            }));
            // The section is registered before the plugin registers any, so
            // its key is free.
            let registration = session
                .register(SECTION, &marked)
                .expect("Hapto registers its preset section first");
            (registration, marked)
        });
        PresetLibrary {
            inner: Rc::new(Library {
                presets,
                id,
                set: Arc::clone(saved.set()),
                saved: Arc::clone(saved),
                folder: RefCell::new(None),
                user: RefCell::new(Vec::new()),
                registration,
                pending,
                rebase,
                baseline: RefCell::new(None),
                kept_sections: [LEARN, SECTION]
                    .into_iter()
                    .chain(presets.keeps().iter().copied())
                    .collect(),
                seen_loads: Cell::new(0),
                seen_revision: Cell::new(0),
                changes: Cell::new(0),
            }),
        }
    }

    /// Returns the plugin's presets as it declares them.
    pub fn presets(&self) -> Presets {
        self.inner.presets
    }

    /// Returns the names of the user's presets, as the folder was read last,
    /// sorted without regard to case.
    pub fn user(&self) -> Vec<String> {
        self.inner.user.borrow().clone()
    }

    /// Returns the preset loaded last, and whether it is modified, or `None`
    /// before any.
    pub fn current(&self) -> Option<CurrentPreset> {
        self.inner.saved.marks().get().current()
    }

    /// Returns a count that goes up whenever the list, the current preset or
    /// whether it is modified may have changed, so a page reads them again
    /// only then.
    pub fn changes(&self) -> u64 {
        self.inner.changes.get()
    }

    /// Returns the folder of the user's presets.
    ///
    /// # Errors
    ///
    /// [`PresetError::NoFolder`] when the user's data folder is unknown and
    /// none was set.
    pub fn folder(&self) -> Result<PathBuf, PresetError> {
        let mut folder = self.inner.folder.borrow_mut();
        folder
            .get_or_insert_with(|| {
                data_folder(self.inner.id)
                    .ok()
                    .map(|folder| folder.join("presets"))
            })
            .clone()
            .ok_or(PresetError::NoFolder)
    }

    /// Keeps the user's presets in `folder` from now on, and reads it, as a
    /// test does, or a plugin that keeps them in the user's documents.
    pub fn set_folder(&self, folder: PathBuf) {
        *self.inner.folder.borrow_mut() = Some(Some(folder));
        let _ = self.refresh();
    }

    /// Reads the folder of the user's presets again.
    ///
    /// # Errors
    ///
    /// [`PresetError::NoPresets`] for a plugin without presets,
    /// [`PresetError::NoFolder`] when the folder is unknown, and
    /// [`PresetError::Io`] when it can't be read. The list is then empty.
    pub fn refresh(&self) -> Result<(), PresetError> {
        let names = self.require().and_then(|()| {
            let folder = self.folder()?;
            Ok(files::list(&folder)?)
        });
        let (names, result) = match names {
            Ok(names) => (names, Ok(())),
            Err(error) => (Vec::new(), Err(error)),
        };
        self.keep_names(names);
        result
    }

    /// Keeps `names` as the user's presets, and counts a change when they
    /// differ from the ones kept before.
    fn keep_names(&self, names: Vec<String>) {
        let changed = *self.inner.user.borrow() != names;
        if changed {
            *self.inner.user.borrow_mut() = names;
            self.bump();
        }
    }

    /// Loads `preset`, as the user chooses it.
    ///
    /// The parameters take the preset's values at once, and its sections
    /// apply at the next tick. It becomes the current preset, not modified.
    ///
    /// # Errors
    ///
    /// [`PresetError::NotFound`] for a preset of no such name, after which
    /// the list is read again, since another instance may have deleted it,
    /// [`PresetError::Io`] for a user's preset that can't be read, and
    /// [`PresetError::Load`] for a block that doesn't load, which then
    /// changes nothing. [`PresetError::NoPresets`] for a plugin without
    /// presets.
    pub fn load(&self, preset: &PresetRef) -> Result<(), PresetError> {
        self.require()?;
        self.capture_pending();
        let presets = self.inner.presets;
        let saved = &self.inner.saved;
        let (loaded, preset) = match preset {
            PresetRef::Factory(name) => {
                let index = presets.index_of(name);
                let loaded = index.and_then(|index| load_factory(saved, presets, index));
                (loaded, preset.clone())
            }
            PresetRef::User(name) => {
                let folder = self.folder()?;
                let found = self.find(&folder, name)?;
                let bytes = std::fs::read(files::path(&folder, &found))?;
                let preset = PresetRef::User(found);
                let now = saved.marks().get();
                let mark = Mark {
                    current: Some(preset.clone()),
                    modified: false,
                    program: now.program,
                    rest: now.rest,
                };
                (
                    Some(saved.load_preset(&bytes, presets.keeps(), mark)),
                    preset,
                )
            }
        };
        match loaded {
            None => Err(PresetError::NotFound(preset)),
            Some(Err(error)) => Err(PresetError::Load { preset, error }),
            Some(Ok(())) => {
                self.bump();
                Ok(())
            }
        }
    }

    /// Loads the factory preset at `index`, as a host's program list or MIDI
    /// Program Change chooses it, after what changed since the last tick is
    /// captured. `None` when no preset is at `index`.
    pub(crate) fn load_at(&self, index: usize) -> Option<Result<(), LoadError>> {
        self.capture_pending();
        let loaded = load_factory(&self.inner.saved, self.inner.presets, index);
        if let Some(Ok(())) = loaded {
            self.bump();
        }
        loaded
    }

    /// Saves the state as the user's preset `name`, replacing one of the same
    /// name, the one of exactly that name first, or else one in another
    /// case, which takes the new spelling. It becomes the current preset,
    /// not modified.
    ///
    /// # Errors
    ///
    /// [`PresetError::BadName`] for a name that can't be a file's on every
    /// system ([`PresetLibrary`] lists the rules), and
    /// [`PresetError::NoFolder`] and [`PresetError::Io`] as for a load.
    pub fn save(&self, name: &str) -> Result<(), PresetError> {
        self.require()?;
        let name = files::checked(name)?;
        self.capture_pending();
        let folder = self.folder()?;
        let names = files::list(&folder)?;
        let old = named(&names, name);
        files::write(&folder, name, old, &self.file())?;
        self.set_current(Some(PresetRef::User(name.to_owned())));
        self.take_baseline();
        self.refresh()
    }

    /// Renames the user's preset `name` to `to`. The current preset follows
    /// it.
    ///
    /// # Errors
    ///
    /// [`PresetError::Taken`] when another preset has the name `to`, or a
    /// file that the list doesn't show has its file's name, and otherwise
    /// as [`save`](Self::save) and [`load`](Self::load).
    pub fn rename(&self, name: &str, to: &str) -> Result<(), PresetError> {
        self.require()?;
        let to = files::checked(to)?;
        let folder = self.folder()?;
        let from = self.find(&folder, name)?;
        let names = files::list(&folder)?;
        if names
            .iter()
            .any(|other| same_name(other, to) && *other != from)
        {
            return Err(PresetError::Taken(to.to_owned()));
        }
        if from != to {
            files::rename(&folder, &from, to).map_err(|error| match error.kind() {
                std::io::ErrorKind::AlreadyExists => PresetError::Taken(to.to_owned()),
                _ => PresetError::Io(error),
            })?;
        }
        let current = self.inner.saved.marks().get().current;
        if current == Some(PresetRef::User(from)) {
            self.set_current(Some(PresetRef::User(to.to_owned())));
        }
        self.refresh()
    }

    /// Deletes the user's preset `name`. A current preset that it was stays
    /// current, as a document stays open when its file goes.
    ///
    /// # Errors
    ///
    /// As [`rename`](Self::rename).
    pub fn delete(&self, name: &str) -> Result<(), PresetError> {
        self.require()?;
        let folder = self.folder()?;
        let found = self.find(&folder, name)?;
        files::delete(&folder, &found)?;
        self.refresh()
    }

    /// Runs the library's part of the parts' tick, after the session's pass:
    /// it takes a new baseline after a load applied, and marks the current
    /// preset modified when its state changed since.
    pub(crate) fn tick(&self) {
        let Some((registration, _)) = &self.inner.registration else {
            return;
        };
        let marks = self.inner.saved.marks();
        let loads = marks.loads();
        if self.inner.seen_loads.replace(loads) != loads {
            // A block loaded, a host's or a preset's: its own baseline comes
            // with its apply.
            self.inner.baseline.borrow_mut().take();
        }
        let revision = marks.revision();
        if self.inner.seen_revision.replace(revision) != revision {
            self.bump();
        }
        if self.inner.rebase.take() {
            self.take_baseline();
            return;
        }
        let Some(loads) = self.moved() else {
            return;
        };
        self.inner.baseline.borrow_mut().take();
        // Not when a block loaded on another thread since the baseline,
        // whose apply takes a new one.
        if marks.modify(loads) {
            registration.changed();
            self.inner.seen_revision.set(marks.revision());
            self.bump();
        }
    }

    /// Returns the marks' count of loads when the baseline was taken, if the
    /// state moved from it. A preset that is current and not modified yet
    /// has a baseline.
    fn moved(&self) -> Option<u64> {
        let baseline = self.inner.baseline.borrow();
        let baseline = baseline.as_ref()?;
        let set = &self.inner.set;
        let moved = baseline
            .values
            .iter()
            .any(|&(id, value)| set.value(id).to_bits() != value.to_bits())
            || self.section_changes() != baseline.sections;
        moved.then_some(baseline.loads)
    }

    /// Takes the state now as the current preset's baseline, if a preset is
    /// current and not modified.
    fn take_baseline(&self) {
        let marks = self.inner.saved.marks();
        // Counted first, so a load that lands while the values are read
        // makes the baseline stale.
        let loads = marks.loads();
        let mark = marks.get();
        let baseline = (mark.current.is_some() && !mark.modified).then(|| {
            let set = &self.inner.set;
            let keeps = self.inner.presets.keeps();
            let kept = |id: ParamId| set.bypass() == Some(id) || keeps.contains(&set.decl(id).key);
            Baseline {
                values: set
                    .ids()
                    .filter(|&id| !kept(id))
                    .map(|id| (id, set.value(id)))
                    .collect(),
                sections: self.section_changes(),
                loads,
            }
        });
        *self.inner.baseline.borrow_mut() = baseline;
    }

    /// Returns the session's count of changes to the sections that a preset
    /// doesn't keep.
    fn section_changes(&self) -> u64 {
        let kept = &self.inner.kept_sections;
        self.inner.saved.session().changes_except(kept)
    }

    /// Makes `preset` current, not modified, keeping the program.
    fn set_current(&self, preset: Option<PresetRef>) {
        if self.inner.saved.marks().name(preset)
            && let Some((registration, _)) = &self.inner.registration
        {
            registration.changed();
        }
        self.bump();
    }

    /// Captures what changed since the last tick, as the tick would.
    fn capture_pending(&self) {
        if let Some(pending) = self.inner.pending.upgrade() {
            pending.capture_pending();
        }
    }

    /// Returns the block that a user's preset file holds: the state as a save
    /// writes it, without Hapto's own section, written for a person to read,
    /// indented, with each parameter's value as the shortest number that
    /// loads as the same `f32` (0.35 where a host's save writes
    /// 0.3499999940395355).
    fn file(&self) -> Vec<u8> {
        let Ok(Json::Object(mut block)) = serde_json::from_slice::<Json>(&self.inner.saved.save())
        else {
            unreachable!("a save always writes a JSON object");
        };
        if let Some(Json::Object(extra)) = block.get_mut("extra") {
            extra.remove(SECTION);
            if extra.is_empty() {
                block.remove("extra");
            }
        }
        if let Some(Json::Object(parameters)) = block.get_mut("parameters") {
            parameters.values_mut().for_each(shortest);
        }
        if let Some(Json::Object(entries)) = block.get_mut("runTime") {
            for entry in entries.values_mut() {
                if let Some(value) = entry.get_mut("value") {
                    shortest(value);
                }
            }
        }
        let mut bytes = serde_json::to_vec_pretty(&block).expect("a JSON object always encodes");
        bytes.push(b'\n');
        bytes
    }

    /// Returns the name of the user's preset in `folder` that `name` names,
    /// as [`named`] finds it. When none has it, the list is kept as read.
    fn find(&self, folder: &Path, name: &str) -> Result<String, PresetError> {
        let names = files::list(folder)?;
        if let Some(found) = named(&names, name) {
            return Ok(found.to_owned());
        }
        self.keep_names(names);
        Err(PresetError::NotFound(PresetRef::User(name.to_owned())))
    }

    /// Returns `Ok` for a plugin with presets.
    fn require(&self) -> Result<(), PresetError> {
        if !self.inner.presets.is_none() {
            Ok(())
        } else {
            Err(PresetError::NoPresets)
        }
    }

    fn bump(&self) {
        self.inner
            .changes
            .set(self.inner.changes.get().wrapping_add(1));
    }
}
