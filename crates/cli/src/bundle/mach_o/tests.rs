//! A macOS bundle's `Info.plist` names the plugin by its id, its file name
//! and its version, a component's `Info.plist` ends with its
//! `AudioComponents` entry, the app's says that it is an application, and a
//! plugin with no id is refused. A version that can't number a component
//! fails before either bundle is laid out.

use std::path::Path;

use super::{Kind, MINIMUM_MACOS, Universal};
use crate::bundle::component::Component;
use crate::bundle::{Plan, Resources, Signer, Site};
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
        signer: Signer::Local,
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
    let plist = universal.plist(&Kind::Vst3);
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
    assert!(!plist.contains("NSHighResolutionCapable"), "{plist}");
}

#[test]
fn the_app_s_plist_says_that_it_is_an_application() {
    let universal = Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Tone").expect("named");
    let plist = universal.plist(&Kind::App);
    for entry in [
        "\t<key>CFBundleExecutable</key>\n\t<string>Tone</string>\n",
        "\t<key>CFBundleIdentifier</key>\n\t<string>dev.hapto.tone</string>\n",
        "\t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n",
        "\t<key>NSHighResolutionCapable</key>\n\t<true/>\n",
    ] {
        assert!(plist.contains(entry), "{entry} in\n{plist}");
    }
    assert!(!plist.contains("AudioComponents"), "{plist}");
}

#[test]
fn a_component_s_plist_ends_with_its_audio_components_entry() {
    let universal = Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Tone").expect("named");
    let entry = universal.entry(&component("Tone")).expect("a version");
    let plist = universal.plist(&Kind::Component(entry));
    let entry = "\t<key>AudioComponents</key>\n\t<array>\n\t\t<dict>\n\t\t\t<key>type</key>\n\
                 \t\t\t<string>aumu</string>\n";
    assert!(plist.contains(entry), "{plist}");
    let package = "\t<key>CFBundlePackageType</key>\n\t<string>BNDL</string>\n";
    assert!(plist.contains(package), "a host loads it: {plist}");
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
            Plan::of(&[], false),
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
    for kind in [Kind::Vst3, Kind::Component(entry), Kind::App] {
        let plist = universal.plist(&kind);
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
        .lay_out(
            &site(&dir, "Tone"),
            &module,
            Some(component("Tone")),
            Plan::of(&[], false),
        )
        .expect("laid out");
    let vst3 = bundles.vst3.expect("a VST3 bundle");
    let component = bundles.component.expect("a component");
    let mut refused = Vec::new();
    for bundle in [&vst3.path, &component.bundle.path] {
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

/// A run narrowed to the VST3 bundle lays out no component, and leaves alone
/// the one that an earlier run laid out, though the module records one.
#[cfg(target_os = "macos")]
#[test]
fn a_run_narrowed_to_one_bundle_leaves_the_other_as_it_was() {
    use crate::bundle::Output;
    let dir = temp("one-bundle");
    let universal = Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Tone").expect("named");
    let module = std::env::current_exe().expect("this test's own executable");
    let site = site(&dir, "Tone");
    let lay_out = |only: &[Output]| {
        universal
            .lay_out(
                &site,
                &module,
                Some(component("Tone")),
                Plan::of(only, false),
            )
            .expect("laid out")
    };
    let both = lay_out(&[]);
    let component = both.component.expect("a component").bundle.path;
    std::fs::write(component.join("mark"), "earlier").expect("written");
    let narrowed = lay_out(&[Output::Vst3]);
    let kept = component.join("mark").is_file();
    let only_vst3 =
        narrowed.vst3.is_some() && narrowed.component.is_none() && narrowed.stale.is_none();
    let narrowed = lay_out(&[Output::Au]);
    let only_component = narrowed.vst3.is_none() && narrowed.component.is_some();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(kept, "the earlier component is left alone");
    assert!(
        only_vst3 && only_component,
        "each run lays out its one bundle"
    );
}

/// The app is laid out as an app bundle with its `Info.plist`, a `PkgInfo`
/// that names an application, the plugin's resources, and a signature that
/// `codesign` accepts and that covers the resources, and its program starts
/// from there. This test's own executable stands in for the program, and
/// lists its tests when it is started.
#[cfg(target_os = "macos")]
#[test]
fn the_app_holds_the_program_and_the_resources_is_signed_and_starts() {
    let dir = temp("app-bundle");
    let source = dir.join("source");
    std::fs::create_dir_all(source.join("presets")).expect("made");
    std::fs::write(source.join("room.wav"), "wav").expect("written");
    std::fs::write(source.join("presets/warm.preset"), "warm").expect("written");
    let listed = Plugin {
        resources: vec!["room.wav".into(), "presets".into()],
        ..Plugin::for_tests("tone", "Tone", &source)
    };
    let site = Site {
        resources: Resources::of(&listed).expect("listed"),
        ..site(&dir, "Tone")
    };
    let universal = Universal::of(&plugin(Some("dev.hapto.tone"), "0.1.0"), "Tone").expect("named");
    let program = std::env::current_exe().expect("this test's own executable");
    let app = universal.lay_out_app(&site, &program).expect("laid out");
    let contents = app.join("Contents");
    let named = app.ends_with("bundle/Tone.app");
    let info = contents.join("Info.plist").is_file();
    let package = std::fs::read_to_string(contents.join("PkgInfo")).unwrap_or_default();
    let preset = std::fs::read_to_string(contents.join("Resources/presets/warm.preset"));
    let verifies = || {
        std::process::Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(&app)
            .stderr(std::process::Stdio::null())
            .status()
            .expect("codesign runs")
            .success()
    };
    let signed = verifies();
    let started = std::process::Command::new(contents.join("MacOS/Tone"))
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    let changed = std::fs::write(contents.join("Resources/room.wav"), "another");
    let still_signed = verifies();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(named && info, "{}", app.display());
    assert_eq!(package, "APPL????");
    assert_eq!(preset.expect("a listed folder's file"), "warm");
    assert!(signed, "codesign accepts the app");
    assert!(started, "the program starts from the app");
    changed.expect("the resource is there");
    assert!(!still_signed, "the signature covers the resources");
}
