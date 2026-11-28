use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::{cmake, exported_type, settings_test, write_settings_test};
use crate::workspace::Plugin;

/// A folder of this name for one run of the tests, empty.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("cargo-hapto-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn the_plugin_a_library_exports_through_the_c_interface_is_found_by_its_export() {
    let source = "#[cfg(feature = \"cabi\")]
hapto_host::export_cabi!( ToneShaper );
";
    assert_eq!(exported_type(source), Some("ToneShaper"));
    assert_eq!(
        exported_type("hapto_host::export_vst3!(Gain);"),
        None,
        "a VST3 export alone"
    );
    assert_eq!(exported_type("export_cabi!(plugin::Gain)"), None, "a path");
    assert_eq!(exported_type("export_cabi!()"), None, "nothing named");
}

#[test]
fn a_crate_without_the_settings_test_gets_one_for_the_plugin_it_exports() {
    let dir = temp("juce-settings");
    fs::create_dir_all(dir.join("src")).expect("a folder");
    let lib = dir.join("src").join("lib.rs");
    fs::write(
        &lib,
        "hapto_host::export_cabi!(MySynth);
",
    )
    .expect("written");
    let plugin = Plugin {
        package: "my-synth".to_owned(),
        name: "My Synth".to_owned(),
        lib: "my_synth".to_owned(),
        dir: dir.clone(),
        lib_source: lib.clone(),
        standalone: None,
        has_param_map_test: false,
        has_juce_settings_test: false,
    };
    let written = write_settings_test(&plugin).expect("written");
    assert_eq!(written, dir.join("tests").join("juce_settings.rs"));
    let test = fs::read_to_string(&written).expect("a file");
    assert!(test.contains("use my_synth::MySynth;"), "{test}");
    assert!(!test.contains("{{"), "every placeholder filled: {test}");
    // A library that exports no plugin through the C interface gets none.
    fs::write(
        &lib,
        "hapto_host::export_vst3!(MySynth);
",
    )
    .expect("written");
    let refused = write_settings_test(&plugin).expect_err("no C interface");
    assert!(refused.to_string().contains("export_cabi!"), "{refused}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_settings_test_is_run_quiet_and_writes_unless_in_ci() {
    let command = settings_test("probe", Path::new("."), None);
    let args: Vec<&OsStr> = command.get_args().collect();
    let expected = ["test", "-p", "probe", "--test", "juce_settings", "--", "-q"];
    assert_eq!(args, expected.map(OsStr::new));
    let blesses = |ci: Option<&str>| {
        settings_test("probe", Path::new("."), ci.map(OsStr::new))
            .get_envs()
            .any(|(key, value)| key == "HAPTO_BLESS" && value == Some(OsStr::new("1")))
    };
    assert!(blesses(None), "written where CI is not set");
    assert!(!blesses(Some("true")), "checked in CI");
}

#[test]
fn the_cmake_names_the_package_its_settings_and_its_workspace() {
    let plugin = Plugin {
        package: "my-synth".to_owned(),
        name: "My Synth 2".to_owned(),
        lib: "my_synth".to_owned(),
        dir: PathBuf::from("/work/plugins/my-synth"),
        lib_source: PathBuf::from("/work/plugins/my-synth/src/lib.rs"),
        standalone: None,
        has_param_map_test: false,
        has_juce_settings_test: true,
    };
    let text = cmake(
        &plugin,
        Path::new("/work"),
        "/hapto/adapters/juce/HaptoJuce.cmake",
    );
    assert!(
        text.contains("include(\"/hapto/adapters/juce/HaptoJuce.cmake\")"),
        "{text}"
    );
    assert!(text.contains("hapto_add_juce_plugin(MySynth2\n"), "{text}");
    assert!(text.contains("PACKAGE my-synth\n"), "{text}");
    assert!(
        text.contains("SETTINGS \"/work/plugins/my-synth/hapto-juce.cmake\""),
        "{text}"
    );
    assert!(
        text.contains("MANIFEST_PATH \"/work/Cargo.toml\""),
        "{text}"
    );
}
