//! A preset's load: a saved block that keeps some of the instance's own
//! state.

use hapto_learn::SESSION_KEY as LEARN;
use serde_json::{Map, Value as Json};

use super::run_time::KEY as RUN_TIME;
use super::{LoadError, SavedState, trimmed};
use crate::presets::{Mark, SECTION as PRESET_SECTION};

impl SavedState {
    /// Loads the preset whose block is `bytes`, as [`load`](Self::load)
    /// loads a host's block, and records `mark` as the preset loaded.
    ///
    /// The block is upgraded by the plugin's migration first. Then the state
    /// that a preset keeps replaces the preset's own, from the block that a
    /// save would write now: the bypass parameter, MIDI learn's section, the
    /// learned mapping of each parameter made at run time, and each
    /// parameter, run-time path and section named in `keeps`. What the
    /// instance doesn't hold is taken out of the preset too, so it stays as
    /// it is. `mark`'s section replaces the preset's own.
    ///
    /// Thread: any but audio.
    ///
    /// # Errors
    ///
    /// As [`load`](Self::load): the preset changes nothing then.
    pub(crate) fn load_preset(
        &self,
        bytes: &[u8],
        keeps: &[&str],
        mark: Mark,
    ) -> Result<(), LoadError> {
        let bytes = trimmed(bytes)?;
        let mut last = self.last();
        let (mut root, versions) = self.read(bytes)?;
        // The instance's own block, under the same lock, so no load lands
        // between it and the preset's.
        let Ok(Json::Object(now)) = serde_json::from_str::<Json>(&self.write(&last)) else {
            unreachable!("a save always writes a JSON object");
        };
        let bypass = self.set.bypass().map(|id| self.set.decl(id).key);
        let parameters: Vec<&str> = bypass.into_iter().chain(keeps.iter().copied()).collect();
        let sections: Vec<&str> = [LEARN].into_iter().chain(keeps.iter().copied()).collect();
        keep(&mut root, &now, "parameters", &parameters);
        keep(&mut root, &now, RUN_TIME, keeps);
        keep(&mut root, &now, "extra", &sections);
        keep_learned(&mut root, &now);
        set_entry(&mut root, "extra", PRESET_SECTION, Some(mark.section()));
        self.assign(&mut last, root, versions)?;
        self.marks().set_loaded(mark);
        Ok(())
    }
}

/// Puts each of `keys` of the object `field` of `now` into the same object of
/// `root`, and takes the ones that `now` lacks out of it.
fn keep(root: &mut Map<String, Json>, now: &Map<String, Json>, field: &str, keys: &[&str]) {
    for key in keys {
        let kept = now.get(field).and_then(|object| object.get(*key)).cloned();
        set_entry(root, field, key, kept);
    }
}

/// Gives each entry of `root`'s `runTime` the learned mapping that `now`
/// holds for its path, or none.
fn keep_learned(root: &mut Map<String, Json>, now: &Map<String, Json>) {
    let Some(Json::Object(entries)) = root.get_mut(RUN_TIME) else {
        return;
    };
    for (path, entry) in entries.iter_mut() {
        let Json::Object(entry) = entry else {
            continue;
        };
        let learned = now
            .get(RUN_TIME)
            .and_then(|entries| entries.get(path))
            .and_then(|entry| entry.get("learned"))
            .cloned();
        match learned {
            Some(learned) => entry.insert("learned".into(), learned),
            None => entry.remove("learned"),
        };
    }
}

/// Sets `key` of the object `field` of `root` to `value`, or takes it out for
/// `None` or `null`. A field that isn't an object gets one when there is a
/// value to put in it, and one left empty is taken out, so a block that had
/// none keeps none.
fn set_entry(root: &mut Map<String, Json>, field: &str, key: &str, value: Option<Json>) {
    let value = value.filter(|value| !value.is_null());
    match (root.get_mut(field), value) {
        (Some(Json::Object(object)), Some(value)) => {
            object.insert(key.to_owned(), value);
        }
        (Some(Json::Object(object)), None) => {
            object.remove(key);
            if object.is_empty() && field != "parameters" {
                root.remove(field);
            }
        }
        // A field of another type is the block's own problem, which the load
        // reports for `parameters` and ignores for the rest.
        (Some(_), _) | (None, None) => {}
        (None, Some(value)) => {
            root.insert(
                field.to_owned(),
                Json::Object(Map::from_iter([(key.to_owned(), value)])),
            );
        }
    }
}
