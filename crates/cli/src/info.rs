//! `cargo hapto info`: checks the tools and libraries that building and
//! running a plugin need on this machine, as `tauri info` does for a Tauri
//! app, and says what to install for each one that is missing, too old or
//! unusable.
//!
//! The command links no Hapto crate, so it builds on a machine that lacks the
//! libraries it checks. It runs each tool that it checks. It finds a library
//! through pkg-config or `ldconfig` on Linux, Visual Studio through vswhere
//! and the WebView2 Runtime and the Windows SDK through the registry on
//! Windows, and the macOS version through `sw_vers`. It reads all of this
//! through a [`Machine`], which a test answers for.

mod machine;
mod needs;
#[cfg(test)]
mod tests;

use std::env::consts::{ARCH, OS};
use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use self::machine::{Machine, RunError, ThisMachine};
use crate::bundle::{MINIMUM_MACOS, Processor, missing_arm_targets, missing_targets};
use crate::tool;
use crate::validate;

/// The oldest Rust that builds Hapto: the `rust-version` of Hapto's
/// workspace, which this crate shares.
const OLDEST_RUST: Version =
    Version::parse(env!("CARGO_PKG_RUST_VERSION")).expect("Hapto's rust-version is a version");

/// The oldest Node that Vite 8, which builds a plugin's page, runs on: its
/// `engines` field, `^20.19.0 || >=22.12.0`.
///
/// A test reads the field from the gain's page's lockfile.
const OLDEST_NODE: [Version; 2] = [Version::new(20, 19, 0), Version::new(22, 12, 0)];

/// The oldest libpipewire that the app runs with.
///
/// This command links no Hapto crate, so it keeps a copy of
/// `hapto-standalone`'s, and a test checks the copy.
const OLDEST_PIPEWIRE: Version = Version::new(0, 3, 49);

/// The oldest macOS that a plugin's module loads on.
const OLDEST_MACOS: Version = Version::parse(MINIMUM_MACOS).expect("the oldest macOS is a version");

/// The oldest WebView2 that shows a plugin's page: Chromium 111, the oldest
/// engine that `@hapto/page/vite` builds a page for.
///
/// A test checks the copy.
const OLDEST_WEBVIEW2: Version = Version::new(111, 0, 0);

/// The registry keys that hold the WebView2 Runtime's version, `pv`, in the
/// order Microsoft's guide to detecting the runtime lists them: for every
/// user on 64-bit and on 32-bit Windows, then for this user.
const WEBVIEW2_KEYS: [&str; 3] = [
    r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    r"HKLM\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    r"HKCU\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
];

/// The registry key that names the Windows SDK's folder, `KitsRoot10`.
const SDK_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots";

/// The shared library that the app's windows load on Linux.
const XKBCOMMON_X11: &str = "libxkbcommon-x11.so.0";

/// Runs `cargo hapto info`, which prints the command's version and the
/// system, then a line for each check, and last whether Hapto has what it
/// needs.
///
/// # Errors
///
/// Returns how many of the things that Hapto needs are missing, too old or
/// unusable. A missing tool that only some commands need, such as
/// pluginval, fails nothing.
pub(crate) fn run() -> Result<()> {
    let system = System::of(OS);
    let lines = check(system, &ThisMachine);
    println!("cargo-hapto {} on {OS} ({ARCH})\n", crate::VERSION);
    println!("{}", report(&lines, system));
    println!("{}", outcome(&lines)?);
    Ok(())
}

/// A system whose checks differ from the others'.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Windows,
    Linux,
    MacOs,
    /// A system that Hapto doesn't build for, which gets only the checks
    /// that every system gets.
    Other,
}

impl System {
    /// Returns the system that `os` names, as [`std::env::consts::OS`]
    /// names it.
    fn of(os: &str) -> System {
        match os {
            "windows" => System::Windows,
            "linux" => System::Linux,
            "macos" => System::MacOs,
            _ => System::Other,
        }
    }
}

/// A tool or library that a line checks for, and what to do when it is
/// missing, too old or unusable.
#[derive(Clone, Debug)]
struct Need {
    /// The line's name.
    name: &'static str,
    /// What to do about it.
    fix: String,
    /// The oldest versions that work, as [`Version::is_at_least`] reads them.
    /// Any version works when it is empty.
    oldest: &'static [Version],
    /// A sentence that says which commands need it, when only some do.
    ///
    /// Its line then fails nothing.
    only: Option<&'static str>,
    /// Its package on Debian and Ubuntu.
    debian: Option<&'static str>,
}

impl Need {
    /// Returns the report's line for what a check found.
    fn line(&self, found: Found) -> Line {
        let (version, verdict) = match found {
            Found::Version(version) => {
                let too_old =
                    Version::parse(&version).is_some_and(|parsed| !parsed.is_at_least(self.oldest));
                let verdict = if too_old {
                    self.problem(Problem::TooOld, self.fix.clone())
                } else {
                    Verdict::Ok
                };
                (Some(version), verdict)
            }
            Found::Present => (None, Verdict::Ok),
            Found::Missing => (None, self.problem(Problem::Missing, self.fix.clone())),
            Found::Unusable(why) => (
                None,
                self.problem(Problem::Unusable, format!("{why} {}", self.fix)),
            ),
            Found::Unchecked(by) => (
                None,
                self.problem(
                    Problem::Unchecked,
                    format!("It can't be checked without {by}."),
                ),
            ),
        };
        Line {
            name: self.name,
            version,
            verdict,
            debian: self.debian,
        }
    }

    /// Returns the verdict on `problem`, whose hint is `hint`, which is
    /// optional when only some commands need the tool or library.
    fn problem(&self, problem: Problem, hint: String) -> Verdict {
        match self.only {
            Some(only) => Verdict::Optional(problem, format!("{only} {hint}")),
            None => Verdict::Needed(problem, hint),
        }
    }
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    /// The tool or library, at this version.
    Version(String),
    /// The tool or library, at a version that the check doesn't read.
    Present,
    /// Nothing.
    Missing,
    /// The tool, which can't be used, for the reason said here.
    Unusable(String),
    /// Nothing that the check could tell, because the program named here,
    /// which it looks with, is missing.
    Unchecked(&'static str),
}

/// What is wrong with a tool or library, or that the check couldn't tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Problem {
    Missing,
    TooOld,
    Unusable,
    Unchecked,
}

impl Problem {
    /// Returns the word that the report shows for it.
    fn word(self) -> &'static str {
        match self {
            Problem::Missing => "missing",
            Problem::TooOld => "too old",
            Problem::Unusable => "unusable",
            Problem::Unchecked => "not checked",
        }
    }
}

/// What a line's finding means, with what to do for any but [`Verdict::Ok`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// It is there, and new enough.
    Ok,
    /// Hapto needs it, and it has this problem.
    Needed(Problem, String),
    /// Only some commands need it, and it has this problem.
    Optional(Problem, String),
}

impl Verdict {
    /// Returns what the report shows for it.
    fn status(&self) -> String {
        match self {
            Verdict::Ok => "ok".to_owned(),
            Verdict::Needed(problem, _) => problem.word().to_owned(),
            Verdict::Optional(problem, _) => format!("{} (optional)", problem.word()),
        }
    }

    /// Returns what to do, for any verdict but [`Verdict::Ok`].
    fn hint(&self) -> Option<&str> {
        match self {
            Verdict::Ok => None,
            Verdict::Needed(_, hint) | Verdict::Optional(_, hint) => Some(hint),
        }
    }

    /// Returns whether it fails the command, because Hapto needs something
    /// that is missing, too old or unusable.
    fn fails(&self) -> bool {
        matches!(self, Verdict::Needed(problem, _) if *problem != Problem::Unchecked)
    }

    /// Returns whether Hapto needs something that the check couldn't tell
    /// about.
    fn unchecked(&self) -> bool {
        matches!(self, Verdict::Needed(Problem::Unchecked, _))
    }
}

/// One line of the report.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    /// The tool or library that it checks.
    name: &'static str,
    /// The version that the check found, when it read one.
    version: Option<String>,
    /// What the check found means.
    verdict: Verdict,
    /// The tool's or library's package on Debian and Ubuntu.
    debian: Option<&'static str>,
}

/// A version's first three numbers, which compare in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

impl Version {
    /// Returns the version `major.minor.patch`.
    const fn new(major: u32, minor: u32, patch: u32) -> Version {
        Version {
            major,
            minor,
            patch,
        }
    }

    /// Returns the version that `text` holds, such as `1.101.0` or `14.0`.
    ///
    /// The text is numbers joined by dots. The version keeps the first three,
    /// and a missing minor or patch number reads as 0. Text that holds
    /// anything else has no version.
    const fn parse(text: &str) -> Option<Version> {
        let bytes = text.as_bytes();
        let mut numbers = [0_u32; 3];
        let mut number = 0;
        let mut digits = false;
        let mut at = 0;
        while at < bytes.len() {
            match bytes[at] {
                byte @ b'0'..=b'9' => {
                    if number < numbers.len() {
                        numbers[number] = numbers[number]
                            .saturating_mul(10)
                            .saturating_add((byte - b'0') as u32);
                    }
                    digits = true;
                }
                b'.' if digits => {
                    number += 1;
                    digits = false;
                }
                _ => return None,
            }
            at += 1;
        }
        if digits {
            Some(Version::new(numbers[0], numbers[1], numbers[2]))
        } else {
            None
        }
    }

    /// Returns whether it is new enough for `oldest`, the oldest versions
    /// that work.
    ///
    /// It must reach the one of its own major version when `oldest` has one,
    /// else the last, so `[20.19.0, 22.12.0]` takes 20.19 and later in 20,
    /// and 22.12 and later.
    fn is_at_least(self, oldest: &[Version]) -> bool {
        match oldest.iter().find(|floor| floor.major == self.major) {
            Some(floor) => self >= *floor,
            None => oldest.last().is_none_or(|last| self >= *last),
        }
    }
}

impl fmt::Display for Version {
    /// Writes the version with its patch number only when that isn't 0, as
    /// `1.101` or `0.3.49`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)?;
        if self.patch != 0 {
            write!(f, ".{}", self.patch)?;
        }
        Ok(())
    }
}

/// Returns the first version in `text`, a program's output.
///
/// That is the first word, less a leading `v`, that starts with numbers
/// joined by dots, cut where they end.
fn first_version(text: &str) -> Option<&str> {
    text.split_whitespace().find_map(|word| {
        let word = word.strip_prefix('v').unwrap_or(word);
        let end = word
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(word.len());
        let version = word[..end].trim_end_matches('.');
        (version.contains('.') && Version::parse(version).is_some()).then_some(version)
    })
}

/// Returns what was found of a tool that a check ran, from its version or
/// why it gave none.
///
/// A tool that writes no version is `Present`, one that isn't there is
/// `Missing`, and one that failed is `Unusable`, with what it said.
fn found_tool(result: Result<String, RunError>) -> Found {
    match result {
        Ok(output) => {
            first_version(&output).map_or(Found::Present, |v| Found::Version(v.to_owned()))
        }
        Err(RunError::NotFound) => Found::Missing,
        Err(RunError::Failed(said)) => Found::Unusable(format!("It failed with \"{said}\".")),
    }
}

/// Returns what a query about a library or an installation found, from
/// the version that it wrote.
///
/// A query that writes no version finds it `Present`, and one that fails or
/// can't run finds it `Missing`.
fn found_query(result: Result<String, RunError>) -> Found {
    result.map_or(Found::Missing, |output| {
        first_version(&output).map_or(Found::Present, |v| Found::Version(v.to_owned()))
    })
}

/// Returns the target that rustc builds for by default, from what `rustc
/// -vV` writes.
fn host(rustc: &str) -> Option<&str> {
    rustc.lines().find_map(|line| line.strip_prefix("host: "))
}

/// Returns the Visual Studio component that holds the C++ build tools for
/// the processor `arch`, as Rust names it. One component holds them for Arm64
/// and for Arm64EC.
fn msvc_component(arch: &str) -> &'static str {
    match arch {
        "aarch64" | "arm64ec" => "Microsoft.VisualStudio.Component.VC.Tools.ARM64",
        _ => "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
    }
}

/// Returns the Windows SDK's folder of libraries for the processor `arch`,
/// as Rust names it.
fn sdk_folder(arch: &str) -> &'static str {
    match arch {
        "aarch64" | "arm64ec" => "arm64",
        "x86" | "i586" | "i686" => "x86",
        _ => "x64",
    }
}

/// Returns the value named `name` in what `reg query` wrote, which may hold
/// spaces.
fn reg_value<'a>(reg: &'a str, name: &str) -> Option<&'a str> {
    reg.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        if words.next() != Some(name) {
            return None;
        }
        let kind = words.next()?;
        let (_, value) = line.split_once(kind)?;
        Some(value.trim()).filter(|value| !value.is_empty())
    })
}

/// Returns the WebView2 Runtime's version from what `reg query` wrote for
/// one of [`WEBVIEW2_KEYS`].
///
/// A version of 0.0.0.0 means that the runtime isn't installed.
fn webview2_version(reg: &str) -> Option<&str> {
    reg_value(reg, "pv").filter(|version| Version::parse(version) != Some(Version::new(0, 0, 0)))
}

/// Returns the tag that `ldconfig -p` puts on the libraries of the processor
/// `arch`, as Rust names it, or `None` for one whose tag this command doesn't
/// know.
fn ldconfig_tag(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("x86-64"),
        "aarch64" => Some("AArch64"),
        _ => None,
    }
}

/// Returns whether `listed`, what `ldconfig -p` wrote, lists a shared library
/// for the processor `arch` whose file name `matches`.
///
/// A library of another processor can't be loaded, so it doesn't count.
fn lists(listed: &str, arch: &str, matches: impl Fn(&str) -> bool) -> bool {
    let tag = ldconfig_tag(arch);
    listed.lines().any(|line| {
        let mut words = line.split_whitespace();
        let file = words.next().unwrap_or_default();
        let flags = words.next().unwrap_or_default();
        matches(file) && tag.is_none_or(|tag| flags.contains(tag))
    })
}

/// Returns whether `file` is a libclang that bindgen loads, as clang-sys
/// looks for one: `libclang.so` or `libclang-18.so`, with or without a
/// version after `.so`, but not `libclang-cpp`.
fn is_libclang(file: &str) -> bool {
    let Some(rest) = file.strip_prefix("libclang") else {
        return false;
    };
    rest.starts_with(".so")
        || rest.strip_prefix('-').is_some_and(|rest| {
            rest.starts_with(|c: char| c.is_ascii_digit()) && rest.contains(".so")
        })
}

/// Returns whether `program` can be started as [`std::process::Command`]
/// starts it, by its path when it names a folder, else from a folder of the
/// `PATH`.
///
/// On Windows, `.exe` is added to a name with no extension.
fn program_exists(machine: &impl Machine, program: &Path, windows: bool) -> bool {
    let program = if windows && program.extension().is_none() {
        program.with_extension("exe")
    } else {
        program.to_path_buf()
    };
    if program.components().count() > 1 {
        return machine.is_program(&program);
    }
    machine.var("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|folder| machine.is_program(&folder.join(&program)))
    })
}

/// Checks this machine, which runs `system`, and returns the report's lines,
/// in the order in which a new machine needs them installed.
fn check(system: System, machine: &impl Machine) -> Vec<Line> {
    let rustc = tool::rustc_named(machine.var("RUSTC"));
    let about = machine.run(&rustc, &["-vV"]);
    let host = about.as_deref().ok().and_then(host).map(str::to_owned);
    let mut lines = vec![find_rust(machine, about)];
    match system {
        System::Windows => lines.extend(find_msvc(machine, host.as_deref())),
        System::Linux => {
            lines.push(needs::cc().line(found_tool(machine.run("cc", &["--version"]))))
        }
        System::MacOs => {
            lines.push(find_rust_targets(machine, &rustc));
            let clang = machine.run("xcrun", &["clang", "--version"]);
            lines.push(needs::xcode_tools().line(found_tool(clang)));
        }
        System::Other => {}
    }
    let node = needs::node().line(found_tool(machine.run("node", &["--version"])));
    let mut npm = needs::npm().line(found_tool(
        machine.run(tool::npm().get_program(), &["--version"]),
    ));
    if node.verdict != Verdict::Ok {
        // Node's installer holds npm. Debian's and Ubuntu's npm package
        // brings their own Node, which is older than Vite's on Debian 12 and
        // Ubuntu 24.04.
        npm.debian = None;
    }
    lines.extend([node, npm]);
    match system {
        System::Windows => {
            lines.push(needs::webview2().line(find_webview2(machine)));
            lines.push(find_windows_arm(machine, &rustc, host.as_deref()));
        }
        System::MacOs => {
            let macos = machine.run("sw_vers", &["-productVersion"]);
            lines.push(needs::macos().line(found_tool(macos)));
        }
        System::Linux => lines.extend(find_libraries(machine)),
        System::Other => {}
    }
    let windows = system == System::Windows;
    lines.push(needs::pluginval().line(find_pluginval(machine, windows)));
    lines
}

/// Returns Rust's line from what `rustc -vV` wrote.
///
/// When Rust is too old, the line names the toolchain that rustup chose,
/// which says where it was chosen.
fn find_rust(machine: &impl Machine, about: Result<String, RunError>) -> Line {
    let mut line = needs::rust().line(found_tool(about));
    if let Verdict::Needed(Problem::TooOld, hint) = &mut line.verdict
        && let Ok(active) = machine.run("rustup", &["show", "active-toolchain"])
        && let Some(toolchain) = active.lines().next()
    {
        hint.push_str(&format!(" rustup chose {} here.", toolchain.trim()));
    }
    line
}

/// Returns the lines of what Rust links with on Windows, for rustc's default
/// target `host`, which are Visual Studio's C++ build tools and the Windows
/// SDK, as the MSVC toolchain finds them.
///
/// A GNU toolchain gets one line that says to change it, because Hapto builds
/// with the MSVC toolchain.
fn find_msvc(machine: &impl Machine, host: Option<&str>) -> Vec<Line> {
    if let Some(host) = host.filter(|host| !host.ends_with("-msvc")) {
        let why = format!("This Rust builds for {host}.");
        return vec![needs::msvc_toolchain().line(Found::Unusable(why))];
    }
    let arch = host.and_then(|host| host.split('-').next()).unwrap_or(ARCH);
    vec![
        needs::msvc(on_arm(host)).line(find_build_tools(machine, arch)),
        needs::windows_sdk().line(find_windows_sdk(machine, arch)),
    ]
}

/// Returns the version of the Visual Studio installation that holds the C++
/// build tools for the processor `arch`, as vswhere finds it.
///
/// A developer prompt's tools count too, which means `VCINSTALLDIR` set and
/// `link.exe` on the `PATH`, unless `VSCMD_ARG_TGT_ARCH` says that the prompt
/// is for another processor. rustc passes over such a prompt too.
fn find_build_tools(machine: &impl Machine, arch: &str) -> Found {
    let installer = machine
        .var("ProgramFiles(x86)")
        .map_or_else(|| PathBuf::from(r"C:\Program Files (x86)"), PathBuf::from);
    let vswhere = installer
        .join("Microsoft Visual Studio")
        .join("Installer")
        .join("vswhere.exe");
    let args = [
        "-latest",
        "-prerelease",
        "-products",
        "*",
        "-requires",
        msvc_component(arch),
        "-property",
        "installationVersion",
    ];
    // vswhere writes nothing when no installation holds the component.
    let installed = machine.run(&vswhere, &args).ok();
    if let Some(version) = installed.as_deref().and_then(first_version) {
        return Found::Version(version.to_owned());
    }
    let prompt = machine.var("VCINSTALLDIR").is_some()
        && machine
            .var("VSCMD_ARG_TGT_ARCH")
            .is_none_or(|target| target == sdk_folder(arch))
        && program_exists(machine, Path::new("link.exe"), true);
    if prompt {
        Found::Present
    } else {
        Found::Missing
    }
}

/// Returns what to install when this machine lacks Visual Studio's C++ build
/// tools for the processor `arch`, as Rust names it, or `None` when it has
/// them.
pub(crate) fn missing_build_tools(arch: &str) -> Option<String> {
    missing_tools(&ThisMachine, arch)
}

/// Returns what [`missing_build_tools`] does, for `machine`.
fn missing_tools(machine: &impl Machine, arch: &str) -> Option<String> {
    let found = find_build_tools(machine, arch);
    (found == Found::Missing).then(|| {
        if Processor::ARM.iter().any(|arm| arm.rust_name() == arch) {
            needs::ARM_TOOLS.to_owned()
        } else {
            needs::msvc(false).fix
        }
    })
}

/// Returns whether `host`, rustc's default target, is Arm's.
fn on_arm(host: Option<&str>) -> bool {
    host.is_some_and(|host| host.starts_with("aarch64-"))
}

/// Returns the line of what a module for Windows on Arm is built with, from
/// the sysroot of `rustc`, whose default target is `host`: Rust's standard
/// library for Arm64 and Arm64EC, and Visual Studio's build tools for both.
///
/// `cargo hapto build` needs them on an Arm PC, and elsewhere only when
/// `--arch` names one of the two.
fn find_windows_arm(machine: &impl Machine, rustc: impl AsRef<OsStr>, host: Option<&str>) -> Line {
    let on_arm = on_arm(host);
    let Ok(sysroot) = machine.run(rustc, &["--print", "sysroot"]) else {
        return needs::windows_arm(&[], true, on_arm).line(Found::Unchecked("rustc"));
    };
    let targets = missing_arm_targets(Path::new(sysroot.trim()), |folder| machine.is_dir(folder));
    let tools = find_build_tools(machine, Processor::Arm64Ec.rust_name()) != Found::Missing;
    let found = if targets.is_empty() && tools {
        Found::Present
    } else {
        Found::Missing
    };
    needs::windows_arm(&targets, tools, on_arm).line(found)
}

/// Returns the newest Windows SDK that holds the libraries that Rust links
/// with for the processor `arch`, from the folder that the registry names.
fn find_windows_sdk(machine: &impl Machine, arch: &str) -> Found {
    let reg = machine.run("reg", &["query", SDK_KEY, "/v", "KitsRoot10"]);
    let Some(root) = reg
        .as_deref()
        .ok()
        .and_then(|reg| reg_value(reg, "KitsRoot10"))
    else {
        return Found::Missing;
    };
    let lib = Path::new(root).join("Lib");
    let folder = sdk_folder(arch);
    let mut versions: Vec<(Version, String)> = machine
        .entries(&lib)
        .into_iter()
        .filter_map(|name| Some((Version::parse(&name)?, name)))
        .collect();
    versions.sort();
    let complete = versions.into_iter().rev().find(|(_, name)| {
        let sdk = lib.join(name);
        machine.is_file(&sdk.join("um").join(folder).join("kernel32.lib"))
            && machine.is_dir(&sdk.join("ucrt").join(folder))
    });
    complete.map_or(Found::Missing, |(_, name)| Found::Version(name))
}

/// Returns the WebView2 Runtime's version, from the first of
/// [`WEBVIEW2_KEYS`] that holds one.
///
/// A runtime of a fixed version that `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER`
/// names counts too.
fn find_webview2(machine: &impl Machine) -> Found {
    if machine.var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER").is_some() {
        return Found::Present;
    }
    WEBVIEW2_KEYS
        .iter()
        .find_map(|key| {
            let reg = machine.run("reg", &["query", key, "/v", "pv"]).ok()?;
            webview2_version(&reg).map(str::to_owned)
        })
        .map_or(Found::Missing, Found::Version)
}

/// Returns the line of the Rust targets that a macOS bundle's module is
/// built for, from the sysroot of `rustc`.
fn find_rust_targets(machine: &impl Machine, rustc: impl AsRef<OsStr>) -> Line {
    let Ok(sysroot) = machine.run(rustc, &["--print", "sysroot"]) else {
        return needs::rust_targets(&[]).line(Found::Unchecked("rustc"));
    };
    let missing = missing_targets(Path::new(sysroot.trim()), |folder| machine.is_dir(folder));
    let found = if missing.is_empty() {
        Found::Present
    } else {
        Found::Missing
    };
    needs::rust_targets(&missing).line(found)
}

/// Returns the lines of pkg-config and the libraries that a build and the
/// app need on Linux.
fn find_libraries(machine: &impl Machine) -> Vec<Line> {
    // The pkg-config crate that the libraries' bindings build with runs the
    // program that `PKG_CONFIG` names.
    let pkg_config = machine
        .var("PKG_CONFIG")
        .unwrap_or_else(|| "pkg-config".into());
    let found = found_tool(machine.run(&pkg_config, &["--version"]));
    let can_ask = !matches!(found, Found::Missing | Found::Unusable(_));
    let modversion = |module: &str| {
        if can_ask {
            found_query(machine.run(&pkg_config, &["--modversion", module]))
        } else {
            Found::Unchecked("pkg-config")
        }
    };
    // Debian's ldconfig is in /sbin, which a user's PATH may not hold, and
    // other systems keep it there too, or link /sbin to where it is.
    let listed = machine.run("/sbin/ldconfig", &["-p"]).ok();
    let mut lines = vec![needs::pkg_config().line(found)];
    for library in needs::LIBRARIES {
        lines.push(library.need().line(modversion(library.module)));
    }
    let xkbcommon = find_shared(machine, listed.as_deref(), |file| file == XKBCOMMON_X11);
    lines.push(needs::xkbcommon_x11().line(xkbcommon));
    lines.push(needs::pipewire().line(modversion("libpipewire-0.3")));
    lines.push(needs::libclang().line(find_libclang(machine, listed.as_deref())));
    lines
}

/// Returns what was found of a shared library whose file name `matches`,
/// where the system's loader looks for one.
///
/// That is a folder of `LD_LIBRARY_PATH`, then `listed`, what `ldconfig -p`
/// wrote.
fn find_shared(
    machine: &impl Machine,
    listed: Option<&str>,
    matches: impl Fn(&str) -> bool,
) -> Found {
    let in_path = machine.var("LD_LIBRARY_PATH").is_some_and(|path| {
        std::env::split_paths(&path)
            .any(|folder| machine.entries(&folder).iter().any(|file| matches(file)))
    });
    match listed {
        _ if in_path => Found::Present,
        Some(listed) if lists(listed, ARCH, &matches) => Found::Present,
        Some(_) => Found::Missing,
        None => Found::Unchecked("ldconfig"),
    }
}

/// Returns what was found of libclang and the headers of clang's own that
/// bindgen reads C headers with, as clang-sys and bindgen look for them.
///
/// clang-sys looks only where `LIBCLANG_PATH` points when it is set, at a
/// file or in a folder. Else it looks in the loader's list, `listed`, and in
/// Debian's and Ubuntu's `/usr/lib/llvm-<version>/lib`. The headers come
/// with `clang`, which bindgen asks for them, or are in a `clang/<version>`
/// folder beside the library.
fn find_libclang(machine: &impl Machine, listed: Option<&str>) -> Found {
    if let Some(path) = machine.var("LIBCLANG_PATH").map(PathBuf::from) {
        let file = path
            .file_name()
            .is_some_and(|file| is_libclang(&file.to_string_lossy()));
        let named = (file && machine.is_file(&path))
            || machine.entries(&path).iter().any(|file| is_libclang(file));
        return if named {
            Found::Present
        } else {
            Found::Missing
        };
    }
    let usr_lib = Path::new("/usr/lib");
    let llvm: Vec<PathBuf> = machine
        .entries(usr_lib)
        .into_iter()
        .filter(|name| name.starts_with("llvm-"))
        .map(|name| usr_lib.join(name).join("lib"))
        .collect();
    let library = llvm
        .iter()
        .any(|folder| machine.entries(folder).iter().any(|file| is_libclang(file)))
        || listed.is_some_and(|listed| lists(listed, ARCH, is_libclang));
    let bases = llvm
        .iter()
        .map(PathBuf::as_path)
        .chain([usr_lib, Path::new("/usr/lib64")]);
    let headers = program_exists(machine, Path::new("clang"), false)
        || bases.into_iter().any(|base| {
            let clang = base.join("clang");
            machine.entries(&clang).iter().any(|version| {
                machine.is_file(&clang.join(version).join("include").join("stddef.h"))
            })
        });
    match (library && headers, listed) {
        (true, _) => Found::Present,
        (false, None) if llvm.is_empty() => Found::Unchecked("ldconfig"),
        (false, _) => Found::Missing,
    }
}

/// Returns whether the pluginval that `cargo hapto validate` runs without
/// `--pluginval` can be started, on Windows when `windows`.
fn find_pluginval(machine: &impl Machine, windows: bool) -> Found {
    let pluginval = validate::pluginval_to_run(None, machine.var("PLUGINVAL"));
    if program_exists(machine, &validate::program(&pluginval), windows) {
        Found::Present
    } else {
        Found::Missing
    }
}

/// Returns the report, which has a line for each check with its name, the
/// version it found and what that means, in aligned columns.
///
/// Below each line that isn't ok, the report says what to do, and on Linux
/// the line's package on Debian and Ubuntu. On Linux, a last line gives the
/// command that installs the packages of what Hapto needs and that failed or
/// couldn't be checked.
fn report(lines: &[Line], system: System) -> String {
    let linux = system == System::Linux;
    let name_width = lines.iter().map(|line| line.name.len()).max().unwrap_or(0);
    let version_width = lines
        .iter()
        .filter_map(|line| line.version.as_ref())
        .map(String::len)
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for line in lines {
        let version = line.version.as_deref().unwrap_or("");
        let status = line.verdict.status();
        let columns = if version_width == 0 {
            format!("{:name_width$}  {status}", line.name)
        } else {
            format!(
                "{:name_width$}  {version:version_width$}  {status}",
                line.name
            )
        };
        text.push_str(&columns);
        text.push('\n');
        if let Some(hint) = line.verdict.hint() {
            text.push_str(&" ".repeat(name_width + 2));
            text.push_str(hint);
            if let Some(package) = line.debian.filter(|_| linux) {
                text.push_str(&format!(" On Debian and Ubuntu, its package is {package}."));
            }
            text.push('\n');
        }
    }
    let packages: Vec<&str> = lines
        .iter()
        .filter(|line| matches!(line.verdict, Verdict::Needed(..)))
        .filter_map(|line| line.debian)
        .collect();
    if linux && !packages.is_empty() {
        text.push_str("\nOn Debian and Ubuntu, this installs those packages:\n");
        text.push_str(&format!("  sudo apt install {}\n", packages.join(" ")));
    }
    text
}

/// Returns the report's last line, which says that Hapto has what it needs,
/// and how many lines couldn't be checked, if any.
///
/// # Errors
///
/// Returns how many of the things that Hapto needs are missing, too old or
/// unusable.
fn outcome(lines: &[Line]) -> Result<String> {
    let count =
        |which: fn(&Verdict) -> bool| lines.iter().filter(|line| which(&line.verdict)).count();
    match count(Verdict::fails) {
        0 => {}
        1 => bail!("1 thing that Hapto needs is missing, too old or unusable"),
        failed => bail!("{failed} things that Hapto needs are missing, too old or unusable"),
    }
    Ok(match count(Verdict::unchecked) {
        0 => "Everything that Hapto needs was found.".to_owned(),
        1 => "Nothing that Hapto needs is missing, but 1 line couldn't be checked.".to_owned(),
        unchecked => {
            format!(
                "Nothing that Hapto needs is missing, but {unchecked} lines couldn't be checked."
            )
        }
    })
}
