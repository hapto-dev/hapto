//! `cargo hapto build`: a plugin crate's VST3 bundle, built and laid out in
//! one command, in any shell.
//!
//! It builds the crate's page when the crate has one, then the crate in
//! release, or in debug with `--debug`, then lays the bundle out under
//! `target/bundle/` and prints its path; with `--install` or
//! `--install-system` it copies the bundle into a VST3 folder the host scans.
//! [`Layout::of`] returns the bundle's layout for the system's module format.
//! On Linux the page's helper goes beside the module. On macOS the module is
//! universal, and the bundle is signed ad hoc (`mach_o.rs`).

mod format;
mod layout;
mod mach_o;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, anyhow, bail};

use self::format::Arch;

pub(crate) use self::format::Format;
use self::layout::{Folder, Layout};
use crate::helper;
use crate::page::{self, PAGE_DEV_URL};
use crate::tool::{self, Artifact, cargo};
use crate::workspace::{Plugin, Workspace};

/// The Windows error a copy over a file another process holds fails with:
/// `ERROR_SHARING_VIOLATION`.
const SHARING_VIOLATION: i32 = 32;

/// What `cargo hapto build` reads from its command line.
#[derive(Clone, Debug, PartialEq, Eq, clap::Args)]
pub(crate) struct Line {
    /// The plugin crate, by its package name; else the one the folder is
    /// in, or the workspace's only one.
    #[arg(short, long, value_name = "CRATE")]
    package: Option<String>,
    /// Skip the page, for a Rust-only rebuild: the bundle has the page last
    /// built.
    #[arg(long)]
    no_page: bool,
    /// Bundle the debug build, which loads its page from a dev server.
    #[arg(long)]
    debug: bool,
    /// Copy the bundle to the per-user VST3 folder.
    #[arg(long, conflicts_with = "install_system")]
    install: bool,
    /// Copy the bundle to the VST3 folder for every user, from an
    /// administrator's shell on Windows. On Linux and macOS that folder needs
    /// root, so a refused copy prints the `sudo` commands that install the
    /// bundle.
    #[arg(long)]
    install_system: bool,
}

impl From<Line> for Options {
    fn from(line: Line) -> Options {
        Options {
            package: line.package,
            page: !line.no_page,
            profile: if line.debug {
                Profile::Debug
            } else {
                Profile::Release
            },
            install: match (line.install, line.install_system) {
                (true, _) => Some(Folder::User),
                (false, true) => Some(Folder::System),
                (false, false) => None,
            },
        }
    }
}

/// What `cargo hapto build` was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    /// The plugin crate, by its package name; `None` finds it.
    pub(crate) package: Option<String>,
    /// Whether to build the crate's page first; `--no-page` turns it off.
    pub(crate) page: bool,
    /// The build the module comes from; `--debug` picks the debug one.
    pub(crate) profile: Profile,
    /// The VST3 folder to copy the bundle into, if any.
    pub(crate) install: Option<Folder>,
}

/// The Cargo build a bundle's module comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    /// The optimised build, for listening and for shipping.
    Release,
    /// The debug build, which loads its page from a dev server when the
    /// host's environment sets `HAPTO_PAGE_DEV_URL`, so the page reloads live
    /// in the host. Its DSP runs unoptimised.
    Debug,
}

impl Profile {
    /// Returns the arguments `cargo build` takes for it.
    pub(crate) fn cargo_args(self) -> &'static [&'static str] {
        match self {
            Profile::Release => &["--release"],
            Profile::Debug => &[],
        }
    }
}

/// A bundle that [`build`] laid out.
#[derive(Debug)]
pub(crate) struct Bundle {
    /// The bundle's folder.
    pub(crate) path: PathBuf,
    /// The bundle's layout, which holds the folders that it installs to.
    layout: &'static Layout,
}

/// The characters a Windows file name cannot hold, besides control
/// characters.
const NOT_IN_A_FILE_NAME: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// The device names Windows keeps, whatever follows them after a dot, the
/// superscript digits among them.
const DEVICES: &[&str] = &[
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM0",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT0",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// Returns the name a plugin's bundle and module take on disk: its name,
/// which hosts show, with each character a Windows file name cannot hold
/// written as `-`, and trailing dots and spaces dropped. So a name with a
/// `/` or a `:` still names one file in the bundle's folder, and never a
/// path out of it.
///
/// # Errors
///
/// Returns why the name names no file: nothing is left of it, or it is a
/// device name Windows keeps.
pub(crate) fn file_name(name: &str) -> Result<String> {
    let mapped: String = name
        .chars()
        .map(|c| {
            if c.is_control() || NOT_IN_A_FILE_NAME.contains(&c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let mapped = mapped.trim_end_matches(['.', ' ']).to_owned();
    if mapped.trim().is_empty() {
        bail!("the plugin's name {name:?} leaves no file name for its bundle");
    }
    // Windows takes a device's name with anything after a dot for the
    // device, and spaces before the dot with it.
    let base = mapped.split('.').next().unwrap_or_default().trim_end();
    if DEVICES
        .iter()
        .any(|device| base.eq_ignore_ascii_case(device))
    {
        bail!(
            "the plugin's name {name:?} is a device name Windows keeps, so it cannot name \
             its bundle"
        );
    }
    Ok(mapped)
}

/// Words a failed copy of `bundle` into `folder`, as `installed`, which failed
/// at `path`: the host holding the module, the folder needing an
/// administrator or root, or the error itself.
pub(crate) fn copy_error(
    error: &io::Error,
    path: &Path,
    folder: Folder,
    bundle: &Path,
    installed: &Path,
) -> String {
    let at = path.display();
    let refused = error.kind() == io::ErrorKind::PermissionDenied && folder == Folder::System;
    if cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION) {
        format!(
            "{at}: {error}\nquit the host first, because it keeps the module in use once \
             an editor has opened"
        )
    } else if refused && cfg!(windows) {
        format!(
            "{at}: {error}\n--install-system needs an administrator's shell, and --install \
             copies to the per-user folder, which needs none"
        )
    } else if refused {
        // Cargo and npm can't run as root in the user's checkout, so only the
        // copy does. Removing the old bundle first leaves a running host the
        // files that it has loaded, as an install's rename does, and drops
        // what the new bundle lacks. The copy names the bundle's whole path,
        // so it lands right whether or not the folder was there.
        let parent = installed.parent().unwrap_or(installed);
        format!(
            "{at}: {error}\n--install-system needs root, so install the bundle that this \
             command built with\n  sudo mkdir -p {} && sudo rm -rf {} && sudo cp -R {} {}\nor \
             use --install, which copies to the per-user folder and needs neither",
            quoted(parent),
            quoted(installed),
            quoted(bundle),
            quoted(installed)
        )
    } else {
        format!("{at}: {error}")
    }
}

/// Returns `path` in single quotes for a POSIX shell, so that no character
/// in it, such as `$` or `!`, has a meaning there.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

/// Runs `cargo hapto build` with `options`.
///
/// # Errors
///
/// Returns the step that failed and why.
pub(crate) fn run(options: &Options) -> Result<()> {
    let (workspace, plugin) = Workspace::find(options.package.as_deref())?;
    let bundle = build(&workspace, &plugin, options.page, options.profile)?;
    if let Some(folder) = options.install {
        install(&bundle, folder)?;
    }
    if options.profile == Profile::Debug {
        println!(
            "a debug build: run cargo hapto serve, and start the host with \
             {PAGE_DEV_URL} set to the address it prints, and the page reloads live"
        );
    }
    Ok(())
}

/// A module that a build wrote, before it is laid out.
struct Built {
    /// The module's file.
    module: PathBuf,
    /// A processor that the module holds code for, which places it in the
    /// bundle.
    arch: Arch,
    /// The manifest of the `hapto-webview` whose helper goes beside the
    /// module, when the module needs one.
    webview: Option<PathBuf>,
}

/// Builds `plugin`'s page, when `page` holds and it has one, and its module
/// in `profile`, and lays out its bundle under `target/bundle/`, with the
/// page's helper beside the module when the module needs one. Returns the
/// bundle.
///
/// # Errors
///
/// Returns the step that failed and why.
pub(crate) fn build(
    workspace: &Workspace,
    plugin: &Plugin,
    page: bool,
    profile: Profile,
) -> Result<Bundle> {
    let format = Format::of_system(std::env::consts::OS);
    // These checks come before the builds, which take minutes, so the command
    // fails at once for a name that no file can take, or for a macOS bundle
    // whose plugin has no id or whose targets lack Rust's standard library.
    let file = file_name(&plugin.name)?;
    let universal = match format {
        Format::MachO => Some(mach_o::Universal::new(workspace, plugin, &file)?),
        Format::Pe | Format::Elf => None,
    };
    match plugin.page() {
        None => println!("{} has no page", plugin.package),
        Some(dir) if page => page::prepare(workspace, plugin, &dir)?,
        Some(_) => println!("skipped the page (--no-page): the bundle has the page last built"),
    }
    let built = match &universal {
        Some(universal) => universal.build(workspace, plugin, profile)?,
        None => build_native(workspace, plugin, profile, format)?,
    };
    let layout = Layout::of(format);
    let (bundle, module) = layout.paths(&workspace.target.join("bundle"), &file, built.arch);
    if file != plugin.name {
        println!(
            "the bundle is named {file:?}: a file name cannot hold all of {:?}",
            plugin.name
        );
    }
    let folder = lay_out(&built.module, &bundle, &module)?;
    if let Some(webview) = &built.webview {
        helper::build_beside(webview, &workspace.target, profile, &folder)?;
    }
    if let Some(universal) = &universal {
        universal.write_info_and_sign(&bundle)?;
    }
    println!("bundled {}", bundle.display());
    Ok(Bundle {
        path: bundle,
        layout,
    })
}

/// Builds `plugin`'s module in `profile` for this system's processor, whose
/// modules are of `format`.
///
/// # Errors
///
/// Returns the build that failed, or why its module can't be bundled.
fn build_native(
    workspace: &Workspace,
    plugin: &Plugin,
    profile: Profile,
    format: Format,
) -> Result<Built> {
    let artifacts = tool::build(&mut cargo_build(workspace, plugin, profile))?;
    let module = module_of(&artifacts, plugin)?;
    // `module_of` finds the file by this system's library prefix and suffix,
    // so its format is the system's.
    let (_, arch) = Format::read_file(&module)?;
    Ok(Built {
        module,
        arch,
        webview: helper::needed_by(format, &artifacts).map(Path::to_path_buf),
    })
}

/// Returns `cargo build` for `plugin`'s package in `profile`, run in
/// `workspace`'s root, to which a caller adds its own arguments.
pub(crate) fn cargo_build(workspace: &Workspace, plugin: &Plugin, profile: Profile) -> Command {
    let mut command = cargo();
    command
        .args(["build", "-p", &plugin.package])
        .args(profile.cargo_args())
        .current_dir(&workspace.root);
    command
}

/// Returns the module `plugin`'s build wrote, as its `artifacts` name it: the
/// `cdylib`'s library, wherever Cargo put it.
///
/// # Errors
///
/// Says the build named none.
pub(crate) fn module_of(artifacts: &[Artifact], plugin: &Plugin) -> Result<PathBuf> {
    let file = format!(
        "{}{}{}",
        std::env::consts::DLL_PREFIX,
        plugin.lib,
        std::env::consts::DLL_SUFFIX
    );
    artifacts
        .iter()
        .filter(|a| a.is(&plugin.lib, "cdylib"))
        .flat_map(|a| &a.files)
        .find(|path| path.file_name().is_some_and(|name| *name == *file))
        .cloned()
        .with_context(|| format!("cargo build of {} wrote no {file}", plugin.package))
}

/// Lays out `bundle` afresh with `built` as its `module`, and returns the
/// folder that holds the module.
fn lay_out(built: &Path, bundle: &Path, module: &Path) -> Result<PathBuf> {
    if bundle.exists() {
        fs::remove_dir_all(bundle).with_context(|| bundle.display().to_string())?;
    }
    let folder = module.parent().context("a module path has no folder")?;
    fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    fs::copy(built, module).with_context(|| built.display().to_string())?;
    Ok(folder.to_path_buf())
}

/// Copies the bundle into `folder`, in place of the one there, and warns when
/// the other folder holds a bundle of the same name, since the host then picks
/// one.
///
/// # Errors
///
/// Returns the copy's failure, worded by [`copy_error`].
pub(crate) fn install(bundle: &Bundle, folder: Folder) -> Result<()> {
    let name = bundle
        .path
        .file_name()
        .context("a bundle's path has no folder name")?;
    let parent = bundle.layout.install_folder(folder, std::env::var_os)?;
    let into = parent.join(name);
    mirror(&bundle.path, &into)
        .map_err(|(path, e)| anyhow!(copy_error(&e, &path, folder, &bundle.path, &into)))?;
    println!("installed {}", into.display());
    let other = bundle
        .layout
        .install_folder(folder.other(), std::env::var_os)?
        .join(name);
    if other.exists() {
        eprintln!(
            "warning: {} is there too; with two copies the host picks one",
            other.display()
        );
    }
    Ok(())
}

/// Makes the folder `to` hold what the folder `from` holds, file by file, and
/// returns the path that failed with its error. A file that `from` lacks is
/// removed from `to`, such as the helper of a plugin that no longer has a
/// page, or a `moduleinfo.json` that an earlier build left, which a host
/// would read in place of the module.
fn mirror(from: &Path, to: &Path) -> Result<(), (PathBuf, io::Error)> {
    fs::create_dir_all(to).map_err(|e| (to.to_path_buf(), e))?;
    for entry in fs::read_dir(from).map_err(|e| (from.to_path_buf(), e))? {
        let entry = entry.map_err(|e| (from.to_path_buf(), e))?;
        let (source, dest) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            mirror(&source, &dest)?;
        } else {
            copy_file(&source, &dest).map_err(|e| (dest.clone(), e))?;
        }
    }
    for entry in fs::read_dir(to).map_err(|e| (to.to_path_buf(), e))? {
        let path = entry.map_err(|e| (to.to_path_buf(), e))?.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        if !from.join(name).exists() {
            let removed = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            removed.map_err(|e| (path, e))?;
        }
    }
    Ok(())
}

/// Copies the file `from` to `to`. Off Windows it copies to a new file beside
/// `to` and renames that over `to`, because writing into a module that a host
/// has loaded crashes the host, and a rename leaves the host its old file.
/// Windows refuses to replace a loaded module either way, so there it copies
/// in place, and [`copy_error`] tells the user to quit the host.
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    if cfg!(windows) {
        return fs::copy(from, to).map(drop);
    }
    let mut name = OsString::from(".");
    name.push(to.file_name().unwrap_or_default());
    name.push(".new");
    let staged = to.with_file_name(name);
    fs::copy(from, &staged)
        .and_then(|_| fs::rename(&staged, to))
        .inspect_err(|_| {
            let _ = fs::remove_file(&staged);
        })
}
