//! `--sign` is refused before the build when the manifest doesn't say how to
//! sign on this system, or writes it wrong for either one, and where no host
//! checks a signature. The tables that the guide shows are read as Cargo gives
//! them.

use std::path::PathBuf;

use serde_json::{Value as Json, json};

use super::settings::{Notary, Settings, Windows};
use super::{Signer, files_below};
use crate::bundle::Format;
use crate::tests::temp;
use crate::workspace::{Plugin, Workspace};

/// Returns why a run on a system of `format` can't sign a plugin whose
/// manifest has `sign`, with no environment variable set.
fn refusal(format: Format, sign: Json) -> String {
    let workspace = Workspace {
        root: PathBuf::from("/w"),
        target: PathBuf::from("/w/target"),
        packages: Vec::new(),
    };
    let plugin = Plugin {
        sign,
        ..Plugin::for_tests("gain", "Gain", "/w/gain")
    };
    let refused = Signer::with(&workspace, &plugin, format, &|_| None).expect_err("refused");
    format!("{refused:#}")
}

#[test]
fn a_manifest_that_says_nothing_for_this_system_is_refused() {
    for format in [Format::MachO, Format::Pe] {
        let refused = refusal(format, Json::Null);
        assert!(
            refused.contains("gain") && refused.contains("[package.metadata.hapto.sign]"),
            "{refused}"
        );
    }
    let command = json!({ "windows": { "command": ["sign", "{file}"] } });
    let refused = refusal(Format::MachO, command);
    assert!(
        refused.contains("[package.metadata.hapto.sign.macos]"),
        "{refused}"
    );
    let macos = json!({ "macos": { "identity": "i", "notary-profile": "p" } });
    let refused = refusal(Format::Pe, macos);
    assert!(
        refused.contains("[package.metadata.hapto.sign.windows]"),
        "{refused}"
    );
}

#[test]
fn a_run_on_linux_is_refused_whatever_the_manifest_says() {
    for sign in [
        Json::Null,
        json!({ "windows": { "command": ["sign", "{file}"] } }),
    ] {
        let refused = refusal(Format::Elf, sign);
        assert!(refused.contains("Leave it out on Linux"), "{refused}");
    }
}

/// Returns the settings in a crate's manifest that ends with `table`, which
/// Cargo reads.
fn settings_of(table: &str) -> Settings {
    let dir = temp("guide-signing");
    std::fs::create_dir_all(dir.join("src")).expect("made");
    std::fs::write(dir.join("src/lib.rs"), "").expect("written");
    let manifest = format!("[package]\nname = \"gain\"\nedition = \"2024\"\n\n{table}");
    std::fs::write(dir.join("Cargo.toml"), manifest).expect("written");
    let workspace = Workspace::read(&dir).expect("the crate");
    let _ = std::fs::remove_dir_all(&dir);
    let sign = &workspace.packages.first().expect("the crate").hapto_sign;
    Settings::read(sign).expect("settings")
}

#[test]
fn the_tables_that_the_guide_shows_are_read() {
    let accounts = settings_of(include_str!("tests/accounts.toml"));
    let macos = accounts.macos.expect("the macOS table");
    assert!(matches!(macos.notary, Notary::Profile(_)));
    assert!(matches!(
        accounts.windows,
        Some(Windows::ArtifactSigning { .. })
    ));
    let own = settings_of(include_str!("tests/key-and-command.toml"));
    let macos = own.macos.expect("the macOS table");
    assert!(matches!(macos.notary, Notary::Key { .. }));
    assert!(matches!(own.windows, Some(Windows::Command { .. })));
}

#[test]
fn a_mistake_for_the_other_system_shows_here_too() {
    let sign = json!({
        "macos": { "identiy": "i" },
        "windows": { "command": ["sign", "{file}"] }
    });
    let refused = refusal(Format::Pe, sign);
    assert!(refused.contains("`identiy`"), "{refused}");
}

#[test]
fn a_variable_that_is_not_set_is_refused_before_a_tool_runs() {
    let macos = json!({ "identity": "env:IDENTITY", "notary-profile": "env:PROFILE" });
    let refused = refusal(Format::MachO, json!({ "macos": macos }));
    for name in ["IDENTITY", "PROFILE"] {
        assert!(refused.contains(name), "{name} in: {refused}");
    }
    let command = json!({ "windows": { "command": ["sign", "env:PIN", "{file}"] } });
    let refused = refusal(Format::Pe, command);
    assert!(refused.contains("PIN"), "{refused}");
}

#[test]
fn files_at_any_depth_are_found() {
    let dir = temp("files-below");
    std::fs::create_dir_all(dir.join("a/b")).expect("made");
    for file in ["one", "a/two", "a/b/three"] {
        std::fs::write(dir.join(file), "").expect("written");
    }
    let mut found = files_below(&dir).expect("read");
    let none = files_below(&dir.join("not there")).expect("no folder");
    let _ = std::fs::remove_dir_all(&dir);
    let mut expected = ["one", "a/two", "a/b/three"].map(|file| dir.join(file));
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
    assert!(none.is_empty());
}
