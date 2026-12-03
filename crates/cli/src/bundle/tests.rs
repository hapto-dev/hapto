//! `cargo hapto build` reads its arguments, lays a bundle out where a host
//! looks, and words a failed copy so the user knows what to do.

use std::io;
use std::path::{Path, PathBuf};

use super::format::Arch;
use super::{
    Folder, Format, Layout, Options, Profile, copy_error, file_name, mirror, module_of, quoted,
};
use crate::tests::temp;
use crate::tool::Artifact;
use crate::workspace::Plugin;

fn parse(args: &[&str]) -> Result<Options, clap::Error> {
    crate::parse_as::<super::Line>(args).map(Options::from)
}

#[test]
fn the_crate_and_flags_are_read() {
    let options = parse(&["-p", "gain", "--no-page", "--install"]).expect("valid");
    assert_eq!(
        options,
        Options {
            package: Some("gain".into()),
            page: false,
            profile: Profile::Release,
            install: Some(Folder::User),
        }
    );
    let options = parse(&["--install-system", "--package", "gain"]).expect("valid");
    assert!(options.page);
    assert_eq!(options.install, Some(Folder::System));
    let options = parse(&["--debug"]).expect("valid");
    assert_eq!((options.package, options.profile), (None, Profile::Debug));
}

#[test]
fn each_profile_builds_with_its_own_arguments() {
    assert_eq!(Profile::Release.cargo_args(), ["--release"]);
    assert!(Profile::Debug.cargo_args().is_empty());
}

#[test]
fn bad_arguments_are_refused() {
    assert!(parse(&["-p"]).is_err(), "-p with no name");
    assert!(parse(&["-p", "gain", "--release"]).is_err(), "unknown flag");
    let both = parse(&["-p", "gain", "--install", "--install-system"]);
    assert!(both.is_err(), "both install folders");
    let twice = parse(&["-p", "gain", "--install", "--install"]);
    assert!(twice.is_err(), "a flag given twice");
}

#[test]
fn a_name_no_file_can_hold_still_lays_the_bundle_out_in_its_folder() {
    let root = Path::new("target/bundle");
    let layout = Layout::of(Format::Pe);
    for name in ["../escape", "C:\\elsewhere", "A/B Gain", "EQ: Pro"] {
        let file = file_name(name).expect("a usable name");
        let (bundle, module) = layout.paths(root, &file, Arch::X86_64);
        assert_eq!(bundle.parent(), Some(root), "{name}");
        assert!(module.starts_with(&bundle), "{name}");
    }
}

#[test]
fn a_name_is_written_as_a_file_name_or_refused() {
    for (name, file) in [
        ("Hapto Example Gain", "Hapto Example Gain"),
        ("A/B Gain", "A-B Gain"),
        ("EQ: Pro", "EQ- Pro"),
        ("C:\\elsewhere", "C--elsewhere"),
        ("Gain...", "Gain"),
        ("Bell\u{7}", "Bell-"),
    ] {
        assert_eq!(file_name(name).unwrap(), file, "{name:?}");
    }
    for name in ["", "   ", "...", "CON", "nul", "Com1"] {
        assert!(file_name(name).is_err(), "{name:?}");
    }
    // A device's name with anything after a dot is the device still, and
    // Windows keeps a 0 and the superscript digits too.
    for name in ["Aux.Send", "nul.txt", "CON .wav", "COM0", "LPT\u{b9}"] {
        assert!(file_name(name).is_err(), "{name:?}");
    }
    for name in ["Auxiliary", "Console", "Con Fuoco", "COM10"] {
        assert!(file_name(name).is_ok(), "{name:?}");
    }
}

/// Returns the words for `error`, met while installing `Gain.vst3` into
/// `folder`.
fn copy_message(error: &io::Error, folder: Folder) -> String {
    let (bundle, installed) = (
        Path::new("target/bundle/Gain.vst3"),
        Path::new("VST3/Gain.vst3"),
    );
    copy_error(error, installed, folder, bundle, installed)
}

#[test]
fn a_held_module_says_to_quit_the_host_on_windows() {
    // Windows' sharing violation, which is a broken pipe elsewhere.
    let held = io::Error::from_raw_os_error(32);
    for folder in [Folder::User, Folder::System] {
        let message = copy_message(&held, folder);
        assert_eq!(
            message.contains("quit the host first"),
            cfg!(windows),
            "{message}"
        );
    }
}

#[test]
fn an_install_removes_what_the_new_bundle_lacks() {
    let dir = temp("mirror");
    let (built, installed) = (dir.join("built"), dir.join("installed"));
    let resources = installed.join("Contents").join("Resources");
    std::fs::create_dir_all(built.join("Contents")).expect("made");
    std::fs::create_dir_all(&resources).expect("made");
    std::fs::write(built.join("Contents").join("module"), "new").expect("written");
    // What an earlier build left, which a host would read.
    std::fs::write(resources.join("moduleinfo.json"), "{}").expect("written");
    mirror(&built, &installed).expect("installed");
    let module = installed.join("Contents").join("module");
    assert_eq!(std::fs::read_to_string(module).expect("read"), "new");
    assert!(!resources.exists(), "the earlier build's folder is gone");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An open file stands in for the module that a host loaded. Windows copies
/// in place, so the test runs on Unix only.
#[cfg(unix)]
#[test]
fn an_install_leaves_the_file_that_a_host_holds_as_it_was() {
    use std::io::Read as _;

    let dir = temp("install");
    let (built, installed) = (dir.join("built"), dir.join("installed"));
    let source = built.join("Contents").join("module");
    std::fs::create_dir_all(built.join("Contents")).expect("made");
    std::fs::write(&source, "old").expect("written");
    mirror(&built, &installed).expect("installed");
    let module = installed.join("Contents").join("module");
    let mut held = std::fs::File::open(&module).expect("opened");
    std::fs::write(&source, "new").expect("written");
    mirror(&built, &installed).expect("installed again");
    let mut seen = String::new();
    held.read_to_string(&mut seen).expect("read");
    assert_eq!(seen, "old", "the host's file is the one it loaded");
    assert_eq!(std::fs::read_to_string(&module).expect("read"), "new");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refused_system_copy_says_how_to_install_with_more_rights() {
    let refused = io::Error::from(io::ErrorKind::PermissionDenied);
    let message = copy_message(&refused, Folder::System);
    let sudo = "sudo mkdir -p 'VST3' && sudo rm -rf 'VST3/Gain.vst3' && sudo cp -R \
                'target/bundle/Gain.vst3' 'VST3/Gain.vst3'";
    if cfg!(windows) {
        assert!(message.contains("administrator"), "{message}");
    } else {
        assert!(message.contains(sudo), "{message}");
    }
    let message = copy_message(&refused, Folder::User);
    assert!(
        !message.contains("administrator") && !message.contains("sudo"),
        "{message}"
    );
}

#[test]
fn a_path_in_the_root_commands_means_nothing_to_the_shell() {
    assert_eq!(quoted(Path::new("VST3/Gain.vst3")), "'VST3/Gain.vst3'");
    assert_eq!(
        quoted(Path::new("VST3/Ka$h's Boom!.vst3")),
        r"'VST3/Ka$h'\''s Boom!.vst3'"
    );
}

#[test]
fn the_module_is_the_one_cargo_wrote_for_the_cdylib() {
    let plugin = Plugin::for_tests("gain", "Gain", "/w/gain");
    let dll = format!(
        "{}gain{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    );
    let under = PathBuf::from("/w/target/x86_64-pc-windows-msvc/release");
    let artifact = |target: &str, kinds: &[&str], files: Vec<PathBuf>| Artifact {
        target: target.into(),
        kinds: kinds.iter().map(|kind| (*kind).to_owned()).collect(),
        files,
        executable: None,
        fresh: false,
        manifest: PathBuf::from("/w/gain/Cargo.toml"),
    };
    let built = [
        artifact(
            "hapto_host",
            &["lib"],
            vec![under.join("libhapto_host.rlib")],
        ),
        artifact(
            "gain",
            &["cdylib", "rlib"],
            vec![under.join(format!("{dll}.lib")), under.join(&dll)],
        ),
    ];
    assert_eq!(module_of(&built, &plugin).unwrap(), under.join(&dll));
    assert!(module_of(&built[..1], &plugin).is_err(), "no cdylib built");
}

#[test]
fn build_checks_what_the_bundle_needs_before_it_starts_anything() {
    let before = include_str!("../bundle.rs")
        .split(") -> Result<Bundle> {")
        .nth(1)
        .and_then(|body| body.split("match plugin.page()").next())
        .unwrap_or_default();
    for check in [
        "file_name(&plugin.name)?",
        "mach_o::Universal::new(workspace, plugin, &file)?",
    ] {
        assert!(
            before.contains(check),
            "{check} comes before the page and the builds"
        );
    }
}
