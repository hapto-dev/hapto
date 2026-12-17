//! The resources folder for each place that a plugin's module is found in,
//! and the module of a test, which is the test's program.

use std::path::{Path, PathBuf};

use super::{module_file, resources_folder, resources_of};

/// Returns `parts` joined as one path below the root folder.
fn path(parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(PathBuf::from("/"), |path, part| path.join(part))
}

#[test]
fn a_module_two_folders_below_contents_has_its_bundle_s_resources() {
    for [bundle, contents, folder, module] in [
        ["Gain.vst3", "Contents", "x86_64-win", "Gain.vst3"],
        ["Gain.vst3", "Contents", "aarch64-linux", "Gain.so"],
        ["Gain.vst3", "Contents", "MacOS", "Gain"],
        ["Gain.component", "Contents", "MacOS", "Gain"],
        ["Gain.app", "Contents", "MacOS", "Gain"],
        // Windows and macOS load a bundle whose folder is named in another
        // case.
        ["Gain.vst3", "contents", "x86_64-win", "Gain.vst3"],
    ] {
        assert_eq!(
            resources_of(&path(&["plugins", bundle, contents, folder, module])),
            Some(path(&["plugins", bundle, contents, "Resources"])),
            "{bundle}/{contents}/{folder}/{module}"
        );
    }
}

#[test]
fn a_module_in_no_bundle_has_the_folder_that_it_is_in() {
    for module in [
        // An app on Windows or Linux, and a test.
        path(&["programs", "gain", "gain.exe"]),
        // A VST3 plugin installed as a single file.
        path(&["plugins", "VST3", "Gain.vst3"]),
        // A folder named `Contents` that isn't two above the module.
        path(&["Contents", "Gain.vst3"]),
        path(&["Contents", "a", "b", "Gain.vst3"]),
        // A folder whose name only ends in `Contents`.
        path(&["Old Contents", "x86_64-win", "Gain.vst3"]),
    ] {
        assert_eq!(
            resources_of(&module).as_deref(),
            module.parent(),
            "{module:?}"
        );
    }
}

#[test]
fn a_path_in_no_folder_has_no_resources_folder() {
    assert_eq!(resources_of(Path::new("/")), None);
    assert_eq!(resources_of(Path::new("")), None);
}

#[test]
#[cfg_attr(miri, ignore = "it reads the program's path from the system")]
fn a_test_s_module_is_its_program_and_its_resources_are_beside_it() {
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .expect("the program's path");
    let module = module_file().expect("the module's path");
    assert_eq!(
        std::fs::canonicalize(&module).expect("a module that is there"),
        program
    );
    assert_eq!(
        resources_folder().expect("a folder").as_path(),
        module.parent().expect("a module in a folder")
    );
}
