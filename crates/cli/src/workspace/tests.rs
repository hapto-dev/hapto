//! The workspace is read from `cargo metadata`, and a command finds its
//! plugin by name, by the folder it started in, or as the only one.

use std::path::Path;

use super::{Plugin, Workspace, locked_version};

fn package(name: &str, dir: &str, kinds: &[&str], hapto: Option<&str>) -> serde_json::Value {
    let mut package = serde_json::json!({
        "name": name,
        "version": "0.1.0",
        "manifest_path": format!("{dir}/Cargo.toml"),
        "targets": [
            { "name": "guide", "kind": ["test"] },
            { "name": name, "kind": kinds },
        ],
        "metadata": null,
    });
    if let Some(name) = hapto {
        package["metadata"] = serde_json::json!({ "hapto": { "name": name } });
    }
    package
}

fn workspace(packages: &[serde_json::Value]) -> Workspace {
    Workspace::from_metadata(&serde_json::json!({
        "workspace_root": "/w",
        "target_directory": "/w/target",
        "packages": packages,
    }))
    .expect("valid metadata")
}

fn gain() -> serde_json::Value {
    package(
        "hapto-example-gain",
        "/w/examples/gain",
        &["cdylib", "rlib"],
        Some("Hapto Example Gain"),
    )
}

fn eq() -> serde_json::Value {
    package(
        "hapto-example-eq",
        "/w/examples/eq",
        &["cdylib", "rlib"],
        Some("Hapto Example EQ"),
    )
}

#[test]
fn a_plugin_crate_is_read_from_the_metadata() {
    let workspace = workspace(&[gain()]);
    assert_eq!(workspace.root, Path::new("/w"));
    assert_eq!(workspace.target, Path::new("/w/target"));
    let found = workspace
        .plugin(Some("hapto-example-gain"), Path::new("/elsewhere"))
        .expect("a plugin");
    assert_eq!(
        found,
        Plugin::for_tests(
            "hapto-example-gain",
            "Hapto Example Gain",
            "/w/examples/gain"
        )
    );
}

#[test]
fn the_plugin_s_id_and_version_are_read_from_the_metadata() {
    let mut gain = gain();
    gain["version"] = serde_json::json!("1.2.3");
    gain["metadata"]["hapto"]["id"] = serde_json::json!("dev.hapto.example-gain");
    let plugin = workspace(&[gain])
        .plugin(Some("hapto-example-gain"), Path::new("/elsewhere"))
        .expect("a plugin");
    assert_eq!(plugin.id.as_deref(), Some("dev.hapto.example-gain"));
    assert_eq!(plugin.version, "1.2.3");
}

#[test]
fn the_plugin_s_resources_are_read_from_the_metadata() {
    let mut gain = gain();
    gain["metadata"]["hapto"]["resources"] = serde_json::json!(["room.wav", "../data/presets/"]);
    let plugin = workspace(&[gain])
        .plugin(Some("hapto-example-gain"), Path::new("/elsewhere"))
        .expect("a plugin");
    assert_eq!(
        plugin.resources,
        [Path::new("room.wav"), Path::new("../data/presets/")]
    );
}

#[test]
fn whether_the_app_ships_is_read_from_the_metadata() {
    let plugin = |package: serde_json::Value| {
        workspace(&[package])
            .plugin(Some("hapto-example-gain"), Path::new("/elsewhere"))
            .expect("a plugin")
    };
    assert!(
        !plugin(gain()).ships_standalone,
        "unless the manifest says so"
    );
    for ships in [true, false] {
        let mut gain = gain();
        gain["metadata"]["hapto"]["standalone"] = serde_json::json!(ships);
        assert_eq!(plugin(gain).ships_standalone, ships);
    }
    let mut gain = gain();
    gain["metadata"]["hapto"]["standalone"] = serde_json::json!("yes");
    let refused = Workspace::from_metadata(&serde_json::json!({
        "workspace_root": "/w",
        "target_directory": "/w/target",
        "packages": [gain],
    }))
    .expect_err("refused");
    let message = format!("{refused:#}");
    assert!(
        message.contains("hapto-example-gain") && message.contains("`standalone`"),
        "{message}"
    );
}

#[test]
fn resources_that_are_no_array_of_paths_are_refused() {
    for resources in [
        serde_json::json!("room.wav"),
        serde_json::json!(["room.wav", 7]),
    ] {
        let mut gain = gain();
        gain["metadata"]["hapto"]["resources"] = resources.clone();
        let refused = Workspace::from_metadata(&serde_json::json!({
            "workspace_root": "/w",
            "target_directory": "/w/target",
            "packages": [gain],
        }))
        .expect_err("refused");
        let message = format!("{refused:#}");
        assert!(
            message.contains("hapto-example-gain"),
            "{resources}: {message}"
        );
        assert!(message.contains("`resources`"), "{resources}: {message}");
    }
}

#[test]
fn a_crate_that_is_no_plugin_is_refused_by_name() {
    let tool = package("tool", "/w/tool", &["bin"], None);
    let no_name = package("no-name", "/w/no-name", &["cdylib"], None);
    let workspace = workspace(&[gain(), tool, no_name]);
    let dir = Path::new("/w");
    let refused = |name| {
        format!(
            "{:#}",
            workspace.plugin(Some(name), dir).expect_err("refused")
        )
    };
    assert!(refused("hapto-example-eq").contains("not a crate of this workspace"));
    assert!(refused("tool").contains("no cdylib"));
    assert!(refused("no-name").contains("[package.metadata.hapto]"));
    assert!(Workspace::from_metadata(&serde_json::json!({})).is_err());
}

#[test]
fn with_no_name_the_plugin_is_the_one_the_folder_is_in_or_the_only_one() {
    let both = workspace(&[gain(), eq()]);
    let inside = both
        .plugin(None, Path::new("/w/examples/eq/src"))
        .expect("the EQ's folder");
    assert_eq!(inside.package, "hapto-example-eq");
    let refused = both
        .plugin(None, Path::new("/w"))
        .expect_err("two to pick from");
    assert!(
        format!("{refused:#}").contains("hapto-example-gain, hapto-example-eq"),
        "{refused}"
    );
    let only = workspace(&[gain(), package("tool", "/w/tool", &["bin"], None)]);
    let found = only
        .plugin(None, Path::new("/w/tool"))
        .expect("the only one");
    assert_eq!(found.package, "hapto-example-gain");
    let none = workspace(&[package("tool", "/w/tool", &["bin"], None)]);
    assert!(none.plugin(None, Path::new("/w")).is_err());
}

#[test]
fn the_standalone_binary_is_the_one_that_needs_the_standalone_feature() {
    let mut gain = gain();
    gain["targets"] = serde_json::json!([
        { "name": "hapto_example_gain", "kind": ["cdylib", "rlib"] },
        { "name": "tool", "kind": ["bin"] },
        {
            "name": "hapto-example-gain-standalone",
            "kind": ["bin"],
            "required-features": ["standalone"],
        },
    ]);
    let plugin = workspace(&[gain])
        .plugin(None, Path::new("/w"))
        .expect("a plugin");
    assert_eq!(
        plugin.standalone.as_deref(),
        Some("hapto-example-gain-standalone")
    );
}

#[test]
fn the_locked_version_is_the_one_line_after_the_name() {
    let lockfile = "version = 4\n\n[[package]]\nname = \"hapto-host\"\nversion = \"0.1.0\"\n\
        dependencies = [\n \"vst3\",\n]\n\n[[package]]\nname = \"vst3\"\nversion = \"0.3.0\"\n";
    assert_eq!(locked_version(lockfile, "hapto-host"), Some("0.1.0"));
    assert_eq!(locked_version(lockfile, "vst3"), Some("0.3.0"));
    assert_eq!(locked_version(lockfile, "hapto-params"), None, "not locked");
    let twice = format!("{lockfile}\n[[package]]\nname = \"vst3\"\nversion = \"0.4.0\"\n");
    assert_eq!(locked_version(&twice, "vst3"), None, "two versions");
}
