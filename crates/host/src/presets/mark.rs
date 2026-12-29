//! Which preset an instance loaded last, as its saved block's own section
//! records it, and the copy that any thread reads.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value as Json};

use super::{CurrentPreset, PresetRef, Presets};

/// The key of Hapto's own section, which a save writes into `extra`.
pub(crate) const SECTION: &str = "haptoPreset";

/// The fields of the section that this build reads.
const FIELDS: [&str; 3] = ["preset", "modified", "program"];

/// What the section records: the preset loaded last, whether it changed
/// since, and the place that a host's program list showed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) current: Option<PresetRef>,
    pub(crate) modified: bool,
    /// The place in the host's program list of the factory preset loaded
    /// last. The list shows it while no factory preset is current, and the
    /// first program that a VST3 host sets soon after it restores a block is
    /// taken as this one sent back.
    pub(crate) program: u32,
    /// The fields that a newer build wrote and this one doesn't read, which
    /// a save writes back.
    pub(crate) rest: Map<String, Json>,
}

impl Mark {
    /// Returns the mark that `section` records. A section that is absent, or
    /// a field of the wrong type, gives that field's default, so a block from
    /// before presets loads with none current.
    pub(crate) fn read(section: Option<&Json>) -> Mark {
        let Some(Json::Object(section)) = section else {
            return Mark::default();
        };
        let current = section
            .get("preset")
            .and_then(|preset| serde_json::from_value(preset.clone()).ok());
        Mark {
            modified: current.is_some()
                && section.get("modified").and_then(Json::as_bool) == Some(true),
            current,
            program: section
                .get("program")
                .and_then(Json::as_u64)
                .and_then(|program| u32::try_from(program).ok())
                .unwrap_or(0),
            rest: section
                .iter()
                .filter(|(key, _)| !FIELDS.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        }
    }

    /// Returns the section that records it, or `null` for the default mark,
    /// which a save then leaves out.
    pub(crate) fn section(&self) -> Json {
        let mut section = self.rest.clone();
        if let Some(preset) = &self.current {
            let preset = serde_json::to_value(preset).expect("a preset's name always encodes");
            section.insert("preset".into(), preset);
            section.insert("modified".into(), Json::Bool(self.modified));
        }
        if self.program > 0 {
            section.insert("program".into(), Json::from(self.program));
        }
        if section.is_empty() {
            Json::Null
        } else {
            Json::Object(section)
        }
    }

    /// Returns the current preset, as the library reports it.
    pub(crate) fn current(&self) -> Option<CurrentPreset> {
        self.current.clone().map(|preset| CurrentPreset {
            preset,
            modified: self.modified,
        })
    }
}

/// The mark of the block that loaded last, which a load writes on whichever
/// thread it runs, and the counts that tell a reader that it moved.
#[derive(Debug, Default)]
pub(crate) struct Marks {
    inner: Mutex<Counted>,
    /// Set for a plugin with presets, whose saves write the mark as it is
    /// now, not as the session captured it last.
    on: AtomicBool,
}

#[derive(Debug, Default)]
struct Counted {
    mark: Mark,
    /// Moves at every change of the mark.
    revision: u64,
    /// Moves at every block that loads, a host's or a preset's.
    loads: u64,
    /// Moves at every preset that loads, at a save of the user's preset, and
    /// at a rename of the current one: whenever the instance names a preset
    /// that a host didn't.
    named: u64,
}

impl Marks {
    fn lock(&self) -> std::sync::MutexGuard<'_, Counted> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes saves write the mark as it is now, for a plugin with presets.
    pub(crate) fn turn_on(&self) {
        self.on.store(true, Ordering::Release);
    }

    /// Returns whether saves write the mark as it is now.
    pub(crate) fn is_on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    /// Returns the mark.
    pub(crate) fn get(&self) -> Mark {
        self.lock().mark.clone()
    }

    /// Returns the current preset's place among `presets`' factory presets,
    /// when the current preset is a factory preset, modified or not. It
    /// finds the preset by its name, without allocating.
    pub(crate) fn current_factory(&self, presets: &Presets) -> Option<usize> {
        match &self.lock().mark.current {
            Some(PresetRef::Factory(name)) => presets.index_of(name),
            _ => None,
        }
    }

    /// Returns how many times the mark has changed.
    pub(crate) fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// Returns how many blocks have loaded.
    pub(crate) fn loads(&self) -> u64 {
        self.lock().loads
    }

    /// Returns how many times the instance has named a preset.
    pub(crate) fn named(&self) -> u64 {
        self.lock().named
    }

    /// Sets the mark of a block that loaded, and counts the load. A preset
    /// that loaded is named too.
    pub(crate) fn assign(&self, mark: Mark, preset: bool) {
        let mut counted = self.lock();
        counted.mark = mark;
        counted.revision = counted.revision.wrapping_add(1);
        counted.loads = counted.loads.wrapping_add(1);
        if preset {
            counted.named = counted.named.wrapping_add(1);
        }
    }

    /// Makes `preset` current and not modified, as a save or a rename does,
    /// and returns whether the mark changed.
    pub(crate) fn name(&self, preset: Option<PresetRef>) -> bool {
        let mut counted = self.lock();
        let changed = counted.mark.current != preset || counted.mark.modified;
        if changed {
            counted.mark.current = preset;
            counted.mark.modified = false;
            counted.revision = counted.revision.wrapping_add(1);
        }
        counted.named = counted.named.wrapping_add(1);
        changed
    }

    /// Marks the current preset modified, unless a block loaded since the
    /// count `loads`, and returns whether the mark changed.
    pub(crate) fn modify(&self, loads: u64) -> bool {
        let mut guard = self.lock();
        let counted = &mut *guard;
        let mark = &mut counted.mark;
        if counted.loads != loads || mark.current.is_none() || mark.modified {
            return false;
        }
        mark.modified = true;
        counted.revision = counted.revision.wrapping_add(1);
        true
    }
}
