//! `cargo hapto dev` and `build` find the `hapto-webview` that a build links,
//! and put its helper where the editor looks for it.

use std::path::{Path, PathBuf};

use super::{HELPER, needed_by, put_beside, webview_of};
use crate::bundle::Format;
use crate::tests::temp;
use crate::tool::Artifact;

fn artifact(target: &str, kind: &str, manifest: &str) -> Artifact {
    Artifact {
        target: target.into(),
        kinds: vec![kind.into()],
        files: Vec::new(),
        executable: None,
        fresh: true,
        manifest: PathBuf::from(manifest),
    }
}

#[test]
fn the_hapto_webview_that_a_build_links_is_found_by_its_manifest() {
    let webview = "/hapto/crates/webview/Cargo.toml";
    let built = [
        artifact("hapto_host", "lib", "/hapto/crates/host/Cargo.toml"),
        artifact("hapto_webview", "lib", webview),
        artifact("gain-standalone", "bin", "/gain/Cargo.toml"),
    ];
    assert_eq!(webview_of(&built), Some(Path::new(webview)));
    // Only an ELF module or app, on Linux, runs its page in the helper.
    assert_eq!(needed_by(Format::Elf, &built), Some(Path::new(webview)));
    assert_eq!(needed_by(Format::Pe, &built), None);
    // An app with no page links no hapto-webview, and needs no helper.
    assert_eq!(webview_of(&built[..1]), None);
}

#[test]
fn the_helper_goes_beside_the_app_again_only_when_it_was_rebuilt() {
    let dir = temp("helper");
    std::fs::create_dir_all(dir.join("target")).expect("made");
    let built = dir.join("target").join("built");
    let folder = dir.join("app");
    let beside = || std::fs::read_to_string(folder.join(HELPER)).expect("read");
    let build = |text: &str| {
        // Cargo replaces the file when it rebuilds the helper.
        let _ = std::fs::remove_file(&built);
        std::fs::write(&built, text).expect("written");
    };
    build("first");
    put_beside(&built, false, &folder).expect("put");
    assert_eq!(beside(), "first", "a missing helper is put there");
    build("second");
    put_beside(&built, false, &folder).expect("put");
    assert_eq!(beside(), "first", "an unchanged build is left as it is");
    put_beside(&built, true, &folder).expect("put");
    assert_eq!(beside(), "second", "a rebuilt helper replaces the last one");
    let _ = std::fs::remove_dir_all(&dir);
}
