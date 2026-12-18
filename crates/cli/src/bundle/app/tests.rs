//! The standalone app's places on each system, the binary that it is built
//! from, and the resources that it can't be laid out with.

use std::path::{Path, PathBuf};

use super::{Places, bin, cargo_build};
use crate::bundle::{Format, Profile, Resources};
use crate::helper::HELPER;
use crate::tests::temp;
use crate::workspace::{Plugin, Workspace};

#[test]
fn the_app_is_a_folder_on_windows_and_linux_and_a_bundle_on_macos() {
    let root = Path::new("target/bundle");
    let folder = root.join("Gain");
    assert_eq!(
        Places::new(root, "Gain", Format::Pe),
        Places {
            program: folder.join("Gain.exe"),
            resources: folder.clone(),
            app: folder.clone(),
        }
    );
    assert_eq!(
        Places::new(root, "Gain", Format::Elf),
        Places {
            program: folder.join("Gain"),
            resources: folder.clone(),
            app: folder,
        }
    );
    let app = root.join("Gain.app");
    assert_eq!(
        Places::new(root, "Gain", Format::MachO),
        Places {
            program: app.join("Contents/MacOS/Gain"),
            resources: app.join("Contents/Resources"),
            app,
        }
    );
}

/// The plugin `Gain` in a new folder of the tests' own named by `name`,
/// with a standalone binary, that lists `resources`, each written there as
/// a file.
fn gain(name: &str, resources: &[&str]) -> Plugin {
    let dir = temp(name);
    std::fs::create_dir_all(&dir).expect("made");
    for resource in resources {
        std::fs::write(dir.join(resource), "resource").expect("written");
    }
    Plugin {
        standalone: Some("gain-standalone".to_owned()),
        resources: resources.iter().map(PathBuf::from).collect(),
        ..Plugin::for_tests("gain", "Gain", dir)
    }
}

#[test]
fn the_app_is_built_from_the_crate_s_standalone_binary() {
    let plugin = gain("app-bin", &["room.wav"]);
    let resources = Resources::of(&plugin).expect("listed");
    for format in [Format::Pe, Format::Elf, Format::MachO] {
        let found = bin(&plugin, "Gain", format, &resources).expect("a binary");
        assert_eq!(found, "gain-standalone", "{format:?}");
    }
    let none = Plugin {
        standalone: None,
        ..plugin.clone()
    };
    let refused = bin(&none, "Gain", Format::Pe, &resources).expect_err("no binary");
    assert!(format!("{refused:#}").contains("[[bin]]"), "{refused:#}");
    let _ = std::fs::remove_dir_all(&plugin.dir);
}

#[test]
fn a_resource_named_as_a_file_of_the_app_s_own_is_refused_where_they_share_a_folder() {
    // Windows finds a file whatever its name's case.
    let plugin = gain("app-names", &["gain.EXE", "Gain", HELPER]);
    let resources = Resources::of(&plugin).expect("listed");
    for (format, taken) in [(Format::Pe, "Gain.exe"), (Format::Elf, "Gain")] {
        let refused = bin(&plugin, "Gain", format, &resources).expect_err("one name");
        let refused = format!("{refused:#}");
        assert!(
            refused.contains(&format!("the name of {taken},")),
            "{format:?}: {refused}"
        );
    }
    let helper = Plugin {
        resources: vec![PathBuf::from(HELPER)],
        ..plugin.clone()
    };
    let resources = Resources::of(&helper).expect("listed");
    let refused = bin(&helper, "Gain", Format::Elf, &resources).expect_err("the helper's name");
    assert!(format!("{refused:#}").contains(HELPER), "{refused:#}");
    bin(&helper, "Gain", Format::Pe, &resources).expect("no helper on Windows");
    // A macOS app keeps its resources in a folder of their own.
    let resources = Resources::of(&plugin).expect("listed");
    bin(&plugin, "Gain", Format::MachO, &resources).expect("no shared folder");
    let _ = std::fs::remove_dir_all(&plugin.dir);
}

#[test]
fn the_app_s_build_is_the_standalone_binary_s_without_the_features_that_dev_adds() {
    let workspace = Workspace {
        root: PathBuf::from("/w"),
        target: PathBuf::from("/w/target"),
        packages: Vec::new(),
    };
    let plugin = Plugin::for_tests("gain", "Gain", "/w/gain");
    let args = |profile| -> Vec<String> {
        cargo_build(&workspace, &plugin, profile, "gain-standalone")
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    };
    let debug = ["build", "-p", "gain"];
    let app = ["--bin", "gain-standalone", "--features", "standalone"];
    assert_eq!(args(Profile::Debug), [&debug[..], &app[..]].concat());
    assert_eq!(
        args(Profile::Release),
        [&debug[..], &["--release"], &app[..]].concat()
    );
}
