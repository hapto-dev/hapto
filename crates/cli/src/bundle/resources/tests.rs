//! A plugin's listed resources land in a bundle's `Contents/Resources`, or
//! beside an app, under their own names, and a list that can't be copied
//! whole is refused.

use std::fs;
use std::path::PathBuf;

use super::Resources;
use crate::tests::temp;
use crate::workspace::Plugin;

/// Returns a plugin that lists `resources`, in a crate's folder under the
/// test folder `name`. The crate holds `room.wav` and a `presets` folder
/// with a folder inside it, and a `shared` folder beside the crate holds
/// `pack.bin` and a folder named `Presets`.
fn plugin(name: &str, resources: &[&str]) -> Plugin {
    let dir = temp(name).join("crate");
    for (file, text) in [
        ("room.wav", "wav"),
        ("presets/warm.preset", "warm"),
        ("presets/keys/bright.preset", "bright"),
        ("../shared/pack.bin", "pack"),
        ("../shared/Presets/dark.preset", "dark"),
    ] {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        fs::write(path, text).expect("written");
    }
    Plugin {
        resources: resources.iter().map(PathBuf::from).collect(),
        ..Plugin::for_tests("gain", "Gain", dir)
    }
}

/// Removes the test folder that holds `plugin`'s crate.
fn clean_up(plugin: &Plugin) {
    let _ = fs::remove_dir_all(plugin.dir.parent().expect("the test folder"));
}

/// Returns why `plugin`'s resources are refused.
fn refusal(plugin: &Plugin) -> String {
    format!("{:#}", Resources::of(plugin).expect_err("refused"))
}

#[test]
fn a_file_and_a_folder_go_in_under_their_own_names() {
    let plugin = plugin("resources", &["room.wav", "presets/", "../shared/pack.bin"]);
    let bundle = plugin.dir.join("../Gain.vst3");
    Resources::of(&plugin)
        .expect("listed")
        .copy_into_bundle(&bundle)
        .expect("copied");
    for (file, text) in [
        ("room.wav", "wav"),
        ("presets/warm.preset", "warm"),
        ("presets/keys/bright.preset", "bright"),
        // A file from outside the crate, under its name alone.
        ("pack.bin", "pack"),
    ] {
        let copied = bundle.join("Contents/Resources").join(file);
        assert_eq!(fs::read_to_string(copied).expect(file), text, "{file}");
    }
    clean_up(&plugin);
}

#[test]
fn a_folder_that_holds_its_own_copy_is_refused() {
    // The folder above the crate, by its name, which holds the bundle.
    let plugin = plugin("resource-holds-its-copy", &["room.wav"]);
    let test_folder = plugin.dir.parent().expect("the test folder");
    let name = test_folder.file_name().expect("a name");
    let listed = PathBuf::from("../..").join(name);
    let holding = Plugin {
        resources: vec![listed],
        ..Plugin::for_tests("gain", "Gain", &plugin.dir)
    };
    let failed = Resources::of(&holding)
        .expect("listed")
        .copy_into_bundle(&test_folder.join("Gain.vst3"))
        .expect_err("the copy would never end");
    let failed = format!("{failed:#}");
    assert!(
        failed.contains("the folder that it is copied into"),
        "{failed}"
    );
    clean_up(&plugin);
}

#[test]
fn a_read_only_file_s_copy_can_be_written_over() {
    // Windows refuses a copy over a read-only file, and an install copies
    // over the bundle that the last one left.
    let plugin = plugin("read-only-resource", &["room.wav"]);
    let source = plugin.dir.join("room.wav");
    let mut permissions = fs::metadata(&source).expect("there").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&source, permissions).expect("set");
    let folder = plugin.dir.join("../app");
    let resources = Resources::of(&plugin).expect("listed");
    resources.copy_to(&folder).expect("copied");
    let copied = fs::metadata(folder.join("room.wav")).expect("copied");
    assert!(!copied.permissions().readonly());
    resources
        .copy_to(&folder)
        .expect("copied over the first copy");
    clean_up(&plugin);
}

#[cfg(unix)]
#[test]
fn a_script_s_copy_can_still_be_run() {
    use std::os::unix::fs::PermissionsExt as _;

    let plugin = plugin("script-resource", &["room.wav"]);
    let source = plugin.dir.join("room.wav");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o555)).expect("set");
    let folder = plugin.dir.join("../app");
    Resources::of(&plugin)
        .expect("listed")
        .copy_to(&folder)
        .expect("copied");
    let copied = fs::metadata(folder.join("room.wav")).expect("copied");
    assert_eq!(copied.permissions().mode() & 0o777, 0o755);
    clean_up(&plugin);
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_inside_a_listed_folder_is_refused() {
    // A link to the folder above would be copied without end.
    let plugin = plugin("resource-link", &["presets"]);
    let link = plugin.dir.join("presets/above");
    std::os::unix::fs::symlink(&plugin.dir, &link).expect("linked");
    let app = plugin.dir.join("../app");
    let refusal = Resources::of(&plugin)
        .expect("listed")
        .copy_to(&app)
        .expect_err("a folder behind a link");
    assert_eq!(
        refusal.to_string(),
        format!(
            "{} is a link to a folder, which a resource can't hold",
            link.display()
        )
    );
    // Nothing behind the link was copied.
    assert!(!app.join("presets/above").exists());
    clean_up(&plugin);
}

#[test]
fn a_resource_that_can_t_be_read_fails_the_copy_with_its_path() {
    let plugin = plugin("unreadable-resource", &["room.wav"]);
    let resources = Resources::of(&plugin).expect("listed");
    let source = plugin.dir.join("room.wav");
    fs::remove_file(&source).expect("removed");
    let failed = resources
        .copy_to(&plugin.dir.join("../app"))
        .expect_err("nothing to copy");
    let failed = format!("{failed:#}");
    assert!(failed.contains(&source.display().to_string()), "{failed}");
    clean_up(&plugin);
}

#[test]
fn a_resource_that_is_not_there_is_refused_with_its_path() {
    let plugin = plugin("missing-resource", &["room.wav", "impulses/hall.wav"]);
    let refusal = refusal(&plugin);
    let missing = plugin.dir.join("impulses/hall.wav");
    assert!(
        refusal.contains(&missing.display().to_string()),
        "{refusal}"
    );
    assert!(refusal.contains("gain"), "{refusal}");
    clean_up(&plugin);
}

#[test]
fn two_resources_that_take_one_name_are_refused() {
    // Windows and macOS would merge the two folders.
    let plugin = plugin("resource-names", &["presets", "../shared/Presets"]);
    let refusal = refusal(&plugin);
    assert!(refusal.contains("would both be named Presets"), "{refusal}");
    for listed in ["presets", "../shared/Presets"] {
        let path = plugin.dir.join(listed).display().to_string();
        assert!(refusal.contains(&path), "{listed}: {refusal}");
    }
    clean_up(&plugin);
}

#[test]
fn two_names_that_differ_in_the_case_of_any_letter_are_one_name() {
    // Windows and macOS fold every letter's case, not only that of A to Z.
    let listed = ["\u{e4}rger.wav", "../shared/\u{c4}RGER.wav"];
    let plugin = plugin("resource-letters", &listed);
    for listed in listed {
        fs::write(plugin.dir.join(listed), "wav").expect("written");
    }
    let refusal = refusal(&plugin);
    assert!(
        refusal.contains("would both be named \u{c4}RGER.wav"),
        "{refusal}"
    );
    clean_up(&plugin);
}

#[test]
fn a_path_that_ends_in_no_name_is_refused() {
    // The crate's own folder and the one above it, however they are
    // written, among them.
    for listed in ["../shared/..", "..", ".", "./", ""] {
        let plugin = plugin("resource-no-name", &[listed]);
        let refusal = refusal(&plugin);
        assert!(
            refusal.contains(&format!(
                "{listed:?} of gain ends in no file or folder name"
            )),
            "{listed:?}: {refusal}"
        );
        clean_up(&plugin);
    }
}
