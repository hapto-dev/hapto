//! Which preset an instance loaded last, as its saved block's own section
//! records it, and the copy that any thread reads.

use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value as Json};

use super::{CurrentPreset, PresetRef};

/// The key of Hapto's own section, which a save writes into `extra`.
pub(crate) const SECTION: &str = "haptoPreset";

/// What the section records: the preset loaded last, whether it changed
/// since, and the factory preset whose place a host's program list shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) current: Option<PresetRef>,
    pub(crate) modified: bool,
    /// The place of the factory preset that the host's program list shows.
    /// It stays at the last factory preset loaded while a user's preset is
    /// current, because the list has no place for one.
    pub(crate) program: u32,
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
        }
    }

    /// Returns the section that records it, or `null` for the default mark,
    /// which a save then leaves out.
    pub(crate) fn section(&self) -> Json {
        let mut section = Map::new();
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
}

#[derive(Debug, Default)]
struct Counted {
    mark: Mark,
    /// Moves at every change of the mark.
    revision: u64,
    /// Moves at every preset load.
    loads: u64,
}

impl Marks {
    fn lock(&self) -> std::sync::MutexGuard<'_, Counted> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the mark.
    pub(crate) fn get(&self) -> Mark {
        self.lock().mark.clone()
    }

    /// Returns how many times the mark has changed.
    pub(crate) fn revision(&self) -> u64 {
        self.lock().revision
    }

    /// Returns how many presets have loaded.
    pub(crate) fn loads(&self) -> u64 {
        self.lock().loads
    }

    /// Sets the mark, and returns whether it changed.
    pub(crate) fn set(&self, mark: Mark) -> bool {
        let mut counted = self.lock();
        let changed = counted.mark != mark;
        if changed {
            counted.mark = mark;
            counted.revision = counted.revision.wrapping_add(1);
        }
        changed
    }

    /// Sets the mark of a preset that loaded, and counts the load.
    pub(crate) fn set_loaded(&self, mark: Mark) {
        let mut counted = self.lock();
        counted.mark = mark;
        counted.revision = counted.revision.wrapping_add(1);
        counted.loads = counted.loads.wrapping_add(1);
    }
}
