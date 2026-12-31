//! The Arm64X module's link takes the Arm64 half and its exports, and its
//! arguments change whenever the half does, because Cargo links again only
//! then.

use std::path::Path;

use super::{EXPORTS, crate_types, link_args, write_exports};
use crate::tests::temp;
use crate::workspace::Plugin;

#[test]
fn the_link_takes_the_arm64_half_and_exports_its_entry_points() {
    let args = link_args(
        Path::new("My Plugins/1.def"),
        Path::new("My Plugins/gain.lib"),
    );
    assert_eq!(
        args,
        [
            "-C",
            "link-arg=/machine:arm64x",
            "-C",
            "link-arg=/defArm64Native:My Plugins/1.def",
            "-C",
            "link-arg=My Plugins/gain.lib",
        ]
    );
}

#[test]
fn the_exports_file_has_another_name_when_the_arm64_half_changes() {
    let dir = temp("arm64x-exports");
    let folder = dir.join("exports");
    let half = dir.join("gain.lib");
    std::fs::create_dir_all(&dir).expect("made");
    let write = |content: &str| {
        std::fs::write(&half, content).expect("written");
        write_exports(&folder, &half).expect("written")
    };
    let first = write("one");
    assert_eq!(write("one"), first, "the same half");
    let second = write("two");
    assert_ne!(second, first, "another half");
    assert_eq!(std::fs::read_to_string(&second).expect("there"), EXPORTS);
    assert!(!first.exists(), "the earlier file is removed");
    assert!(write_exports(&folder, &dir.join("none.lib")).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_arm64_build_makes_a_static_library_beside_the_plugin_s_own_crate_types() {
    let types = |own: &[&str]| {
        crate_types(&Plugin {
            crate_types: own.iter().map(|&kind| kind.to_owned()).collect(),
            ..Plugin::for_tests("gain", "Gain", "/w/gain")
        })
    };
    assert_eq!(types(&["cdylib", "rlib"]), "cdylib,rlib,staticlib");
    assert_eq!(types(&["cdylib"]), "cdylib,staticlib");
    assert_eq!(types(&["staticlib", "cdylib"]), "staticlib,cdylib");
}
