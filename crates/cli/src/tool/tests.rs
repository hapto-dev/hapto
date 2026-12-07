//! A `cargo build`'s artifacts are read from its JSON messages: where it
//! wrote each target's files, and whether it wrote them at all. `CI` counts
//! as set only when it isn't empty.

use std::ffi::OsStr;
use std::path::PathBuf;

use super::{Artifact, executable, in_ci};

#[test]
fn ci_is_set_only_by_a_value() {
    assert!(!in_ci(None));
    assert!(!in_ci(Some(OsStr::new(""))), "an empty CI is not set");
    assert!(in_ci(Some(OsStr::new("true"))));
}

#[test]
fn a_binary_s_executable_and_freshness_are_read() {
    let line = r#"{"reason":"compiler-artifact","package_id":"path+file:///w/gain#0.1.0","manifest_path":"/w/gain/Cargo.toml","target":{"kind":["bin"],"crate_types":["bin"],"name":"gain-standalone","src_path":"/w/gain/src/bin/standalone.rs","edition":"2024","doc":true,"doctest":false,"test":true},"profile":{"opt_level":"0","debuginfo":2,"debug_assertions":true,"overflow_checks":true,"test":false},"features":["standalone"],"filenames":["/w/target/x86_64-pc-windows-msvc/debug/gain-standalone.exe","/w/target/x86_64-pc-windows-msvc/debug/gain_standalone.pdb"],"executable":"/w/target/x86_64-pc-windows-msvc/debug/gain-standalone.exe","fresh":true}"#;
    let artifact = Artifact::read(line).expect("an artifact");
    assert_eq!(artifact.target, "gain-standalone");
    assert_eq!(artifact.kinds, ["bin"]);
    assert_eq!(
        artifact.executable,
        Some(PathBuf::from(
            "/w/target/x86_64-pc-windows-msvc/debug/gain-standalone.exe"
        )),
        "where Cargo wrote it, under the target's own folder"
    );
    assert!(artifact.fresh);
    assert_eq!(artifact.manifest, PathBuf::from("/w/gain/Cargo.toml"));
    assert!(artifact.is("gain-standalone", "bin"));
    assert!(!artifact.is("gain-standalone", "lib"));
    assert!(!artifact.is("gain", "bin"));
}

#[test]
fn a_library_s_files_are_read() {
    let line = r#"{"reason":"compiler-artifact","manifest_path":"/w/gain/Cargo.toml","target":{"kind":["cdylib","rlib"],"name":"gain"},"filenames":["/w/target/release/gain.dll","/w/target/release/gain.dll.lib","/w/target/release/libgain.rlib"],"executable":null,"fresh":false}"#;
    let artifact = Artifact::read(line).expect("an artifact");
    assert_eq!(artifact.kinds, ["cdylib", "rlib"]);
    assert_eq!(
        artifact.files[0],
        PathBuf::from("/w/target/release/gain.dll")
    );
    assert_eq!(artifact.executable, None);
    assert!(!artifact.fresh);
}

#[test]
fn a_message_that_names_no_artifact_is_passed_over() {
    for line in [
        r#"{"reason":"build-finished","success":true}"#,
        r#"{"reason":"build-script-executed","package_id":"x"}"#,
        "not JSON at all",
        "",
    ] {
        assert_eq!(Artifact::read(line), None, "{line}");
    }
}

#[test]
fn a_binary_is_found_by_its_name_with_its_executable() {
    let bin = r#"{"reason":"compiler-artifact","manifest_path":"/w/gain/Cargo.toml","target":{"kind":["bin"],"name":"gain-standalone"},"filenames":["/w/target/debug/gain-standalone"],"executable":"/w/target/debug/gain-standalone","fresh":false}"#;
    let lib = r#"{"reason":"compiler-artifact","manifest_path":"/w/gain/Cargo.toml","target":{"kind":["cdylib"],"name":"gain-standalone"},"filenames":["/w/target/debug/libgain_standalone.so"],"executable":null,"fresh":true}"#;
    let artifacts: Vec<Artifact> = [lib, bin]
        .iter()
        .filter_map(|line| Artifact::read(line))
        .collect();
    assert_eq!(
        executable(&artifacts, "gain-standalone").expect("built"),
        (PathBuf::from("/w/target/debug/gain-standalone"), false)
    );
    let missing = executable(&artifacts, "gain").expect_err("not built");
    assert_eq!(missing.to_string(), "cargo build wrote no gain");
}
