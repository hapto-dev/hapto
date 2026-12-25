//! `cargo hapto info` reads each tool's version, judges it against the
//! oldest that works, and reports each line with what to do. A fake machine
//! answers for the programs, variables and files of each system, and the
//! check of this machine finds what built these tests.

use std::collections::{BTreeSet, HashMap};
use std::env::consts::{ARCH, OS};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::machine::{Machine, RunError, ThisMachine};
use super::{
    Found, Line, Need, OLDEST_MACOS, OLDEST_NODE, OLDEST_PIPEWIRE, OLDEST_WEBVIEW2, Problem,
    SDK_KEY, System, Verdict, Version, WEBVIEW2_KEYS, XKBCOMMON_X11, check, first_version,
    found_query, found_tool, host, is_libclang, ldconfig_tag, lists, missing_tools, msvc_component,
    needs, outcome, reg_value, report, sdk_folder, webview2_version,
};
use crate::tests::source;

/// A machine that answers what a test gives it: each command's output by its
/// program's file stem and its arguments, the environment, and the files and
/// programs, from which it makes the folders.
#[derive(Debug, Default)]
struct Fake {
    runs: HashMap<String, Result<String, RunError>>,
    vars: HashMap<String, OsString>,
    files: BTreeSet<PathBuf>,
    programs: BTreeSet<PathBuf>,
}

impl Fake {
    /// Has `command`, a program's stem and its arguments, write `output`.
    fn answers(mut self, command: &str, output: &str) -> Fake {
        self.runs.insert(command.to_owned(), Ok(output.to_owned()));
        self
    }

    /// Has `command` fail, writing `said`.
    fn fails(mut self, command: &str, said: &str) -> Fake {
        let failed = Err(RunError::Failed(said.to_owned()));
        self.runs.insert(command.to_owned(), failed);
        self
    }

    /// Sets the environment variable `name`.
    fn sets(mut self, name: &str, value: impl AsRef<OsStr>) -> Fake {
        self.vars.insert(name.to_owned(), value.as_ref().to_owned());
        self
    }

    /// Adds the file `path`.
    fn holds(mut self, path: impl AsRef<Path>) -> Fake {
        self.files.insert(path.as_ref().to_owned());
        self
    }

    /// Adds the program `path`, a file that may be run.
    fn holds_program(mut self, path: impl AsRef<Path>) -> Fake {
        self.programs.insert(path.as_ref().to_owned());
        self
    }

    /// Returns every file, programs included.
    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.iter().chain(&self.programs)
    }
}

impl Machine for Fake {
    fn run(&self, program: impl AsRef<OsStr>, args: &[&str]) -> Result<String, RunError> {
        let stem = Path::new(program.as_ref()).file_stem().unwrap_or_default();
        let command = std::iter::once(stem.to_string_lossy().into_owned())
            .chain(args.iter().map(|arg| (*arg).to_owned()))
            .collect::<Vec<_>>()
            .join(" ");
        self.runs
            .get(&command)
            .cloned()
            .unwrap_or(Err(RunError::NotFound))
    }

    fn var(&self, name: &str) -> Option<OsString> {
        self.vars.get(name).cloned()
    }

    fn is_file(&self, path: &Path) -> bool {
        self.paths().any(|file| file == path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.paths()
            .any(|file| file.starts_with(path) && file != path)
    }

    fn is_program(&self, path: &Path) -> bool {
        self.programs.contains(path)
    }

    fn entries(&self, folder: &Path) -> Vec<String> {
        let names: BTreeSet<String> = self
            .paths()
            .filter_map(|file| file.strip_prefix(folder).ok())
            .filter_map(|rest| rest.components().next())
            .map(|first| first.as_os_str().to_string_lossy().into_owned())
            .collect();
        names.into_iter().collect()
    }
}

fn version(text: &str) -> Found {
    Found::Version(text.to_owned())
}

/// Returns a `PATH` of `folders`.
fn path_of(folders: &[&str]) -> OsString {
    std::env::join_paths(folders).expect("folders without the separator")
}

/// What `rustc -vV` writes for a toolchain at `release` that builds for
/// `host`.
fn rustc_about(release: &str, host: &str) -> String {
    format!(
        "rustc {release} (4a4ef493e 2026-11-26)\nbinary: rustc\nhost: {host}\nrelease: {release}\n"
    )
}

/// What `reg query` writes for the value `name` of the type `REG_SZ`.
fn reg(key: &str, name: &str, value: &str) -> String {
    format!("\r\n{key}\r\n    {name}    REG_SZ    {value}\r\n\r\n")
}

/// The command that asks vswhere for the C++ build tools of `arch`.
fn vswhere(arch: &str) -> String {
    let component = msvc_component(arch);
    format!(
        "vswhere -latest -prerelease -products * -requires {component} -property \
         installationVersion"
    )
}

/// The Windows SDK's folder that the fake registry names.
const SDK_ROOT: &str = r"C:\Program Files (x86)\Windows Kits\10\";

/// Returns the file of a Windows SDK at `version` for the processor folder
/// `folder`, in `kind`'s folder, `um` or `ucrt`.
fn sdk_file(version: &str, kind: &str, folder: &str, file: &str) -> PathBuf {
    Path::new(SDK_ROOT)
        .join("Lib")
        .join(version)
        .join(kind)
        .join(folder)
        .join(file)
}

/// Returns `ldconfig -p`'s line for `file` in `folder`, for this processor.
fn ldconfig(file: &str, folder: &str) -> String {
    let tag = ldconfig_tag(ARCH).unwrap_or("x86-64");
    format!("\t{file} (libc6,{tag}) => {folder}/{file}\n")
}

/// Returns a Windows machine that has everything that Hapto needs.
fn set_up_windows() -> Fake {
    let sdk = "10.0.26100.0";
    Fake::default()
        .answers(
            "rustc -vV",
            &rustc_about("1.101.0", "x86_64-pc-windows-msvc"),
        )
        .answers(&vswhere("x86_64"), "18.13.12503.80\r\n")
        .answers(&vswhere("arm64ec"), "18.13.12503.80\r\n")
        .answers("rustc --print sysroot", "/rust\r\n")
        .holds("/rust/lib/rustlib/aarch64-pc-windows-msvc/lib/libstd.rlib")
        .holds("/rust/lib/rustlib/arm64ec-pc-windows-msvc/lib/libstd.rlib")
        .answers(
            &format!("reg query {SDK_KEY} /v KitsRoot10"),
            &reg(SDK_KEY, "KitsRoot10", SDK_ROOT),
        )
        .holds(sdk_file(sdk, "um", "x64", "kernel32.lib"))
        .holds(sdk_file(sdk, "ucrt", "x64", "ucrt.lib"))
        .answers("node --version", "v22.14.0\r\n")
        .answers("npm --version", "11.19.1\r\n")
        .answers(
            &format!("reg query {} /v pv", WEBVIEW2_KEYS[0]),
            &reg(WEBVIEW2_KEYS[0], "pv", "143.0.3650.80"),
        )
        .sets("PATH", path_of(&["/tools"]))
        .holds_program("/tools/pluginval.exe")
}

/// Returns a Linux machine that has everything that Hapto needs.
fn set_up_linux() -> Fake {
    let mut listed = String::from("1534 libs found in cache `/etc/ld.so.cache'\n");
    listed.push_str(&ldconfig(XKBCOMMON_X11, "/lib/x86_64-linux-gnu"));
    listed.push_str(&ldconfig("libclang-18.so", "/lib/x86_64-linux-gnu"));
    Fake::default()
        .answers(
            "rustc -vV",
            &rustc_about("1.101.0", "x86_64-unknown-linux-gnu"),
        )
        .answers("cc --version", "cc (Ubuntu 15.2.0-4ubuntu4) 15.2.0\n")
        .answers("node --version", "v22.14.0\n")
        .answers("npm --version", "11.19.1\n")
        .answers("pkg-config --version", "1.8.1\n")
        .answers("pkg-config --modversion alsa", "1.2.15\n")
        .answers("pkg-config --modversion gtk+-3.0", "3.24.51\n")
        .answers("pkg-config --modversion webkit2gtk-4.1", "2.50.1\n")
        .answers("pkg-config --modversion libpipewire-0.3", "1.6.0\n")
        .answers("ldconfig -p", &listed)
        .holds("/usr/lib/llvm-18/lib/clang/18/include/stddef.h")
        .sets("PATH", path_of(&["/usr/bin"]))
        .holds_program("/usr/bin/pluginval")
}

/// Returns a Mac that has everything that Hapto needs.
fn set_up_mac() -> Fake {
    Fake::default()
        .answers("rustc -vV", &rustc_about("1.101.0", "aarch64-apple-darwin"))
        .answers("rustc --print sysroot", "/rust\n")
        .holds("/rust/lib/rustlib/aarch64-apple-darwin/lib/libstd.rlib")
        .holds("/rust/lib/rustlib/x86_64-apple-darwin/lib/libstd.rlib")
        .answers(
            "xcrun clang --version",
            "Apple clang version 17.0.0 (clang-1700.0.13.5)\nTarget: arm64-apple-darwin25.3.0\n",
        )
        .answers("node --version", "v22.14.0\n")
        .answers("npm --version", "11.19.1\n")
        .answers("sw_vers -productVersion", "26.3\n")
        .sets("PLUGINVAL", "/Applications/pluginval.app")
        .holds_program("/Applications/pluginval.app/Contents/MacOS/pluginval")
}

/// Returns the line named `name`.
fn line<'a>(lines: &'a [Line], name: &str) -> &'a Line {
    lines
        .iter()
        .find(|line| line.name == name)
        .unwrap_or_else(|| panic!("no line {name}: {lines:?}"))
}

/// Returns each line's name and status.
fn statuses(lines: &[Line]) -> Vec<(&'static str, String)> {
    lines
        .iter()
        .map(|line| (line.name, line.verdict.status()))
        .collect()
}

/// Returns `names`, each with the status `status`.
fn each(names: &[&'static str], status: &str) -> Vec<(&'static str, String)> {
    names
        .iter()
        .map(|name| (*name, status.to_owned()))
        .collect()
}

#[test]
fn a_version_is_the_first_word_that_starts_with_numbers_joined_by_dots() {
    let rustc = rustc_about("1.101.0", "x86_64-pc-windows-msvc");
    assert_eq!(first_version(&rustc), Some("1.101.0"));
    assert_eq!(host(&rustc), Some("x86_64-pc-windows-msvc"));
    assert_eq!(first_version("v22.14.0\n"), Some("22.14.0"), "node");
    assert_eq!(
        first_version("cc (Ubuntu 15.2.0-4ubuntu4) 15.2.0\n"),
        Some("15.2.0")
    );
    assert_eq!(
        first_version("18.13.12503.80\r\n"),
        Some("18.13.12503.80"),
        "vswhere"
    );
    assert_eq!(first_version("26.3\n"), Some("26.3"), "sw_vers");
    assert_eq!(first_version("built on 2026-11-26, 7 times"), None);
    assert_eq!(first_version(""), None);
}

#[test]
fn a_version_keeps_its_first_three_numbers_and_writes_a_patch_only_when_it_has_one() {
    assert_eq!(Version::parse("1.101.0"), Some(Version::new(1, 101, 0)));
    assert_eq!(Version::parse("14.0"), Some(Version::new(14, 0, 0)));
    assert_eq!(Version::parse("26"), Some(Version::new(26, 0, 0)));
    assert_eq!(
        Version::parse("143.0.3650.80"),
        Some(Version::new(143, 0, 3650))
    );
    for text in ["", ".1", "1.", "1..2", "v1.2", "1.2-beta"] {
        assert_eq!(Version::parse(text), None, "{text}");
    }
    assert_eq!(Version::new(1, 101, 0).to_string(), "1.101");
    assert_eq!(Version::new(14, 0, 0).to_string(), "14.0");
    assert_eq!(Version::new(0, 3, 49).to_string(), "0.3.49");
}

#[test]
fn node_s_floor_is_the_one_of_each_major_version_that_vite_8_takes() {
    let new_enough = |text: &str| {
        Version::parse(text)
            .expect("a version")
            .is_at_least(&OLDEST_NODE)
    };
    for old in ["18.19.1", "20.18.3", "21.7.3", "22.11.0"] {
        assert!(!new_enough(old), "{old}");
    }
    for new in [
        "20.19.0", "20.20.1", "22.12.0", "22.14.0", "24.0.0", "26.1.0",
    ] {
        assert!(new_enough(new), "{new}");
    }
    assert!(Version::new(0, 0, 1).is_at_least(&[]), "no floor");
}

#[test]
fn macos_14_and_pipewire_0_3_49_are_the_oldest_that_pass() {
    let macos = [OLDEST_MACOS];
    assert!(Version::new(14, 0, 0).is_at_least(&macos));
    assert!(Version::new(26, 3, 0).is_at_least(&macos));
    assert!(!Version::new(13, 7, 8).is_at_least(&macos));
    let pipewire = [OLDEST_PIPEWIRE];
    assert!(Version::new(0, 3, 49).is_at_least(&pipewire));
    assert!(Version::new(1, 6, 0).is_at_least(&pipewire));
    assert!(!Version::new(0, 3, 48).is_at_least(&pipewire));
}

/// Checks that `need`'s line for `found` shows its version, says `status`,
/// and says what to do in a hint that holds `hint`, or in no hint when `hint`
/// is empty.
#[track_caller]
fn says(need: &Need, found: Found, status: &str, hint: &str) {
    let version = match &found {
        Found::Version(version) => Some(version.clone()),
        _ => None,
    };
    let line = need.line(found);
    assert_eq!(line.name, need.name);
    assert_eq!(line.version, version, "{line:?}");
    assert_eq!(line.debian, need.debian, "{line:?}");
    assert_eq!(line.verdict.status(), status, "{line:?}");
    match line.verdict.hint() {
        Some(said) => assert!(!hint.is_empty() && said.contains(hint), "{line:?}"),
        None => assert!(hint.is_empty(), "{line:?}"),
    }
}

#[test]
fn a_tool_s_line_says_whether_it_is_there_new_enough_and_usable_and_what_to_do() {
    let rust = needs::rust();
    says(&rust, version("1.101.0"), "ok", "");
    says(&rust, version("1.100.1"), "too old", "Rust 1.101 or later");
    says(&rust, Found::Missing, "missing", "https://rustup.rs");
    let failed = Found::Unusable("It failed with \"no default toolchain\".".to_owned());
    says(
        &rust,
        failed,
        "unusable",
        "no default toolchain\". Install Rust",
    );
    says(
        &needs::msvc(false),
        Found::Missing,
        "missing",
        "visual-cpp-build-tools",
    );
    let gnu = Found::Unusable("This Rust builds for x86_64-pc-windows-gnu.".to_owned());
    says(
        &needs::msvc_toolchain(),
        gnu,
        "unusable",
        "rustup default stable-msvc",
    );
    says(
        &needs::windows_sdk(),
        Found::Missing,
        "missing",
        "Windows SDK",
    );
    says(&needs::cc(), Found::Missing, "missing", "C compiler");
    let xcode_tools = needs::xcode_tools();
    says(
        &xcode_tools,
        Found::Missing,
        "missing",
        "xcode-select --install",
    );
    let license = Found::Unusable("It failed with \"agree to the license\".".to_owned());
    says(
        &xcode_tools,
        license,
        "unusable",
        "xcodebuild -license accept",
    );
    let targets = needs::rust_targets(&["x86_64-apple-darwin"]);
    says(
        &targets,
        Found::Missing,
        "missing",
        "rustup target add x86_64-apple-darwin,",
    );
    let node = needs::node();
    says(&node, version("22.14.0"), "ok", "");
    says(&node, version("22.11.0"), "too old", "Node 22.12 or later");
    says(&node, Found::Missing, "missing", "https://nodejs.org");
    says(
        &needs::npm(),
        Found::Missing,
        "missing",
        "installs a page's packages",
    );
    let pluginval = needs::pluginval();
    says(&pluginval, Found::Present, "ok", "");
    let validate = "Only cargo hapto validate needs it.";
    says(&pluginval, Found::Missing, "missing (optional)", validate);
}

#[test]
fn a_library_s_line_says_the_same_and_names_its_package_on_debian_and_ubuntu() {
    says(
        &needs::pkg_config(),
        Found::Missing,
        "missing",
        "pkg-config",
    );
    let [alsa, gtk, webkitgtk] = needs::LIBRARIES.map(needs::Library::need);
    says(&alsa, version("1.2.15"), "ok", "");
    says(&alsa, Found::Missing, "missing", "alsa-lib's headers");
    says(&gtk, Found::Missing, "missing", "GTK 3's headers");
    says(
        &webkitgtk,
        Found::Missing,
        "missing",
        "WebKitGTK 4.1's headers",
    );
    let unchecked = Found::Unchecked("pkg-config");
    says(
        &webkitgtk,
        unchecked.clone(),
        "not checked",
        "without pkg-config",
    );
    says(
        &needs::xkbcommon_x11(),
        Found::Missing,
        "missing",
        "libxkbcommon-x11",
    );
    let pipewire = needs::pipewire();
    says(&pipewire, version("1.6.0"), "ok", "");
    says(
        &pipewire,
        version("0.3.48"),
        "too old (optional)",
        "PipeWire 0.3.49 or later",
    );
    says(
        &pipewire,
        unchecked,
        "not checked (optional)",
        "pipewire feature",
    );
    says(
        &needs::libclang(),
        Found::Missing,
        "missing (optional)",
        "clang's headers",
    );
    let packages = [
        (needs::cc(), "build-essential"),
        (needs::pkg_config(), "pkg-config"),
        (alsa, "libasound2-dev"),
        (gtk, "libgtk-3-dev"),
        (webkitgtk, "libwebkit2gtk-4.1-dev"),
        (needs::xkbcommon_x11(), "libxkbcommon-x11-0"),
        (needs::pipewire(), "libpipewire-0.3-dev"),
        (needs::libclang(), "libclang-dev"),
        (needs::npm(), "npm"),
    ];
    for (need, package) in packages {
        assert_eq!(need.debian, Some(package), "{}", need.name);
    }
}

#[test]
fn the_web_view_s_and_macos_s_lines_have_their_floors() {
    let webview2 = needs::webview2();
    says(&webview2, version("143.0.3650.80"), "ok", "");
    says(
        &webview2,
        version("110.0.1587.69"),
        "too old",
        "Runtime 111.0 or later",
    );
    says(
        &webview2,
        Found::Missing,
        "missing",
        "developer.microsoft.com",
    );
    let macos = needs::macos();
    says(&macos, version("26.3"), "ok", "");
    says(
        &macos,
        version("13.6.9"),
        "too old",
        "macOS to 14.0 or later",
    );
}

#[test]
fn a_tool_that_isn_t_there_is_missing_and_one_that_failed_is_unusable() {
    assert_eq!(found_tool(Ok("v22.14.0".to_owned())), version("22.14.0"));
    assert_eq!(found_tool(Ok("ok\n".to_owned())), Found::Present);
    assert_eq!(found_tool(Err(RunError::NotFound)), Found::Missing);
    let failed = found_tool(Err(RunError::Failed("error: no default".to_owned())));
    assert_eq!(
        failed,
        Found::Unusable("It failed with \"error: no default\".".to_owned())
    );
    // A query that fails says that what it asks about is missing.
    let failed = Err(RunError::Failed("Package alsa was not found".to_owned()));
    assert_eq!(found_query(failed), Found::Missing);
    assert_eq!(found_query(Ok("1.2.15\n".to_owned())), version("1.2.15"));
}

#[test]
fn this_machine_runs_a_program_and_tells_one_that_isn_t_there_from_one_that_failed() {
    let rustc = crate::tool::rustc();
    let rustc = rustc.get_program();
    let about = ThisMachine.run(rustc, &["-vV"]).expect("rustc runs");
    assert!(about.contains("release: "), "{about}");
    let failed = ThisMachine.run(rustc, &["--no-such-flag"]);
    assert!(
        matches!(&failed, Err(RunError::Failed(said)) if said.contains("no-such-flag")),
        "{failed:?}"
    );
    let missing = ThisMachine.run("no-such-program-for-this-test", &[]);
    assert_eq!(missing, Err(RunError::NotFound));
}

#[test]
fn each_system_checks_its_own_tools_in_the_order_a_new_machine_installs_them() {
    let ok = "ok";
    let windows = [
        "rust",
        "msvc",
        "windows-sdk",
        "node",
        "npm",
        "webview2",
        "windows-arm",
        "pluginval",
    ];
    assert_eq!(
        statuses(&check(System::Windows, &set_up_windows())),
        each(&windows, ok)
    );
    let linux = [
        "rust",
        "cc",
        "node",
        "npm",
        "pkg-config",
        "alsa",
        "gtk",
        "webkitgtk",
        "xkbcommon-x11",
        "pipewire",
        "libclang",
        "pluginval",
    ];
    assert_eq!(
        statuses(&check(System::Linux, &set_up_linux())),
        each(&linux, ok)
    );
    let mac = [
        "rust",
        "rust-targets",
        "xcode-tools",
        "node",
        "npm",
        "macos",
        "pluginval",
    ];
    assert_eq!(
        statuses(&check(System::MacOs, &set_up_mac())),
        each(&mac, ok)
    );
    let other = ["rust", "node", "npm", "pluginval"];
    assert_eq!(
        statuses(&check(System::Other, &set_up_linux())),
        each(&other, ok)
    );
    assert_eq!(System::of("windows"), System::Windows);
    assert_eq!(System::of("linux"), System::Linux);
    assert_eq!(System::of("macos"), System::MacOs);
    assert_eq!(System::of("freebsd"), System::Other);
}

#[test]
fn a_machine_with_nothing_lacks_every_tool_and_can_t_check_linux_s_libraries() {
    let empty = Fake::default();
    let windows = check(System::Windows, &empty);
    let missing = ["rust", "msvc", "windows-sdk", "node", "npm", "webview2"];
    let mut expected = each(&missing, "missing");
    expected.push(("windows-arm", "not checked (optional)".to_owned()));
    expected.push(("pluginval", "missing (optional)".to_owned()));
    assert_eq!(statuses(&windows), expected);

    let linux = check(System::Linux, &empty);
    let mut expected = each(&["rust", "cc", "node", "npm", "pkg-config"], "missing");
    expected.extend(each(
        &["alsa", "gtk", "webkitgtk", "xkbcommon-x11"],
        "not checked",
    ));
    expected.extend(each(&["pipewire", "libclang"], "not checked (optional)"));
    expected.push(("pluginval", "missing (optional)".to_owned()));
    assert_eq!(statuses(&linux), expected);
    // Node's installer brings npm, so npm's package is left out while Node
    // is missing, and so are the optional libraries.
    let installs = "  sudo apt install build-essential pkg-config libasound2-dev libgtk-3-dev \
                    libwebkit2gtk-4.1-dev libxkbcommon-x11-0\n";
    assert!(report(&linux, System::Linux).ends_with(installs));
    let failed = outcome(&linux).expect_err("five are missing");
    assert_eq!(
        failed.to_string(),
        "5 things that Hapto needs are missing, too old or unusable"
    );
}

#[test]
fn rust_that_is_too_old_names_rustup_s_toolchain_and_rust_that_fails_says_why() {
    let pinned = set_up_linux()
        .answers(
            "rustc -vV",
            &rustc_about("1.88.0", "x86_64-unknown-linux-gnu"),
        )
        .answers(
            "rustup show active-toolchain",
            "1.88.0-x86_64-unknown-linux-gnu (default)\n",
        );
    let lines = check(System::Linux, &pinned);
    let rust = line(&lines, "rust");
    assert_eq!(rust.version.as_deref(), Some("1.88.0"));
    let hint = rust.verdict.hint().expect("too old");
    assert!(
        hint.ends_with("rustup chose 1.88.0-x86_64-unknown-linux-gnu (default) here."),
        "{hint}"
    );

    let broken = set_up_linux().fails("rustc -vV", "error: toolchain '1.101.0' is not installed");
    let lines = check(System::Linux, &broken);
    let rust = line(&lines, "rust");
    assert_eq!(rust.verdict.status(), "unusable");
    let hint = rust.verdict.hint().expect("unusable");
    assert!(
        hint.contains("toolchain '1.101.0' is not installed"),
        "{hint}"
    );
}

#[test]
fn windows_needs_the_msvc_toolchain_its_build_tools_and_an_sdk_for_the_processor() {
    let gnu = set_up_windows().answers(
        "rustc -vV",
        &rustc_about("1.101.0", "x86_64-pc-windows-gnu"),
    );
    let lines = check(System::Windows, &gnu);
    let msvc = line(&lines, "msvc");
    assert_eq!(msvc.verdict.status(), "unusable");
    let hint = msvc.verdict.hint().expect("unusable");
    assert!(hint.contains("x86_64-pc-windows-gnu"), "{hint}");
    assert!(
        lines.iter().all(|line| line.name != "windows-sdk"),
        "{lines:?}"
    );

    // A developer prompt's tools count.
    let prompt = set_up_windows()
        .answers(&vswhere("x86_64"), "")
        .sets("VCINSTALLDIR", r"C:\VC\")
        .holds_program("/tools/link.exe");
    assert_eq!(
        line(&check(System::Windows, &prompt), "msvc").verdict,
        Verdict::Ok
    );
    // But not those of a prompt for another processor.
    for (target, status) in [("x64", "ok"), ("arm64", "missing")] {
        let machine = set_up_windows()
            .answers(&vswhere("x86_64"), "")
            .sets("VCINSTALLDIR", r"C:\VC\")
            .sets("VSCMD_ARG_TGT_ARCH", target)
            .holds_program("/tools/link.exe");
        let lines = check(System::Windows, &machine);
        assert_eq!(line(&lines, "msvc").verdict.status(), status, "{target}");
    }
    let none = set_up_windows().answers(&vswhere("x86_64"), "");
    let lines = check(System::Windows, &none);
    let missing = &line(&lines, "msvc").verdict;
    assert_eq!(missing.status(), "missing");
    let hint = missing.hint().expect("missing");
    assert!(!hint.contains("ARM64"), "{hint}");

    // On an Arm PC the tools and the SDK's libraries are Arm's, and the hint
    // names the tools, which the workload leaves out.
    let none = set_up_windows()
        .answers(
            "rustc -vV",
            &rustc_about("1.101.0", "aarch64-pc-windows-msvc"),
        )
        .answers(&vswhere("aarch64"), "");
    let lines = check(System::Windows, &none);
    let missing = &line(&lines, "msvc").verdict;
    assert_eq!(missing.status(), "missing");
    let hint = missing.hint().expect("missing");
    assert!(hint.contains("ARM64/ARM64EC build tools"), "{hint}");
    let sdk = "10.0.26100.0";
    let arm = set_up_windows()
        .answers(
            "rustc -vV",
            &rustc_about("1.101.0", "aarch64-pc-windows-msvc"),
        )
        .answers(&vswhere("aarch64"), "18.13.12503.80\r\n");
    let lines = check(System::Windows, &arm);
    assert_eq!(line(&lines, "msvc").verdict, Verdict::Ok);
    assert_eq!(line(&lines, "windows-sdk").verdict.status(), "missing");
    let arm = arm
        .holds(sdk_file(sdk, "um", "arm64", "kernel32.lib"))
        .holds(sdk_file(sdk, "ucrt", "arm64", "ucrt.lib"));
    assert_eq!(
        line(&check(System::Windows, &arm), "windows-sdk").verdict,
        Verdict::Ok
    );
}

#[test]
fn a_module_for_windows_on_arm_needs_both_rust_targets_and_visual_studio_s_arm_tools() {
    let arm_line = |machine: &Fake| line(&check(System::Windows, machine), "windows-arm").clone();
    let no_tools = set_up_windows().answers(&vswhere("arm64ec"), "");
    let without = arm_line(&no_tools);
    assert_eq!(without.verdict.status(), "missing (optional)");
    let hint = without.verdict.hint().expect("missing");
    assert!(hint.starts_with("Only cargo hapto build"), "{hint}");
    assert!(hint.contains("ARM64/ARM64EC build tools"), "{hint}");
    assert!(!hint.contains("rustup"), "{hint}");

    let one_target = set_up_windows()
        .answers("rustc --print sysroot", "/other\r\n")
        .holds("/other/lib/rustlib/aarch64-pc-windows-msvc/lib/libstd.rlib");
    let without = arm_line(&one_target);
    let hint = without.verdict.hint().expect("missing");
    assert!(
        hint.ends_with("Run rustup target add arm64ec-pc-windows-msvc."),
        "{hint}"
    );

    // An Arm PC's own bundle holds both modules.
    let arm = no_tools.answers(
        "rustc -vV",
        &rustc_about("1.101.0", "aarch64-pc-windows-msvc"),
    );
    let without = arm_line(&arm);
    assert_eq!(without.verdict.status(), "missing");
    let hint = without.verdict.hint().expect("missing");
    assert!(hint.starts_with("In Visual Studio's installer"), "{hint}");
}

#[test]
fn a_failed_build_names_its_processor_s_build_tools_only_when_they_are_missing() {
    let machine = set_up_windows()
        .answers(&vswhere("x86_64"), "")
        .answers(&vswhere("arm64ec"), "");
    for (arch, tools) in [
        ("x86_64", "Desktop development with C++"),
        ("aarch64", "ARM64/ARM64EC build tools"),
        ("arm64ec", "ARM64/ARM64EC build tools"),
    ] {
        let hint = missing_tools(&machine, arch).expect("missing");
        assert!(hint.contains(tools), "{arch}: {hint}");
        assert_eq!(missing_tools(&set_up_windows(), arch), None, "{arch}");
    }
}

#[test]
fn the_newest_windows_sdk_with_the_libraries_counts() {
    let newer = "10.0.27000.0";
    // The newer SDK holds only its universal C runtime.
    let machine = set_up_windows().holds(sdk_file(newer, "ucrt", "x64", "ucrt.lib"));
    let lines = check(System::Windows, &machine);
    assert_eq!(
        line(&lines, "windows-sdk").version.as_deref(),
        Some("10.0.26100.0")
    );
    let machine = machine.holds(sdk_file(newer, "um", "x64", "kernel32.lib"));
    let lines = check(System::Windows, &machine);
    assert_eq!(line(&lines, "windows-sdk").version.as_deref(), Some(newer));
    assert_eq!(sdk_folder("x86_64"), "x64");
    assert_eq!(sdk_folder("i686"), "x86");
    assert_eq!(sdk_folder("aarch64"), "arm64");
    assert_eq!(sdk_folder("arm64ec"), "arm64");
    for arch in ["aarch64", "arm64ec"] {
        assert_eq!(
            msvc_component(arch),
            "Microsoft.VisualStudio.Component.VC.Tools.ARM64"
        );
    }
    assert_eq!(
        msvc_component("x86_64"),
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64"
    );
}

#[test]
fn webview2_s_version_comes_from_the_first_key_that_holds_one() {
    let removed = set_up_windows()
        .answers(
            &format!("reg query {} /v pv", WEBVIEW2_KEYS[0]),
            &reg(WEBVIEW2_KEYS[0], "pv", "0.0.0.0"),
        )
        .answers(
            &format!("reg query {} /v pv", WEBVIEW2_KEYS[2]),
            &reg(WEBVIEW2_KEYS[2], "pv", "110.0.1587.69"),
        );
    let lines = check(System::Windows, &removed);
    let webview2 = line(&lines, "webview2");
    assert_eq!(webview2.version.as_deref(), Some("110.0.1587.69"));
    assert_eq!(webview2.verdict.status(), "too old");
    let fixed = removed.sets("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", r"C:\WebView2");
    assert_eq!(
        line(&check(System::Windows, &fixed), "webview2").verdict,
        Verdict::Ok
    );
    assert_eq!(webview2_version(&reg("k", "pv", "")), None);
    assert_eq!(
        reg_value(&reg(SDK_KEY, "KitsRoot10", SDK_ROOT), "KitsRoot10"),
        Some(SDK_ROOT.trim())
    );
}

#[test]
fn a_mac_needs_both_rust_targets_and_xcode_s_tools_that_run() {
    let intel_missing = set_up_mac()
        .answers("rustc --print sysroot", "/other\n")
        .holds("/other/lib/rustlib/aarch64-apple-darwin/lib/libstd.rlib");
    let lines = check(System::MacOs, &intel_missing);
    let targets = line(&lines, "rust-targets");
    assert_eq!(targets.verdict.status(), "missing");
    let hint = targets.verdict.hint().expect("missing");
    assert!(
        hint.contains("rustup target add x86_64-apple-darwin,"),
        "{hint}"
    );

    let stale = set_up_mac().fails(
        "xcrun clang --version",
        "xcrun: error: invalid active developer path (/Library/Developer/CommandLineTools)",
    );
    let lines = check(System::MacOs, &stale);
    let tools = line(&lines, "xcode-tools");
    assert_eq!(tools.verdict.status(), "unusable");
    let hint = tools.verdict.hint().expect("unusable");
    assert!(hint.contains("invalid active developer path"), "{hint}");

    let old = set_up_mac().answers("sw_vers -productVersion", "13.6.9\n");
    assert_eq!(
        line(&check(System::MacOs, &old), "macos").verdict.status(),
        "too old"
    );
}

#[test]
fn linux_s_libraries_are_read_through_pkg_config_and_ldconfig() {
    // `PKG_CONFIG` names the program that the build runs.
    let named = Fake::default()
        .sets("PKG_CONFIG", "/opt/bin/pkgconf")
        .answers("pkgconf --version", "2.3.0\n")
        .answers("pkgconf --modversion alsa", "1.2.15\n");
    let lines = check(System::Linux, &named);
    assert_eq!(line(&lines, "pkg-config").version.as_deref(), Some("2.3.0"));
    assert_eq!(line(&lines, "alsa").verdict, Verdict::Ok);
    assert_eq!(line(&lines, "gtk").verdict.status(), "missing");

    // Only a library of this processor loads.
    let other = if ARCH == "aarch64" {
        "x86-64"
    } else {
        "AArch64"
    };
    let foreign = format!("\t{XKBCOMMON_X11} (libc6,{other}) => /lib/{XKBCOMMON_X11}\n");
    assert!(!lists(&foreign, ARCH, |file| file == XKBCOMMON_X11) || ldconfig_tag(ARCH).is_none());
    let listed = ldconfig(XKBCOMMON_X11, "/lib");
    assert!(lists(&listed, ARCH, |file| file == XKBCOMMON_X11));
    let without = set_up_linux().answers("ldconfig -p", "0 libs found in cache\n");
    let lines = check(System::Linux, &without);
    assert_eq!(line(&lines, "xkbcommon-x11").verdict.status(), "missing");
    // The loader finds one in a folder of `LD_LIBRARY_PATH` first.
    let in_path = without
        .sets("LD_LIBRARY_PATH", path_of(&["/nix/lib"]))
        .holds(format!("/nix/lib/{XKBCOMMON_X11}"));
    let lines = check(System::Linux, &in_path);
    assert_eq!(line(&lines, "xkbcommon-x11").verdict, Verdict::Ok);
}

#[test]
fn libclang_counts_only_with_clang_s_headers_or_where_libclang_path_points() {
    let runtime_only = set_up_linux().answers(
        "ldconfig -p",
        &ldconfig("libclang-18.so.18", "/lib/x86_64-linux-gnu"),
    );
    let without_headers = Fake {
        files: BTreeSet::new(),
        ..runtime_only
    };
    let lines = check(System::Linux, &without_headers);
    assert_eq!(
        line(&lines, "libclang").verdict.status(),
        "missing (optional)"
    );
    // `clang` brings the headers, which bindgen asks it for.
    let with_clang = without_headers.holds_program("/usr/bin/clang");
    assert_eq!(
        line(&check(System::Linux, &with_clang), "libclang").verdict,
        Verdict::Ok
    );
    // Debian's and Ubuntu's libclang-dev, outside ldconfig's folders.
    let llvm = Fake::default()
        .holds("/usr/lib/llvm-19/lib/libclang.so")
        .holds("/usr/lib/llvm-19/lib/clang/19/include/stddef.h");
    assert_eq!(
        line(&check(System::Linux, &llvm), "libclang").verdict,
        Verdict::Ok
    );
    // Where `LIBCLANG_PATH` points, a file or a folder, is the only place.
    let file = Fake::default()
        .sets("LIBCLANG_PATH", "/opt/llvm/lib/libclang.so.19")
        .holds("/opt/llvm/lib/libclang.so.19");
    assert_eq!(
        line(&check(System::Linux, &file), "libclang").verdict,
        Verdict::Ok
    );
    let folder = Fake::default()
        .sets("LIBCLANG_PATH", "/opt/llvm/lib")
        .holds("/opt/llvm/lib/libclang-19.so.19");
    assert_eq!(
        line(&check(System::Linux, &folder), "libclang").verdict,
        Verdict::Ok
    );
    let elsewhere = llvm.sets("LIBCLANG_PATH", "/opt/empty");
    let lines = check(System::Linux, &elsewhere);
    assert_eq!(
        line(&lines, "libclang").verdict.status(),
        "missing (optional)"
    );
    for file in [
        "libclang.so",
        "libclang.so.1",
        "libclang-18.so",
        "libclang-18.so.18",
    ] {
        assert!(is_libclang(file), "{file}");
    }
    for file in [
        "libclang-cpp.so.18",
        "libclangBasic.a",
        "libclang",
        "libclang-18.a",
    ] {
        assert!(!is_libclang(file), "{file}");
    }
}

#[test]
fn pluginval_is_found_as_the_validator_s_command_starts_it() {
    let on_path = |file: &str| {
        Fake::default()
            .sets("PATH", path_of(&["/a", "/tools"]))
            .holds_program(file)
    };
    let find = |system: System, machine: &Fake| {
        line(&check(system, machine), "pluginval").verdict.status()
    };
    assert_eq!(
        find(System::Windows, &on_path("/tools/pluginval.exe")),
        "ok"
    );
    assert_eq!(find(System::Linux, &on_path("/tools/pluginval")), "ok");
    // Windows adds `.exe` only, and a file that may not run isn't a program.
    assert_eq!(
        find(System::Windows, &on_path("/tools/pluginval")),
        "missing (optional)"
    );
    let not_runnable = Fake::default()
        .sets("PATH", path_of(&["/tools"]))
        .holds("/tools/pluginval");
    assert_eq!(find(System::Linux, &not_runnable), "missing (optional)");
    // `PLUGINVAL` names the program, or a macOS app.
    let named = Fake::default()
        .sets("PLUGINVAL", "/pv/pluginval")
        .holds_program("/pv/pluginval.exe");
    assert_eq!(find(System::Windows, &named), "ok");
    assert_eq!(find(System::MacOs, &set_up_mac()), "ok");
}

#[test]
fn the_report_aligns_its_columns_and_says_what_to_do_below_each_line_that_is_not_ok() {
    let line = |name, version: Option<&str>, verdict, debian| Line {
        name,
        version: version.map(str::to_owned),
        verdict,
        debian,
    };
    let hint = |text: &str| text.to_owned();
    let lines = [
        line("rust", Some("1.101.0"), Verdict::Ok, None),
        line(
            "pkg-config",
            None,
            Verdict::Needed(Problem::Missing, hint("Install it.")),
            Some("pkg-config"),
        ),
        line(
            "alsa",
            None,
            Verdict::Needed(Problem::Unchecked, hint("Not checked.")),
            Some("libasound2-dev"),
        ),
        line(
            "node",
            Some("22.11.0"),
            Verdict::Needed(Problem::TooOld, hint("Update it.")),
            None,
        ),
        line(
            "pipewire",
            None,
            Verdict::Optional(Problem::Missing, hint("Only some need it.")),
            Some("libpipewire-0.3-dev"),
        ),
    ];
    let windows = "\
rust        1.101.0  ok
pkg-config           missing
            Install it.
alsa                 not checked
            Not checked.
node        22.11.0  too old
            Update it.
pipewire             missing (optional)
            Only some need it.
";
    assert_eq!(report(&lines, System::Windows), windows);
    // What failed or couldn't be checked goes in the install line, but not
    // what only some commands need.
    let linux = "\
rust        1.101.0  ok
pkg-config           missing
            Install it. On Debian and Ubuntu, its package is pkg-config.
alsa                 not checked
            Not checked. On Debian and Ubuntu, its package is libasound2-dev.
node        22.11.0  too old
            Update it.
pipewire             missing (optional)
            Only some need it. On Debian and Ubuntu, its package is libpipewire-0.3-dev.

On Debian and Ubuntu, this installs those packages:
  sudo apt install pkg-config libasound2-dev
";
    assert_eq!(report(&lines, System::Linux), linux);
    let found = [line("xcode-tools", None, Verdict::Ok, None)];
    assert_eq!(report(&found, System::MacOs), "xcode-tools  ok\n");
}

#[test]
fn the_command_fails_only_when_something_that_hapto_needs_is_wrong() {
    let line = |verdict| Line {
        name: "x",
        version: None,
        verdict,
        debian: None,
    };
    let missing = || line(Verdict::Needed(Problem::Missing, String::new()));
    let optional = line(Verdict::Optional(Problem::Missing, String::new()));
    let unchecked = line(Verdict::Needed(Problem::Unchecked, String::new()));
    let said = |lines: &[Line]| outcome(lines).map_err(|error| error.to_string());
    assert_eq!(
        said(&[line(Verdict::Ok), optional.clone()]),
        Ok("Everything that Hapto needs was found.".to_owned())
    );
    assert_eq!(
        said(&[line(Verdict::Ok), unchecked.clone()]),
        Ok("Nothing that Hapto needs is missing, but 1 line couldn't be checked.".to_owned())
    );
    assert_eq!(
        said(&[unchecked.clone(), unchecked.clone()]),
        Ok("Nothing that Hapto needs is missing, but 2 lines couldn't be checked.".to_owned())
    );
    assert_eq!(
        said(&[missing(), optional, unchecked]),
        Err("1 thing that Hapto needs is missing, too old or unusable".to_owned())
    );
    let too_old = line(Verdict::Needed(Problem::TooOld, String::new()));
    assert_eq!(
        said(&[missing(), too_old]),
        Err("2 things that Hapto needs are missing, too old or unusable".to_owned())
    );
}

#[test]
fn this_machine_has_the_rust_and_the_linker_that_built_these_tests() {
    let lines = check(System::of(OS), &ThisMachine);
    assert_eq!(line(&lines, "rust").verdict, Verdict::Ok, "{lines:?}");
    let linker = match System::of(OS) {
        System::Windows => "msvc",
        System::Linux => "cc",
        System::MacOs => "xcode-tools",
        System::Other => return,
    };
    // A GNU toolchain on Windows has no line of its build tools to pass.
    if linker == "msvc" && !cfg!(target_env = "msvc") {
        return;
    }
    assert_eq!(line(&lines, linker).verdict, Verdict::Ok, "{lines:?}");
}

#[test]
fn the_floors_that_this_command_copies_are_the_ones_hapto_holds() {
    // This command links no Hapto crate, so it keeps a copy of the app's
    // oldest PipeWire.
    let Version {
        major,
        minor,
        patch,
    } = OLDEST_PIPEWIRE;
    let oldest = format!("const OLDEST: (c_int, c_int, c_int) = ({major}, {minor}, {patch});");
    let pipewire = source("standalone/src/device/pipewire.rs");
    assert!(pipewire.contains(&oldest), "{oldest}");
    // Node's floor is the `engines` field of the Vite that the gain's page
    // locks, the same as the template's.
    let lock: serde_json::Value =
        serde_json::from_str(&source("../examples/gain/page/package-lock.json")).expect("JSON");
    let vite = &lock["packages"]["node_modules/vite"];
    let engines = vite["engines"]["node"].as_str().expect("Vite's engines");
    let floors: Vec<Version> = engines
        .split("||")
        .map(|range| range.trim().trim_start_matches(['^', '>', '=']))
        .map(|floor| Version::parse(floor).expect("a version"))
        .collect();
    assert_eq!(floors, OLDEST_NODE, "{engines}");
    let template = source("cli/template/page/package.json.tmpl");
    let locked = vite["version"].as_str().expect("Vite's version");
    assert!(
        template.contains(&format!("\"vite\": \"{locked}\"")),
        "{locked}"
    );
    // WebView2's floor is the Chromium that the page is built for.
    let target = format!("\"chrome{}\"", OLDEST_WEBVIEW2.major);
    assert!(
        source("../page/vite/index.js").contains(&target),
        "{target}"
    );
}
