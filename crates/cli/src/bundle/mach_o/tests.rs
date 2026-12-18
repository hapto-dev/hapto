//! A macOS bundle's `Info.plist` names the plugin by its id, its file name
//! and its version, a component's `Info.plist` ends with its
//! `AudioComponents` entry, and a plugin with no id is refused. A version
//! that can't number a component fails before either bundle is laid out.

use std::path::Path;

use super::{MINIMUM_MACOS, Universal};
use crate::bundle::component::Component;
use crate::bundle::{Resources, Site};
use crate::tests::temp;
use crate::workspace::Plugin;

fn plugin(id: Option<&str>, version: &str) -> Plugin {
    Plugin {
        id: id.map(str::to_owned),
        version: version.into(),
        ..Plugin::for_tests("gain", "Gain", "/w/gain")
    }
}

/// The component that the record of an instrument named `name` describes.
fn component(name: &str) -> Component {
    let record = format!("hapto-au 1\0aumu\0SmTn\0Hapt\0Hapto\0{name}\0Synthesizer\0");
    Component::parse(record.as_bytes()).expect("a record")
}

/// Returns a site under the folder `dir` for bundles named `file`.
fn site(dir: &Path, file: &str) -> Site {
    Site {
        root: dir.join("bundle"),
        staging: dir.join("staging"),
        file: file.to_owned(),
        resources: Resources::default(),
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
            au_version: Some(0x01_02_03),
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
    let plist = universal.plist(None);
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
    assert!(!plist.contains("AudioComponents"), "{plist}");
}

#[test]
fn a_component_s_plist_ends_with_its_audio_components_entry() {
    let universal = Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Tone").expect("named");
    let entry = universal.entry(&component("Tone")).expect("a version");
    let plist = universal.plist(Some(entry));
    let entry = "\t<key>AudioComponents</key>\n\t<array>\n\t\t<dict>\n\t\t\t<key>type</key>\n\
                 \t\t\t<string>aumu</string>\n";
    assert!(plist.contains(entry), "{plist}");
    assert!(
        plist.ends_with("\t\t</dict>\n\t</array>\n</dict>\n</plist>\n"),
        "{plist}"
    );
}

#[test]
fn a_version_that_can_t_number_the_component_fails_before_either_bundle_is_laid_out() {
    let dir = temp("too-large");
    let universal =
        Universal::of(&plugin(Some("dev.hapto.tone"), "1.256.0"), "Tone").expect("named");
    assert_eq!(universal.au_version, None);
    let refused = universal
        .lay_out(
            &site(&dir, "Tone"),
            Path::new("no-module"),
            Some(component("Tone")),
        )
        .expect_err("too large");
    assert!(format!("{refused:#}").contains("1.256.0"), "{refused:#}");
    assert!(!dir.exists(), "nothing was laid out");
}

/// `plutil -lint`, macOS's own checker of property lists, accepts each file.
#[cfg(target_os = "macos")]
#[test]
fn plutil_accepts_the_plists() {
    let dir = temp("plist");
    std::fs::create_dir_all(&dir).expect("made");
    let universal =
        Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Bass & <Treble>").expect("named");
    let entry = universal
        .entry(&component("Bass & <Treble>"))
        .expect("a version");
    let file = dir.join("Info.plist");
    let mut refused = Vec::new();
    for entry in [None, Some(entry)] {
        let plist = universal.plist(entry);
        std::fs::write(&file, &plist).expect("written");
        let status = std::process::Command::new("plutil")
            .arg("-lint")
            .arg(&file)
            .status()
            .expect("plutil runs");
        if !status.success() {
            refused.push(plist);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(refused.is_empty(), "plutil refused {refused:#?}");
}

/// The VST3 bundle and the component's are laid out from one module, each
/// with its `Info.plist` and a signature that `codesign` accepts. This test's
/// own executable stands in for the module.
#[cfg(target_os = "macos")]
#[test]
fn both_bundles_hold_the_module_and_are_signed() {
    let dir = temp("both-bundles");
    let universal = Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Tone").expect("named");
    let module = std::env::current_exe().expect("this test's own executable");
    let bundles = universal
        .lay_out(&site(&dir, "Tone"), &module, Some(component("Tone")))
        .expect("laid out");
    let component = bundles.component.expect("a component");
    let mut refused = Vec::new();
    for bundle in [&bundles.vst3.path, &component.bundle.path] {
        let whole = ["MacOS/Tone", "Info.plist", "PkgInfo"]
            .iter()
            .all(|file| bundle.join("Contents").join(file).is_file());
        // The signature goes into the module, so its bytes differ from the
        // build's, and `codesign` checks that it covers them.
        let signed = std::process::Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(bundle)
            .status()
            .expect("codesign runs")
            .success();
        if !(whole && signed) {
            refused.push((bundle.clone(), whole, signed));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(refused.is_empty(), "(bundle, whole, signed): {refused:?}");
}
