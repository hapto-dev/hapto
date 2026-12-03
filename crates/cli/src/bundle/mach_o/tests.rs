//! A macOS bundle's `Info.plist` names the plugin by its id, its file name
//! and its version, and a plugin with no id is refused.

use super::{MINIMUM_MACOS, Universal};
use crate::workspace::Plugin;

fn plugin(id: Option<&str>, version: &str) -> Plugin {
    Plugin {
        id: id.map(str::to_owned),
        version: version.into(),
        ..Plugin::for_tests("gain", "Gain", "/w/gain")
    }
}

#[test]
fn the_bundle_takes_the_plugin_s_id_and_a_version_of_numbers() {
    let universal =
        Universal::of(&plugin(Some("dev.hapto.gain"), "1.2.3-beta.1+7"), "Gain").expect("named");
    assert_eq!(
        universal,
        Universal {
            id: "dev.hapto.gain".into(),
            file: "Gain".into(),
            version: "1.2.3".into(),
        }
    );
}

#[test]
fn a_plugin_with_no_id_has_no_macos_bundle() {
    let refused = Universal::of(&plugin(None, "0.1.0"), "Gain").expect_err("no id");
    let refused = format!("{refused:#}");
    assert!(
        refused.contains("gain") && refused.contains("[package.metadata.hapto]"),
        "{refused}"
    );
}

#[test]
fn the_plist_names_the_bundle_and_escapes_its_text() {
    let universal =
        Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Bass & <Treble>").expect("named");
    let plist = universal.plist();
    for (key, value) in [
        ("CFBundleExecutable", "Bass &amp; &lt;Treble&gt;"),
        ("CFBundleIdentifier", "dev.hapto.tone"),
        ("CFBundleName", "Bass &amp; &lt;Treble&gt;"),
        ("CFBundlePackageType", "BNDL"),
        ("CFBundleVersion", "0.1.0"),
        ("LSMinimumSystemVersion", MINIMUM_MACOS),
    ] {
        let entry = format!("\t<key>{key}</key>\n\t<string>{value}</string>\n");
        assert!(plist.contains(&entry), "{entry} in\n{plist}");
    }
}

/// `plutil -lint`, macOS's own checker of property lists, accepts the file.
#[cfg(target_os = "macos")]
#[test]
fn plutil_accepts_the_plist() {
    let universal =
        Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Bass & <Treble>").expect("named");
    let file = std::env::temp_dir().join(format!("hapto-plist-{}.plist", std::process::id()));
    std::fs::write(&file, universal.plist()).expect("written");
    let status = std::process::Command::new("plutil")
        .arg("-lint")
        .arg(&file)
        .status()
        .expect("plutil runs");
    let _ = std::fs::remove_file(&file);
    assert!(status.success(), "plutil refused the plist");
}
