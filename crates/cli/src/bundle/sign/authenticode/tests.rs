//! Each program and library of a Windows release is signed once, one that
//! has a signature keeps it, and a tool that signs nothing fails the build.
//! Artifact Signing runs through the newest SDK's `signtool`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

use super::super::settings::{Settings, Variables};
use super::{Authenticode, SERVICE_LIBRARY, find_program, sdk_version};
use crate::bundle::format::certificate::tests::pe_file;
use crate::bundle::{Arch, Format, Layout, Resources, Signer, Site};
use crate::tests::temp;
use crate::workspace::{Plugin, Workspace};

fn arguments(command: &Command) -> Vec<&OsStr> {
    command.get_args().collect()
}

/// Returns the signer of `windows`, the manifest's table, for a plugin in
/// `dir`, where the environment's two folders are `dir` too.
fn signer(dir: &Path, windows: &serde_json::Value) -> anyhow::Result<Authenticode> {
    let settings = Settings::read(&json!({ "windows": windows })).expect("settings");
    let workspace = Workspace {
        root: dir.to_path_buf(),
        target: dir.join("target"),
        packages: Vec::new(),
    };
    let environment = |name: &str| match name {
        "LOCALAPPDATA" | "ProgramFiles(x86)" => Some(dir.as_os_str().to_owned()),
        "ACCOUNT" => Some(OsString::from("example")),
        "PIN" => Some(OsString::from("topsecret {file}")),
        "COMMAND" => Some(OsString::from("sign --pin topsecret")),
        "PATH" => std::env::var_os("PATH"),
        _ => None,
    };
    Authenticode::new(
        &settings.windows.expect("the table"),
        &workspace,
        &Plugin::for_tests("gain", "Gain", dir),
        &mut Variables::new(&environment),
    )
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    std::fs::write(path, bytes).expect("written");
}

#[test]
fn artifact_signing_runs_the_newest_signtool_on_all_files_at_once() {
    let dir = temp("artifact-signing");
    let service = json!({
        "artifact-signing": {
            "endpoint": "https://eus.codesigning.azure.net",
            "account": "env:ACCOUNT",
            "certificate-profile": "release"
        }
    });
    let refused = |what: &str| {
        let refused = format!("{:#}", signer(&dir, &service).expect_err("no tools"));
        assert!(
            refused.contains(what) && refused.contains("winget install"),
            "{refused}"
        );
    };
    refused("Artifact Signing tools aren't installed");
    write(&dir.join(SERVICE_LIBRARY), b"");
    let kits = dir.join("Windows Kits/10/bin");
    // One that is too old, and folders that hold none.
    write(&kits.join("10.0.20348.0/x64/signtool.exe"), b"");
    write(&kits.join("x64/signtool.exe"), b"");
    write(&kits.join("10.0.28000.0/arm64/signtool.exe"), b"");
    refused("no Windows SDK");
    write(&kits.join("10.0.22621.0/x64/signtool.exe"), b"");
    write(&kits.join("10.0.26100.0/x64/signtool.exe"), b"");
    let signer = signer(&dir, &service).expect("the tools");
    let Authenticode::ArtifactSigning(service) = signer else {
        panic!("the service");
    };
    let files = [PathBuf::from("a.vst3"), PathBuf::from("b.dll")];
    let command = service.command(&files);
    let (metadata, text) = &service.metadata;
    // The stand-in for `signtool` is an empty file, which doesn't start.
    let failed = service.sign(&files);
    let written = std::fs::read_to_string(metadata).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failed.is_err(), "nothing was signed");
    assert_eq!(&written, text, "signtool finds the account's file");
    assert!(
        Path::new(command.get_program()).ends_with("10.0.26100.0/x64/signtool.exe"),
        "{command:?}"
    );
    let library = dir.join(SERVICE_LIBRARY);
    let mut expected: Vec<&OsStr> = [
        "sign",
        "/fd",
        "SHA256",
        "/tr",
        "http://timestamp.acs.microsoft.com",
        "/td",
        "SHA256",
        "/dlib",
    ]
    .map(OsStr::new)
    .to_vec();
    expected.extend([library.as_os_str(), "/dmdf".as_ref(), metadata.as_os_str()]);
    expected.extend(files.iter().map(|file| file.as_os_str()));
    assert_eq!(arguments(&command), expected);
    let text: serde_json::Value = serde_json::from_str(text).expect("JSON");
    assert_eq!(
        text,
        json!({
            "Endpoint": "https://eus.codesigning.azure.net",
            "CodeSigningAccountName": "example",
            "CertificateProfileName": "release"
        })
    );
}

#[test]
fn an_sdk_s_folder_is_named_by_four_numbers() {
    assert_eq!(
        sdk_version("10.0.26100.0".as_ref()),
        Some([10, 0, 26100, 0])
    );
    for name in ["x64", "10.0.26100", "10.0.26100.0.1", "10.0.x.0"] {
        assert_eq!(sdk_version(name.as_ref()), None, "{name}");
    }
}

#[test]
fn a_command_gets_the_file_where_the_manifest_puts_it() {
    let dir = temp("signing-command");
    write(&dir.join("tools/sign.cmd"), b"");
    let words = json!([
        "tools/sign.cmd",
        "--in={file}",
        "env:PIN",
        "{file}",
        "plain"
    ]);
    let signer = signer(&dir, &json!({ "command": words }));
    let _ = std::fs::remove_dir_all(&dir);
    let Authenticode::Command(command) = signer.expect("the program is there") else {
        panic!("a command");
    };
    let command = command.command(Path::new("/w/a b.vst3"));
    assert_eq!(
        arguments(&command),
        [
            "--in=/w/a b.vst3",
            "topsecret {file}",
            "/w/a b.vst3",
            "plain"
        ],
        "a variable's value is passed as it is"
    );
    assert_eq!(command.get_program(), dir.join("tools/sign.cmd"));
    assert_eq!(command.get_current_dir(), Some(dir.as_path()));
}

#[test]
fn a_program_is_found_from_the_crate_s_folder_or_on_the_path() {
    let dir = temp("find-program");
    let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    write(&dir.join("bin").join(exe("sign")), b"");
    write(&dir.join("tools/sign.cmd"), b"");
    let search = std::env::join_paths([dir.join("empty"), dir.join("bin")]).expect("a PATH");
    let find = |program: &str| find_program(program, &dir, &search);
    let bare = find("sign");
    let script = find("tools/sign.cmd");
    let missing = [find("sign.cmd"), find("tools/sign"), find("bin")];
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(bare, Some(dir.join("bin").join(exe("sign"))));
    assert_eq!(script, Some(dir.join("tools/sign.cmd")));
    assert_eq!(missing, [None, None, None]);
}

#[test]
fn a_program_that_is_not_there_is_refused_before_the_build_without_its_value() {
    let dir = temp("no-program");
    for (program, words) in [
        ("hapto-no-such-program", "is not on the PATH"),
        ("tools/sign.cmd", "is not there"),
        ("env:COMMAND", "env:COMMAND"),
    ] {
        let command = json!({ "command": [program, "{file}"] });
        let refused = signer(&dir, &command).expect_err("no program");
        let refused = format!("{refused:#}");
        assert!(refused.contains(words), "{words} in: {refused}");
        assert!(!refused.contains("topsecret"), "{refused}");
    }
}

/// Returns a signer whose command is a script in `dir` with the commands of
/// this system's shell, `windows` or `unix`, in which the script's argument
/// is the file and `signed`, beside the script, is a file with a signature.
fn scripted(dir: &Path, windows: &str, unix: &str) -> Signer {
    write(&dir.join("signed"), &pe_file(64, true));
    let command = if cfg!(windows) {
        write(&dir.join("sign.cmd"), format!("@{windows}\r\n").as_bytes());
        json!(["./sign.cmd", "{file}", "env:PIN"])
    } else {
        write(&dir.join("sign.sh"), format!("{unix}\n").as_bytes());
        json!(["sh", "sign.sh", "{file}", "env:PIN"])
    };
    let signer = signer(dir, &json!({ "command": command })).expect("a command");
    Signer::Authenticode(signer)
}

/// Returns a built module in `dir` and a site there, signed by `signer`, whose
/// resources have no signature but for one library that another maker signed.
fn site(dir: &Path, signer: Signer) -> (PathBuf, Site) {
    let module = dir.join("built.dll");
    write(&module, &pe_file(64, false));
    let resources = dir.join("resources");
    write(&resources.join("deep/helper.exe"), &pe_file(32, false));
    let mut others = pe_file(64, true);
    others.push(7);
    write(&resources.join("other.dll"), &others);
    write(&resources.join("room.wav"), b"RIFF");
    let plugin = Plugin {
        resources: vec!["resources".into()],
        ..Plugin::for_tests("gain", "Gain", dir)
    };
    let site = Site {
        root: dir.join("bundle"),
        staging: dir.join("staging"),
        file: "Gain".to_owned(),
        resources: Resources::of(&plugin).expect("listed"),
        signer,
    };
    (module, site)
}

/// Lays out in `dir` the bundle of [`site`]. Returns its module and its
/// resources folder.
fn lay_out(dir: &Path, signer: Signer) -> anyhow::Result<(PathBuf, PathBuf)> {
    let (module, site) = site(dir, signer);
    let layout = Layout::of(Format::Pe);
    let bundle = site.lay_out(layout, &module, Arch::X86_64, |_, _| Ok(()))?;
    let contents = bundle.path.join("Contents");
    Ok((
        contents.join("x86_64-win/Gain.vst3"),
        contents.join("Resources/resources"),
    ))
}

#[test]
fn each_unsigned_program_and_library_is_signed_and_nothing_else() {
    let dir = temp("authenticode");
    let signer = scripted(&dir, "copy /y \"%~dp0signed\" %1 >nul", "cp signed \"$1\"");
    let (module, resources) = lay_out(&dir, signer).expect("laid out");
    let read = |path: PathBuf| std::fs::read(path).expect("a file");
    let signed = pe_file(64, true);
    let module = read(module);
    let helper = read(resources.join("deep/helper.exe"));
    let other = read(resources.join("other.dll"));
    let wav = read(resources.join("room.wav"));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(module, signed);
    assert_eq!(helper, signed);
    assert_eq!(other.last(), Some(&7), "another maker's signature stays");
    assert_eq!(wav, b"RIFF");
}

#[test]
fn the_app_s_program_is_signed_too() {
    let dir = temp("authenticode-app");
    let signer = scripted(&dir, "copy /y \"%~dp0signed\" %1 >nul", "cp signed \"$1\"");
    let (program, site) = site(&dir, signer);
    let app = site
        .lay_out_app(Format::Pe, &program, |_, _| Ok(()))
        .expect("laid out");
    let program = std::fs::read(app.join("Gain.exe")).expect("the program");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(program, pe_file(64, true));
}

#[test]
fn a_command_that_fails_or_signs_nothing_leaves_no_bundle() {
    let dir = temp("authenticode-fails");
    for (windows, unix, words) in [
        ("exit /b 3", "exit 3", "failed"),
        ("rem", "true", "has no signature"),
    ] {
        let refused = lay_out(&dir, scripted(&dir, windows, unix)).expect_err("not signed");
        let refused = format!("{refused:#}");
        assert!(refused.contains(words), "{words} in: {refused}");
        assert!(!refused.contains("topsecret"), "{refused}");
        assert!(!dir.join("bundle").exists(), "nothing moved into place");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
