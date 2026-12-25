//! `cargo hapto build` reads its arguments, narrows a run to the outputs
//! that `--format` names, lays a bundle or the app out without leaving a
//! half-built one, and words failed copies so the user knows what to do.

use std::io;
use std::path::{Path, PathBuf};

use anyhow::anyhow;

use super::format::Arch;
use super::{
    Folder, Format, InstallError, Layout, Options, Output, Processor, Profile, Purpose, Resources,
    RootCopy, Site, copy_error, file_name, joined, mirror, module_of, needs_root, quoted,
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
            only: Vec::new(),
            arch: Vec::new(),
        }
    );
    let options = parse(&["--install-system", "--package", "gain"]).expect("valid");
    assert!(options.page);
    assert_eq!(options.install, Some(Folder::System));
    let options = parse(&["--debug"]).expect("valid");
    assert_eq!((options.package, options.profile), (None, Profile::Debug));
}

#[test]
fn the_formats_are_read_one_by_one_or_as_a_list() {
    let options = parse(&["--format", "vst3,standalone"]).expect("valid");
    assert_eq!(options.only, [Output::Vst3, Output::Standalone]);
    let options = parse(&["--format", "au", "--format", "vst3"]).expect("valid");
    assert_eq!(options.only, [Output::Au, Output::Vst3]);
    assert!(parse(&["--format", "clap"]).is_err(), "no such format");
    assert!(parse(&["--format"]).is_err(), "--format with no name");
}

#[test]
fn the_processors_are_read_one_by_one_or_as_a_list() {
    let options = parse(&["--arch", "x64,arm64ec"]).expect("valid");
    assert_eq!(options.arch, [Processor::X64, Processor::Arm64Ec]);
    let options = parse(&["--arch", "arm64", "--arch", "x64"]).expect("valid");
    assert_eq!(options.arch, [Processor::Arm64, Processor::X64]);
    assert!(parse(&["--arch", "arm64x"]).is_err(), "no such processor");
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
    copy_error(error, Path::new("VST3/Gain.vst3"), folder)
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
fn a_refused_system_copy_needs_root_off_windows_and_an_administrator_on_it() {
    let refused = io::Error::from(io::ErrorKind::PermissionDenied);
    assert_eq!(needs_root(&refused, Folder::System), !cfg!(windows));
    assert!(!needs_root(&refused, Folder::User));
    let other = io::Error::from(io::ErrorKind::NotFound);
    assert!(!needs_root(&other, Folder::System));
    let message = copy_message(&refused, Folder::System);
    assert_eq!(
        message.contains("administrator"),
        cfg!(windows),
        "{message}"
    );
    let message = copy_message(&refused, Folder::User);
    assert!(!message.contains("administrator"), "{message}");
}

/// Returns a copy of the bundle `name` into `folder`, refused for root.
fn root_copy(folder: &str, name: &str, rescan: bool) -> RootCopy {
    RootCopy {
        refusal: format!("{folder}/{name}: Permission denied"),
        bundle: PathBuf::from(format!("target/bundle/{name}")),
        installed: PathBuf::from(format!("{folder}/{name}")),
        rescan,
    }
}

#[test]
fn refused_copies_give_one_set_of_commands_that_rescans_after_a_component() {
    let installs = vec![
        Err(InstallError::NeedsRoot(root_copy(
            "VST3",
            "Gain.vst3",
            false,
        ))),
        Err(InstallError::NeedsRoot(root_copy(
            "Components",
            "Gain.component",
            true,
        ))),
    ];
    let message = format!("{:#}", joined(installs).expect_err("refused"));
    let vst3 = "  sudo mkdir -p 'VST3' && sudo rm -rf 'VST3/Gain.vst3' && sudo cp -R \
                'target/bundle/Gain.vst3' 'VST3/Gain.vst3'\n";
    let component = "  sudo mkdir -p 'Components' && sudo rm -rf 'Components/Gain.component' \
                     && sudo cp -R 'target/bundle/Gain.component' 'Components/Gain.component'\n";
    let commands = format!("{vst3}{component}  killall -9 AudioComponentRegistrar\n");
    assert!(message.contains(&commands), "{message}");
    assert!(
        message.starts_with(
            "VST3/Gain.vst3: Permission denied\nComponents/Gain.component: Permission denied\n"
        ),
        "{message}"
    );
    assert_eq!(message.matches("--install-system needs root").count(), 1);
    let vst3_only = vec![Err(InstallError::NeedsRoot(root_copy(
        "VST3",
        "Gain.vst3",
        false,
    )))];
    let message = format!("{:#}", joined(vst3_only).expect_err("refused"));
    assert!(!message.contains("killall"), "{message}");
}

#[test]
fn every_failed_install_is_reported_with_the_commands_last() {
    let installs = vec![
        Err(InstallError::NeedsRoot(root_copy(
            "VST3",
            "Gain.vst3",
            false,
        ))),
        Ok(()),
        Err(InstallError::Other(anyhow!("killall: not found"))),
    ];
    let message = format!("{:#}", joined(installs).expect_err("failed"));
    let (other, sudo) = (
        message
            .find("killall: not found")
            .expect("the other failure"),
        message.find("sudo").expect("the commands"),
    );
    assert!(other < sudo, "{message}");
    joined(vec![Ok(()), Ok(())]).expect("nothing failed");
}

/// Returns a site under the test folder `name` for bundles named `Gain`,
/// with a module file to lay out.
fn site_with_module(name: &str) -> (Site, PathBuf) {
    let dir = temp(name);
    std::fs::create_dir_all(&dir).expect("made");
    let module = dir.join("built");
    std::fs::write(&module, "new").expect("written");
    let site = Site {
        root: dir.join("bundle"),
        staging: dir.join("staging"),
        file: "Gain".to_owned(),
        resources: Resources::default(),
    };
    (site, module)
}

#[test]
fn a_bundle_moves_into_place_only_once_it_is_whole() {
    let (site, module) = site_with_module("lay-out");
    let layout = Layout::of(Format::Pe);
    let modules = [(module.clone(), Arch::X86_64)];
    let module_in = |bundle: &Path| bundle.join("Contents/x86_64-win/Gain.vst3");
    let first = site
        .lay_out(layout, &modules, |bundle| {
            assert!(bundle.starts_with(&site.staging), "put together aside");
            let folder = layout.module_folder(bundle, Arch::X86_64);
            std::fs::write(folder.join("helper"), "helper").map_err(Into::into)
        })
        .expect("laid out");
    assert_eq!(first.path, site.root.join("Gain.vst3"));
    assert!(first.path.join("Contents/x86_64-win/helper").is_file());
    std::fs::write(&module, "newer").expect("written");
    let failed = site.lay_out(layout, &modules, |_| Err(anyhow!("the signature failed")));
    assert!(failed.is_err());
    let kept = std::fs::read_to_string(module_in(&first.path)).expect("the earlier bundle");
    assert_eq!(kept, "new", "the earlier bundle is left whole");
    let second = site
        .lay_out(layout, &modules, |_| Ok(()))
        .expect("laid out");
    let laid = std::fs::read_to_string(module_in(&second.path)).expect("the new bundle");
    assert_eq!(laid, "newer");
    assert!(
        !second.path.join("Contents/x86_64-win/helper").exists(),
        "a fresh bundle"
    );
    let _ = std::fs::remove_dir_all(site.root.parent().expect("the test folder"));
}

#[test]
fn a_validated_bundle_leaves_the_author_s_alone() {
    let target = Path::new("target");
    let author = Purpose::Author(&[]).root(target);
    assert_eq!(author, target.join("bundle"));
    let validation = Purpose::Validation.root(target);
    assert!(!validation.starts_with(&author), "{}", validation.display());
    assert!(validation.starts_with(target.join("hapto")));
}

#[test]
fn a_bundle_holds_a_module_for_each_processor_and_none_from_an_earlier_build() {
    let (site, module) = site_with_module("lay-out-processors");
    let layout = Layout::of(Format::Pe);
    let arm = module.with_file_name("arm.dll");
    std::fs::write(&arm, "arm").expect("written");
    let both = [(module, Arch::X86_64), (arm, Arch::Arm64Ec)];
    let folders = |bundle: &Path| {
        let mut held: Vec<(String, String)> = std::fs::read_dir(bundle.join("Contents"))
            .expect("the bundle's contents")
            .map(|folder| folder.expect("read").path())
            .map(|folder| {
                let module = std::fs::read_to_string(folder.join("Gain.vst3")).expect("a module");
                let name = folder.file_name().expect("named").to_string_lossy();
                (name.into_owned(), module)
            })
            .collect();
        held.sort();
        held
    };
    let held = |name: &str, module: &str| (name.to_owned(), module.to_owned());
    let laid = site.lay_out(layout, &both, |_| Ok(())).expect("laid out");
    assert_eq!(
        folders(&laid.path),
        [held("arm64ec-win", "arm"), held("x86_64-win", "new")]
    );
    // Nor does it hold one from a build that failed.
    let failed = site.lay_out(layout, &both, |_| Err(anyhow!("a later step failed")));
    assert!(failed.is_err());
    let laid = site
        .lay_out(layout, &both[..1], |_| Ok(()))
        .expect("laid out");
    assert_eq!(folders(&laid.path), [held("x86_64-win", "new")]);
    let _ = std::fs::remove_dir_all(site.root.parent().expect("the test folder"));
}

#[test]
fn a_bundle_holds_the_listed_resources_before_it_is_finished_and_no_others() {
    let (mut site, module) = site_with_module("lay-out-resources");
    let dir = site.root.parent().expect("the test folder").to_path_buf();
    std::fs::write(dir.join("room.wav"), "wav").expect("written");
    let plugin = Plugin {
        resources: vec![PathBuf::from("room.wav")],
        ..Plugin::for_tests("gain", "Gain", &dir)
    };
    site.resources = Resources::of(&plugin).expect("listed");
    let layout = Layout::of(Format::Pe);
    let modules = [(module, Arch::X86_64)];
    let laid = site
        .lay_out(layout, &modules, |bundle| {
            let resource = bundle.join("Contents/Resources/room.wav");
            assert!(resource.is_file(), "there before the bundle is finished");
            Ok(())
        })
        .expect("laid out");
    let resource = laid.path.join("Contents/Resources/room.wav");
    assert_eq!(std::fs::read_to_string(&resource).expect("copied"), "wav");
    site.resources = Resources::default();
    site.lay_out(layout, &modules, |_| Ok(()))
        .expect("laid out");
    assert!(
        !laid.path.join("Contents/Resources").exists(),
        "a build that lists none leaves none"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_bundle_that_a_build_no_longer_makes_is_removed() {
    let (site, module) = site_with_module("removed-bundle");
    let layout = Layout::of(Format::Pe);
    let laid = site
        .lay_out(layout, &[(module, Arch::X86_64)], |_| Ok(()))
        .expect("laid out");
    let removed = site.remove(layout).expect("removed");
    assert_eq!(removed.path, laid.path);
    assert!(!removed.path.exists());
    site.remove(layout).expect("nothing to remove");
    let _ = std::fs::remove_dir_all(site.root.parent().expect("the test folder"));
}

#[test]
fn the_app_moves_into_place_only_once_it_is_whole_with_its_resources_beside_the_program() {
    let (mut site, program) = site_with_module("lay-out-app");
    let dir = site.root.parent().expect("the test folder").to_path_buf();
    std::fs::write(dir.join("room.wav"), "wav").expect("written");
    let plugin = Plugin {
        resources: vec![PathBuf::from("room.wav")],
        ..Plugin::for_tests("gain", "Gain", &dir)
    };
    site.resources = Resources::of(&plugin).expect("listed");
    let first = site
        .lay_out_app(Format::Elf, &program, |app, folder| {
            assert!(app.starts_with(&site.staging), "put together aside");
            assert_eq!(app, folder, "the program is in the app's folder");
            assert!(
                app.join("room.wav").is_file(),
                "there before it is finished"
            );
            std::fs::write(folder.join("helper"), "helper").map_err(Into::into)
        })
        .expect("laid out");
    assert_eq!(first, site.root.join("Gain"));
    let read = |file: &str| std::fs::read_to_string(first.join(file)).expect("laid out");
    assert_eq!(
        (read("Gain"), read("room.wav"), read("helper")),
        ("new".to_owned(), "wav".to_owned(), "helper".to_owned())
    );
    std::fs::write(&program, "newer").expect("written");
    let failed = site.lay_out_app(Format::Elf, &program, |_, _| Err(anyhow!("no helper")));
    assert!(failed.is_err());
    assert_eq!(read("Gain"), "new", "the earlier app is left whole");
    site.resources = Resources::default();
    let windows = site
        .lay_out_app(Format::Pe, &program, |_, _| Ok(()))
        .expect("laid out");
    assert_eq!(windows, first, "the same folder on Windows");
    let beside = std::fs::read_dir(&site.root).expect("the bundles' folder");
    assert_eq!(beside.count(), 1, "the earlier app isn't left beside it");
    assert_eq!(read("Gain.exe"), "newer");
    for gone in ["Gain", "room.wav", "helper"] {
        assert!(!first.join(gone).exists(), "a fresh app, without {gone}");
    }
    site.remove_app(Format::Pe).expect("removed");
    assert!(!first.exists());
    site.remove_app(Format::Pe).expect("nothing to remove");
    let _ = std::fs::remove_dir_all(dir);
}

/// Windows removes no program that is running, though it renames the folder
/// that holds one. So an app that runs is replaced whole, by every build,
/// and removed whole, and what went aside is gone once the programs have
/// ended. A copy of Windows' own `ping` stands in for the app's program.
#[cfg(windows)]
#[test]
fn an_app_that_is_running_is_replaced_and_removed_whole() {
    let (site, program) = site_with_module("lay-out-running");
    let ping = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows' folder"))
        .join("System32")
        .join("ping.exe");
    let lay_out = |program: &Path| site.lay_out_app(Format::Pe, program, |_, _| Ok(()));
    let entries = |folder: &Path| std::fs::read_dir(folder).map_or(0, Iterator::count);
    let app = lay_out(&ping).expect("laid out");
    let in_app = app.join("Gain.exe");
    let run = || {
        std::process::Command::new(&in_app)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
    };
    let mut first = run().expect("the program runs");
    let replaced = lay_out(&program);
    let new = std::fs::read_to_string(&in_app);
    let again = lay_out(&ping);
    let in_root = entries(&site.root);
    let mut second = run().expect("the program runs again");
    let removed = site.remove_app(Format::Pe);
    let gone = !app.exists();
    let held = entries(&site.replaced());
    for running in [&mut first, &mut second] {
        let _ = running.kill();
        let _ = running.wait();
    }
    let after = lay_out(&program);
    let left = entries(&site.replaced());
    let _ = std::fs::remove_dir_all(site.root.parent().expect("the test folder"));
    replaced.expect("replaced while it ran");
    assert_eq!(new.expect("the new program"), "new");
    again.expect("replaced again while the first still ran");
    assert_eq!(in_root, 1, "nothing but the app is beside it");
    removed.expect("removed while it ran");
    assert!(gone, "the app is out of the bundles' folder");
    assert_eq!(held, 2, "only the apps that run are kept aside");
    after.expect("laid out once the programs have ended");
    assert_eq!(left, 0, "what was kept aside is gone");
}

/// Windows renames no folder that holds a file that a program has open. The
/// build then says what to quit, and the app is as it was.
#[cfg(windows)]
#[test]
fn an_app_with_a_file_held_open_stays_and_the_build_says_what_to_quit() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let (site, program) = site_with_module("lay-out-held");
    let lay_out = |program: &Path| site.lay_out_app(Format::Pe, program, |_, _| Ok(()));
    let app = lay_out(&program).expect("laid out");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(app.join("Gain.exe"));
    std::fs::write(&program, "newer").expect("written");
    let refused = lay_out(&program);
    drop(held);
    let kept = std::fs::read_to_string(app.join("Gain.exe"));
    let _ = std::fs::remove_dir_all(site.root.parent().expect("the test folder"));
    let refused = format!("{:#}", refused.expect_err("a file of the app is open"));
    assert!(refused.contains("and build again"), "{refused}");
    assert_eq!(kept.expect("the app is as it was"), "new");
}

#[test]
fn a_move_that_fails_puts_the_earlier_app_back() {
    let (site, program) = site_with_module("move-back");
    let lay_out = |program: &Path| site.lay_out_app(Format::Elf, program, |_, _| Ok(()));
    let app = lay_out(&program).expect("laid out");
    let failed = site.move_in(&site.staging.join("missing"), &app);
    let back = std::fs::read_to_string(app.join("Gain"));
    let _ = std::fs::remove_dir_all(site.root.parent().expect("the test folder"));
    assert!(failed.is_err(), "nothing to move in");
    assert_eq!(back.expect("the earlier app is back"), "new");
}

#[test]
fn run_refuses_what_it_can_before_the_build_and_a_missing_component_before_the_install() {
    let run = include_str!("../bundle.rs")
        .split("pub(crate) fn run(")
        .nth(1)
        .unwrap_or_default();
    // Each call starts its statement, so one in a comment or behind
    // `let _ =` isn't found.
    let at = |call: &str| run.find(call).unwrap_or_else(|| panic!("{call} is in run"));
    let build = at("\n    let bundles = build(\n");
    assert!(at("\n    plan::refuse_undeclared(") < build);
    assert!(at("\n    plan::refuse_install_of_the_app_alone(") < build);
    assert!(at("\n    plan::refuse_arch(") < build);
    let no_component = at("\n    plan::refuse_no_component(");
    assert!(build < no_component && no_component < at("\n        bundles.install(folder)?;"));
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
        .split(") -> Result<Bundles> {")
        .nth(1)
        .and_then(|body| body.split("match plugin.page()").next())
        .unwrap_or_default();
    for check in [
        "file_name(&plugin.name)?",
        "mach_o::Universal::new(workspace, plugin, &file)?",
        "app::bin(plugin, &file, format, &resources)",
    ] {
        assert!(
            before.contains(check),
            "{check} comes before the page and the builds"
        );
    }
}
