//! The user's presets on disk, where file systems differ: a rename never
//! replaces a file that the list doesn't show or that the file system holds
//! the same as the new name, a save that fails leaves no temporary file,
//! every name that Windows reserves is refused, a
//! name that the check passes saves on every system, two instances that save
//! one name at once each write a whole file, a crash in a rename leaves the
//! preset where the next rename can't replace it, a request names the
//! preset of exactly its name first, and a request for a preset that
//! another instance deleted reads the list again. A name never reaches
//! outside the folder, and files that aren't presets aren't listed.

mod preset_rig;

use std::path::{Path, PathBuf};

use hapto_host::{Parts, Plugin, PresetError};
use preset_rig::{Folder, Rig, Synth, user};
use serde_json::Value as Json;

/// The names of the entries in `folder`, sorted.
fn on_disk(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Returns whether a file in `folder` holds `text`.
fn held(folder: &Path, text: &str) -> bool {
    on_disk(folder).iter().any(|name| {
        std::fs::read_to_string(folder.join(name)).is_ok_and(|content| content.contains(text))
    })
}

/// NTFS upcases final sigma and sigma alike, and APFS folds them together,
/// so "ας" and "ασ" name one file there, though `to_lowercase` keeps them
/// apart.
#[test]
fn a_rename_onto_a_name_that_the_file_system_folds_together_keeps_the_other_preset() {
    let rig = Rig::new();
    rig.ui.write(&rig.synth.params.cutoff, 300.0);
    rig.library.save("ας").expect("saved");
    rig.ui.write(&rig.synth.params.cutoff, 900.0);
    rig.library.save("Other").expect("saved");
    let renamed = rig.library.rename("Other", "ασ");
    assert!(
        matches!(renamed, Err(PresetError::Taken(_))) || rig.library.user().len() == 2,
        "{renamed:?}, {:?}",
        on_disk(&rig.folder.0)
    );
    assert!(held(&rig.folder.0, "300.0"));
}

/// A file that the list skips, because its extension is in upper case, is
/// still the same file as `<name>.json` on Windows and macOS.
#[test]
fn a_rename_onto_an_unlisted_file_of_the_same_name_keeps_that_file() {
    let rig = Rig::new();
    std::fs::create_dir_all(&rig.folder.0).expect("made");
    let bass = r#"{"haptoStateVersion":1,"parameters":{"cutoff":123.0}}"#;
    std::fs::write(rig.folder.0.join("Bass.JSON"), bass).expect("written");
    rig.library.refresh().expect("read");
    assert!(rig.library.user().is_empty());
    rig.library.save("Other").expect("saved");
    // Where case doesn't matter, `Bass.json` is the same file.
    let one_file = rig.folder.0.join("Bass.json").exists();
    let renamed = rig.library.rename("Other", "Bass");
    if one_file {
        assert!(matches!(renamed, Err(PresetError::Taken(_))), "{renamed:?}");
    } else {
        renamed.expect("renamed");
    }
    assert!(held(&rig.folder.0, "123.0"));
    assert!(held(&rig.folder.0, "1000.0"), "the renamed preset too");
}

/// A directory has the preset's file's name, so the rename at the end of a
/// save fails.
#[test]
fn a_save_that_fails_leaves_no_temporary_file() {
    let rig = Rig::new();
    std::fs::create_dir_all(rig.folder.0.join("Pad.json")).expect("made");
    let saved = rig.library.save("Pad");
    assert!(matches!(saved, Err(PresetError::Io(_))), "{saved:?}");
    assert_eq!(on_disk(&rig.folder.0), ["Pad.json"]);
}

/// APFS and HFS+ hold a name's NFC and NFD forms as one, NTFS and ext4 as
/// two.
#[test]
fn a_rename_onto_another_normal_form_of_a_name_keeps_both_presets() {
    let rig = Rig::new();
    rig.ui.write(&rig.synth.params.cutoff, 300.0);
    rig.library.save("Caf\u{e9}").expect("saved");
    rig.ui.write(&rig.synth.params.cutoff, 900.0);
    rig.library.save("Other").expect("saved");
    let renamed = rig.library.rename("Other", "Cafe\u{301}");
    assert!(
        matches!(renamed, Err(PresetError::Taken(_))) || rig.library.user().len() == 2,
        "{renamed:?}"
    );
    assert!(held(&rig.folder.0, "300.0"));
}

/// Microsoft's file naming rules reserve these besides `CON` and the rest.
#[test]
fn every_name_that_windows_reserves_is_refused() {
    let rig = Rig::new();
    for name in [
        "COM\u{b9}",
        "com\u{b2}",
        "COM\u{b3}.x",
        "LPT\u{b9}",
        "LPT\u{b2}",
        "lpt\u{b3}",
        "COM0",
        "LPT0",
        "CONIN$",
        "conout$",
    ] {
        let saved = rig.library.save(name);
        assert!(matches!(saved, Err(PresetError::BadName(_))), "{name}");
    }
    rig.library.save("COM10").expect("not reserved");
}

/// Linux and macOS take 255 bytes for a file's name, which a name of 100
/// characters of three or four bytes each passes.
#[test]
fn a_name_saves_on_every_system_or_is_refused() {
    let rig = Rig::new();
    for name in ["音".repeat(100), "🎹".repeat(51)] {
        let saved = rig.library.save(&name);
        assert!(matches!(saved, Err(PresetError::BadName(_))), "{saved:?}");
    }
    for name in ["音".repeat(66), "🎹".repeat(50), "x".repeat(100)] {
        rig.library.save(&name).expect("saved");
    }
    assert_eq!(rig.library.user().len(), 3);
}

/// Two instances, as two hosts' or two processes' are, save one name at
/// once.
#[test]
fn two_instances_that_save_one_name_at_once_each_write_a_whole_file() {
    let folder = Folder::new();
    let errors = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for thread in 0..2_u16 {
            let (folder, errors) = (&folder, &errors);
            scope.spawn(move || {
                let (params, parts) = Parts::for_plugin::<Synth>().expect("declared");
                let library = parts.presets().clone();
                let ui = parts.ui().clone();
                library.set_folder(folder.0.clone());
                let synth = Synth::new(params, parts);
                for round in 0..200_u16 {
                    let cutoff = 100.0 + f32::from(thread * 1000 + round);
                    ui.write(&synth.params.cutoff, cutoff);
                    if let Err(error) = library.save("Shared") {
                        errors.lock().expect("unpoisoned").push(error.to_string());
                    }
                }
            });
        }
    });
    let errors = errors.into_inner().expect("unpoisoned");
    let text = std::fs::read(folder.0.join("Shared.json")).expect("the file");
    assert!(serde_json::from_slice::<Json>(&text).is_ok());
    assert!(
        errors.is_empty(),
        "{} failed: {:?}",
        errors.len(),
        errors.first()
    );
    assert_eq!(on_disk(&folder.0), ["Shared.json"], "no file left behind");
}

/// A crash between a case-only rename's two steps leaves the preset under
/// a temporary name of its own, which the list skips and no later rename
/// takes.
#[test]
fn a_preset_left_by_a_crash_in_a_case_only_rename_is_kept() {
    let rig = Rig::new();
    std::fs::create_dir_all(&rig.folder.0).expect("made");
    let stranded = r#"{"haptoStateVersion":1,"parameters":{"cutoff":4321.0}}"#;
    std::fs::write(rig.folder.0.join(".renaming.json.saving"), stranded).expect("written");
    std::fs::write(rig.folder.0.join(".Half.json.saving"), "{\"haptoState").expect("written");
    rig.library.refresh().expect("read");
    assert!(rig.library.user().is_empty(), "not listed");
    rig.library.save("lead").expect("saved");
    rig.library.rename("lead", "Lead").expect("renamed");
    rig.library.save("LEAD").expect("saved over it");
    assert!(held(&rig.folder.0, "4321.0"));
    assert_eq!(rig.library.user(), ["LEAD"]);
}

/// A folder where case matters: any on Linux. On Windows and macOS the
/// usual file systems ignore case, so the test has nothing to check there.
fn case_sensitive_folder(name: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let folder = std::env::temp_dir().join(format!("hapto-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("made");
    Some(folder)
}

#[test]
fn a_request_names_the_preset_of_exactly_that_name_before_one_in_another_case() {
    let Some(folder) = case_sensitive_folder("exact") else {
        return;
    };
    let block =
        |cutoff: f32| format!(r#"{{"haptoStateVersion":1,"parameters":{{"cutoff":{cutoff:.1}}}}}"#);
    std::fs::write(folder.join("Pad.json"), block(300.0)).expect("written");
    std::fs::write(folder.join("pad.json"), block(900.0)).expect("written");
    let rig = Rig::new();
    rig.library.set_folder(folder.clone());
    assert_eq!(rig.library.user(), ["Pad", "pad"]);
    rig.load(user("pad"));
    let loaded = rig.synth.params.cutoff.get();
    rig.ui.write(&rig.synth.params.cutoff, 500.0);
    rig.library.save("pad").expect("saved");
    let saved = std::fs::read_to_string(folder.join("Pad.json")).expect("kept");
    rig.library.delete("pad").expect("deleted");
    let left = rig.library.user();
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(loaded, 900.0);
    assert!(
        saved.contains("300.0"),
        "the save over \"pad\" kept \"Pad\""
    );
    assert_eq!(left, ["Pad"]);
}

/// Another instance deleted the preset since this one read the list.
#[test]
fn a_request_for_a_preset_that_is_gone_reads_the_list_again() {
    let rig = Rig::new();
    rig.library.save("Gone").expect("saved");
    std::fs::remove_file(rig.folder.0.join("Gone.json")).expect("deleted");
    assert_eq!(rig.library.user(), ["Gone"]);
    let changes = rig.library.changes();
    assert!(matches!(
        rig.library.load(&user("Gone")),
        Err(PresetError::NotFound(_))
    ));
    assert!(rig.library.user().is_empty());
    assert_ne!(
        rig.library.changes(),
        changes,
        "the page reads the list again"
    );
}

#[test]
fn a_name_never_reaches_outside_the_folder() {
    let rig = Rig::new();
    std::fs::create_dir_all(&rig.folder.0).expect("made");
    let stem = format!(
        "{}-outside",
        rig.folder.0.file_name().expect("named").to_string_lossy()
    );
    let outside = rig.folder.0.with_file_name(format!("{stem}.json"));
    std::fs::write(&outside, r#"{"haptoStateVersion":1,"parameters":{}}"#).expect("written");
    let absolute = outside
        .to_string_lossy()
        .trim_end_matches(".json")
        .to_owned();
    for name in [format!("../{stem}"), format!("..\\{stem}"), absolute] {
        let deleted = rig.library.delete(&name);
        assert!(matches!(deleted, Err(PresetError::NotFound(_))), "{name}");
        let loaded = rig.library.load(&user(&name));
        assert!(matches!(loaded, Err(PresetError::NotFound(_))), "{name}");
        let saved = rig.library.save(&name);
        assert!(matches!(saved, Err(PresetError::BadName(_))), "{name}");
    }
    rig.library.save("Inside").expect("saved");
    let renamed = rig.library.rename("Inside", &format!("../{stem}"));
    assert!(
        matches!(renamed, Err(PresetError::BadName(_))),
        "{renamed:?}"
    );
    assert!(outside.exists());
    let _ = std::fs::remove_file(&outside);
}

#[test]
fn files_that_are_not_presets_are_not_listed_and_one_that_does_not_load_changes_nothing() {
    let rig = Rig::new();
    let folder = &rig.folder.0;
    std::fs::create_dir_all(folder.join("dir.json")).expect("made");
    std::fs::write(folder.join("notes.txt"), "hello").expect("written");
    std::fs::write(folder.join(".hidden.json"), "{}").expect("written");
    std::fs::write(folder.join("array.json"), "[1,2]").expect("written");
    std::fs::write(folder.join("empty.json"), "").expect("written");
    std::fs::write(folder.join("noversion.json"), r#"{"parameters":{}}"#).expect("written");
    rig.library.refresh().expect("read");
    assert_eq!(rig.library.user(), ["array", "empty", "noversion"]);
    for name in ["array", "empty", "noversion"] {
        let loaded = rig.library.load(&user(name));
        assert!(matches!(loaded, Err(PresetError::Load { .. })), "{name}");
    }
    assert_eq!(rig.current(), None);
}

#[test]
fn a_folder_that_cannot_be_used_answers_with_an_io_error() {
    let rig = Rig::new();
    let _ = std::fs::remove_dir_all(&rig.folder.0);
    std::fs::write(&rig.folder.0, "a file where the folder goes").expect("written");
    let refreshed = rig.library.refresh();
    let saved = rig.library.save("Pad");
    let _ = std::fs::remove_file(&rig.folder.0);
    assert!(matches!(refreshed, Err(PresetError::Io(_))));
    assert!(matches!(saved, Err(PresetError::Io(_))));
}
