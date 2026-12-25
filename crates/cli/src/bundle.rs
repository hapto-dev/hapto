//! `cargo hapto build`: a plugin crate's VST3 bundle, on macOS its Audio
//! Units component, and its standalone app when the manifest says that the
//! app ships, built and laid out in one command, in any shell.
//!
//! It builds the crate's page when the crate has one, then the crate in
//! release, or in debug with `--debug`, then lays the bundles out under
//! `target/bundle/` and prints their paths; with `--install` or
//! `--install-system` it copies them into the folders that hosts scan. Each
//! bundle holds the files that the manifest lists as its resources
//! (`resources.rs`). The app is a second build, of the crate's standalone
//! binary, laid out with the same resources (`app.rs`), and no install
//! copies it. `--format` narrows one run to the outputs that it names.
//! [`Layout::of`] returns the VST3 bundle's layout for the system's module
//! format. On Linux the page's helper goes beside the module. On macOS the
//! module is universal, each bundle is signed ad hoc (`mach_o.rs`), and a
//! module that exports an Audio Unit records its component (`component.rs`).
//! With `--sign` the run signs what it lays out for other people's computers
//! (`sign.rs`).

mod app;
mod component;
mod format;
mod layout;
mod mach_o;
mod plan;
mod plist;
mod resources;
mod sign;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::slice;

use anyhow::{Context as _, Result, anyhow, bail};

use self::format::Arch;

pub(crate) use self::component::Component;
pub(crate) use self::format::Format;
pub(crate) use self::layout::Folder;
use self::layout::Layout;
pub(crate) use self::mach_o::{MINIMUM_MACOS, missing_targets};
pub(crate) use self::plan::Output;
use self::plan::{AppStep, Plan};
pub(crate) use self::resources::Resources;
pub(crate) use self::sign::Signer;
use crate::helper;
use crate::page::{self, PAGE_DEV_URL};
use crate::tool::{self, Artifact, cargo};
use crate::workspace::{Plugin, Workspace};

/// The Windows error a copy over a file another process holds fails with:
/// `ERROR_SHARING_VIOLATION`.
const SHARING_VIOLATION: i32 = 32;

/// The macOS process that keeps the list of installed Audio Units
/// components.
const REGISTRAR: &str = "AudioComponentRegistrar";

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
    /// Copy the bundles to the per-user plugin folders.
    #[arg(long, conflicts_with = "install_system")]
    install: bool,
    /// Copy the bundles to the plugin folders for every user, from an
    /// administrator's shell on Windows. On Linux and macOS those folders
    /// need root, so when copies are refused, the command prints the `sudo`
    /// commands that install the bundles.
    #[arg(long)]
    install_system: bool,
    /// Sign the bundles, and the app, for other people's computers, as
    /// `[package.metadata.hapto.sign]` in the manifest says: on macOS with a
    /// Developer ID and Apple's notarization, and on Windows with
    /// Authenticode.
    #[arg(long, conflicts_with = "debug")]
    sign: bool,
    /// Lay out only this, of what the crate declares. Give it again, or
    /// several with commas, for more than one.
    #[arg(long, value_enum, value_name = "FORMAT", value_delimiter = ',')]
    format: Vec<Output>,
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
            sign: line.sign,
            only: line.format,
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
    /// The plugin folders to copy the bundles into, if any.
    pub(crate) install: Option<Folder>,
    /// Whether to sign for other people's computers.
    pub(crate) sign: bool,
    /// The outputs that `--format` narrows the run to; none lays out all
    /// that the crate declares.
    pub(crate) only: Vec<Output>,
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

/// A bundle under `target/bundle/`.
#[derive(Debug)]
pub(crate) struct Bundle {
    /// The bundle's folder.
    pub(crate) path: PathBuf,
    /// The bundle's layout, which holds the folders that it installs to.
    layout: &'static Layout,
}

/// The plugin bundles that [`build`] laid out.
#[derive(Debug, Default)]
pub(crate) struct Bundles {
    /// The VST3 bundle, unless the run was narrowed to other outputs.
    pub(crate) vst3: Option<Bundle>,
    /// The Audio Units component's bundle, when the module exports one.
    pub(crate) component: Option<ComponentBundle>,
    /// On macOS, when the module exports no Audio Unit, the component's
    /// bundle that an earlier build may have laid out, which [`build`]
    /// removed. An install warns about the copies of it that hosts still
    /// find.
    stale: Option<Bundle>,
}

/// An Audio Units component's bundle.
#[derive(Debug)]
pub(crate) struct ComponentBundle {
    pub(crate) bundle: Bundle,
    /// The component that the module records.
    pub(crate) component: Component,
}

/// Why a bundle wasn't installed.
#[derive(Debug)]
pub(crate) enum InstallError {
    /// The folder for every user refused the copy, which needs root.
    NeedsRoot(RootCopy),
    /// Any other failure.
    Other(anyhow::Error),
}

/// A copy of a bundle into the folder for every user, which needs root.
/// Cargo and npm can't run as root in the user's checkout, so `cargo hapto`
/// doesn't, and the user makes the copy with `sudo`.
#[derive(Debug)]
pub(crate) struct RootCopy {
    /// The path that refused the copy, and the error.
    refusal: String,
    /// The bundle that [`build`] laid out.
    bundle: PathBuf,
    /// The installed bundle's path.
    installed: PathBuf,
    /// Whether macOS has to read its components again after the copy.
    rescan: bool,
}

impl Bundle {
    /// Copies the bundle into its layout's user or system folder, as `folder`
    /// picks, in place of the one there, and warns when the other folder
    /// holds a bundle of the same name, since the host then picks one.
    ///
    /// # Errors
    ///
    /// Returns a copy that needs root, or any other failure, worded by
    /// [`copy_error`] when it is the copy's.
    fn install(&self, folder: Folder) -> Result<(), InstallError> {
        let installed = self.installed(folder)?;
        mirror(&self.path, &installed).map_err(|(path, error)| {
            let refusal = format!("{}: {error}", path.display());
            if needs_root(&error, folder) {
                InstallError::NeedsRoot(RootCopy {
                    refusal,
                    bundle: self.path.clone(),
                    installed: installed.clone(),
                    rescan: false,
                })
            } else {
                InstallError::Other(anyhow!(copy_error(&error, &path, folder)))
            }
        })?;
        println!("installed {}", installed.display());
        let other = self.installed(folder.other())?;
        if other.exists() {
            eprintln!(
                "warning: {} is there too; with two copies the host picks one",
                other.display()
            );
        }
        Ok(())
    }

    /// Warns about each installed copy of the bundle, which is one that this
    /// build no longer makes, because hosts still find the copy.
    fn warn_if_installed(&self) {
        for folder in [Folder::User, Folder::System] {
            if let Ok(installed) = self.installed(folder)
                && installed.exists()
            {
                eprintln!(
                    "warning: {} is from an earlier install, but this build makes no such \
                     bundle, and hosts still find it, so remove it",
                    installed.display()
                );
            }
        }
    }

    /// Returns where the bundle is installed in its layout's user or system
    /// folder, as `folder` picks.
    ///
    /// # Errors
    ///
    /// Returns which variable that names the folder is not set.
    fn installed(&self, folder: Folder) -> Result<PathBuf> {
        let name = self
            .path
            .file_name()
            .context("a bundle's path has no folder name")?;
        Ok(self
            .layout
            .install_folder(folder, std::env::var_os)?
            .join(name))
    }
}

impl Bundles {
    /// Copies each bundle into its layout's user or system folder, as
    /// `folder` picks, whether or not an earlier copy failed, and warns about
    /// an installed copy of a stale bundle.
    ///
    /// # Errors
    ///
    /// Returns each install that failed, as [`joined`] words them.
    fn install(&self, folder: Folder) -> Result<()> {
        let mut installs = Vec::new();
        if let Some(vst3) = &self.vst3 {
            installs.push(vst3.install(folder));
        }
        if let Some(component) = &self.component {
            installs.push(component.install(folder));
        }
        if let Some(stale) = &self.stale {
            stale.warn_if_installed();
        }
        joined(installs)
    }
}

impl ComponentBundle {
    /// Copies the bundle into its layout's user or system folder, as `folder`
    /// picks, and has macOS read its components again, so that a host started
    /// after the install, and `auval`, find this build.
    ///
    /// # Errors
    ///
    /// Returns a copy that needs root, any other failure of the copy, or why
    /// the components couldn't be read again.
    pub(crate) fn install(&self, folder: Folder) -> Result<(), InstallError> {
        self.bundle.install(folder).map_err(|error| match error {
            InstallError::NeedsRoot(copy) => InstallError::NeedsRoot(RootCopy {
                rescan: true,
                ..copy
            }),
            other => other,
        })?;
        rescan().map_err(InstallError::Other)
    }
}

/// Ends `AudioComponentRegistrar`, which caches the installed components, so
/// launchd starts it again and it rereads them when a host next opens a
/// component. `killall` fails when no registrar is running, so its exit
/// status is ignored.
///
/// # Errors
///
/// Returns an error if `killall` can't run.
fn rescan() -> Result<()> {
    Command::new("killall")
        .args(["-9", REGISTRAR])
        .output()
        .with_context(|| format!("killall {REGISTRAR}"))?;
    Ok(())
}

impl From<anyhow::Error> for InstallError {
    fn from(error: anyhow::Error) -> InstallError {
        InstallError::Other(error)
    }
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::NeedsRoot(copy) => f.write_str(&root_commands(slice::from_ref(copy))),
            InstallError::Other(error) => write!(f, "{error:#}"),
        }
    }
}

impl std::error::Error for InstallError {}

/// Returns `Ok` when each of `installs` succeeded, else one error that lists
/// each failure, and then, for the copies that need root, the commands that
/// make them, as [`root_commands`] words them.
fn joined(installs: Vec<Result<(), InstallError>>) -> Result<()> {
    let mut refused = Vec::new();
    let mut failures = Vec::new();
    for install in installs {
        match install {
            Ok(()) => {}
            Err(InstallError::NeedsRoot(copy)) => refused.push(copy),
            Err(InstallError::Other(error)) => failures.push(Err(error)),
        }
    }
    if !refused.is_empty() {
        failures.push(Err(anyhow!(root_commands(&refused))));
    }
    tool::joined(failures)
}

/// Returns whether a copy into `folder` that failed with `error` needs root:
/// a refused copy into the folder for every user, on Linux and macOS.
fn needs_root(error: &io::Error, folder: Folder) -> bool {
    !cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied && folder == Folder::System
}

/// Words a failed copy into `folder`, which failed at `path`: the host holding
/// the module, the folder needing an administrator, or the error itself.
fn copy_error(error: &io::Error, path: &Path, folder: Folder) -> String {
    let at = path.display();
    let refused = error.kind() == io::ErrorKind::PermissionDenied && folder == Folder::System;
    if cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION) {
        format!(
            "{at}: {error}\nquit the host first, because it keeps the module in use once \
             an editor has opened"
        )
    } else if cfg!(windows) && refused {
        format!(
            "{at}: {error}\n--install-system needs an administrator's shell, and --install \
             copies to the per-user folder, which needs none"
        )
    } else {
        format!("{at}: {error}")
    }
}

/// Words `refused`, the copies that need root, with the commands that make
/// them with `sudo`. When one of them is a component's, the commands end with
/// the one that has macOS read its components again, which runs without
/// `sudo`, because the registrar that it ends is the user's own.
fn root_commands(refused: &[RootCopy]) -> String {
    let mut lines: Vec<String> = refused.iter().map(|copy| copy.refusal.clone()).collect();
    lines.push("--install-system needs root, so install what this command built with".to_owned());
    // Removing the old bundle first leaves a running host the files that it
    // has loaded, as an install's rename does, and drops what the new bundle
    // lacks. The copy names the bundle's whole path, so it lands right whether
    // or not the folder was there.
    lines.extend(refused.iter().map(|copy| {
        let parent = copy.installed.parent().unwrap_or(&copy.installed);
        format!(
            "  sudo mkdir -p {} && sudo rm -rf {} && sudo cp -R {} {}",
            quoted(parent),
            quoted(&copy.installed),
            quoted(&copy.bundle),
            quoted(&copy.installed)
        )
    }));
    if refused.iter().any(|copy| copy.rescan) {
        lines.push(format!("  killall -9 {REGISTRAR}"));
        lines.push(
            "running the last command as yourself, without sudo, so that macOS reads its \
             components again,"
                .to_owned(),
        );
    }
    lines.push(
        "or use --install, which copies to the per-user folders and needs neither".to_owned(),
    );
    lines.join("\n")
}

/// Returns `path` in single quotes for a POSIX shell, so that no character
/// in it, such as `$` or `!`, has a meaning there.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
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

/// Runs `cargo hapto build` with `options`.
///
/// # Errors
///
/// Returns the step that failed and why.
pub(crate) fn run(options: &Options) -> Result<()> {
    let (workspace, plugin) = Workspace::find(options.package.as_deref())?;
    let only = &options.only;
    let format = Format::of_system(std::env::consts::OS);
    plan::refuse_undeclared(only, &plugin, format)?;
    plan::refuse_install_of_the_app_alone(only, options.install)?;
    let signer = if options.sign {
        Signer::of(&workspace, &plugin, format)?
    } else {
        Signer::Local
    };
    let bundles = build(
        &workspace,
        &plugin,
        options.page,
        options.profile,
        only,
        signer,
    )?;
    plan::refuse_no_component(only, &bundles, &plugin)?;
    if let Some(folder) = options.install {
        bundles.install(folder)?;
    }
    // The note is for a host, which loads a bundle.
    let for_a_host = bundles.vst3.is_some() || bundles.component.is_some();
    if options.profile == Profile::Debug && plugin.page().is_some() && for_a_host {
        println!(
            "a debug build: run cargo hapto serve, and start the host with \
             {PAGE_DEV_URL} set to the address it prints, and the page reloads live"
        );
    }
    Ok(())
}

/// Builds `plugin`'s page, when `page` holds and it has one, and its module
/// in `profile`, and lays out its bundles under `target/bundle/`, with the
/// page's helper beside the module when the module needs one. When the
/// manifest says that the standalone app ships, builds that too and lays it
/// out there. A run narrowed to `only` builds and lays out those outputs
/// alone, of the ones that the plugin has, and `only` empty narrows nothing.
/// `signer` signs each of them. Returns the plugin's bundles.
///
/// An output that the plugin no longer has, the app or on macOS the
/// component, is removed from `target/bundle/` unless the run is narrowed
/// to others, so that folder holds only what the crate declares.
///
/// # Errors
///
/// Returns the step that failed and why.
pub(crate) fn build(
    workspace: &Workspace,
    plugin: &Plugin,
    page: bool,
    profile: Profile,
    only: &[Output],
    signer: Signer,
) -> Result<Bundles> {
    let format = Format::of_system(std::env::consts::OS);
    let plan = Plan::of(only, plugin.ships_standalone);
    // These checks come before the builds, which take minutes, so the command
    // fails at once for a name that no file can take, for a resource that is
    // not there, for a macOS bundle whose plugin has no id or whose targets
    // lack Rust's standard library, or for an app with no binary to build.
    let file = file_name(&plugin.name)?;
    let resources = Resources::of(plugin)?;
    let universal = match format {
        Format::MachO => Some(mach_o::Universal::new(workspace, plugin, &file)?),
        Format::Pe | Format::Elf => None,
    };
    let app = (plan.app == AppStep::LayOut)
        .then(|| app::bin(plugin, &file, format, &resources))
        .transpose()?;
    match plugin.page() {
        None => println!("{} has no page", plugin.package),
        Some(dir) if page => page::prepare(workspace, plugin, &dir)?,
        Some(_) => println!("skipped the page (--no-page): the bundle has the page last built"),
    }
    if file != plugin.name {
        println!(
            "the bundle is named {file:?}: a file name cannot hold all of {:?}",
            plugin.name
        );
    }
    let site = Site::new(workspace, file, resources, signer);
    if plan.app == AppStep::Remove {
        site.remove_app(format)?;
    }
    let bundles = match &universal {
        Some(universal) => universal.build(workspace, plugin, profile, &site, plan)?,
        None if plan.vst3 => build_native(workspace, plugin, profile, format, &site)?,
        None => Bundles::default(),
    };
    let app = match (app, &universal) {
        (None, _) => None,
        (Some(bin), Some(universal)) => {
            Some(universal.build_app(workspace, plugin, profile, &site, bin)?)
        }
        (Some(bin), None) => Some(app::build(workspace, plugin, profile, format, &site, bin)?),
    };
    site.notarize(&bundles, app)?;
    Ok(bundles)
}

/// Builds `plugin`'s module in `profile` for this system's processor, whose
/// modules are of `format`, and lays out its VST3 bundle at `site`, with the
/// page's helper beside the module when the module needs one.
///
/// # Errors
///
/// Returns the build that failed, or why its module can't be bundled.
fn build_native(
    workspace: &Workspace,
    plugin: &Plugin,
    profile: Profile,
    format: Format,
    site: &Site,
) -> Result<Bundles> {
    let artifacts = tool::build(&mut cargo_build(workspace, plugin, profile))?;
    let module = module_of(&artifacts, plugin)?;
    // `module_of` finds the file by this system's library prefix and suffix,
    // so its format is the system's.
    let (_, arch) = Format::read_file(&module)?;
    let webview = helper::needed_by(format, &artifacts);
    let vst3 = site.lay_out(Layout::of(format), &module, arch, |_, folder| {
        webview.map_or(Ok(()), |webview| {
            helper::build_beside(webview, &workspace.target, profile, folder)
        })
    })?;
    Ok(Bundles {
        vst3: Some(vst3),
        component: None,
        stale: None,
    })
}

/// Where [`build`] lays a plugin's bundles and its app out, the name it gives
/// them, the resources it puts in each, and what signs them.
#[derive(Debug)]
struct Site {
    /// `target/bundle`, which holds the bundles.
    root: PathBuf,
    /// The folder that each bundle is put together in before it moves into
    /// `root`.
    staging: PathBuf,
    /// The plugin's [`file_name`], which names each bundle and its module.
    file: String,
    /// The files that each bundle holds in its `Contents/Resources`.
    resources: Resources,
    signer: Signer,
}

impl Site {
    /// Returns the site under `workspace`'s target folder for bundles named
    /// `file` that hold `resources` and that `signer` signs.
    fn new(workspace: &Workspace, file: String, resources: Resources, signer: Signer) -> Site {
        Site {
            root: workspace.target.join("bundle"),
            staging: workspace.target.join("hapto").join("staging"),
            file,
            resources,
            signer,
        }
    }

    /// Lays out the bundle of `layout` with `module`, which is built for
    /// `arch`, as its module, and with the site's resources, and has `finish`
    /// add the rest, given the bundle's folder and the folder that holds the
    /// module. The resources go in before `finish` runs, because on macOS it
    /// signs the bundle, and the signature covers them. The site's signer
    /// signs what `finish` leaves. The bundle is put together under `staging`
    /// and replaces the one in `root` only once it is signed, so a failed
    /// step leaves no half-built bundle there. One that Apple notarizes stays
    /// under `staging` until [`notarize`](Site::notarize).
    ///
    /// # Errors
    ///
    /// Returns the step that failed, `finish`'s included.
    fn lay_out(
        &self,
        layout: &'static Layout,
        module: &Path,
        arch: Arch,
        finish: impl FnOnce(&Path, &Path) -> Result<()>,
    ) -> Result<Bundle> {
        let (staged, staged_module) = layout.paths(&self.staging, &self.file, arch);
        remove_dir(&staged)?;
        let folder = staged_module
            .parent()
            .context("a module path has no folder")?;
        fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
        fs::copy(module, &staged_module).with_context(|| module.display().to_string())?;
        self.resources.copy_into_bundle(&staged)?;
        finish(&staged, folder)?;
        self.signer.sign(&staged)?;
        let path = layout.bundle(&self.root, &self.file);
        if self.signer.notary().is_none() {
            self.move_in(&staged, &path)?;
        }
        Ok(Bundle { path, layout })
    }

    /// Has Apple notarize `bundles` and `app`, which one run laid out, when
    /// the site's signer signs with a Developer ID, and then moves them from
    /// `staging` into `root`.
    ///
    /// # Errors
    ///
    /// Returns the step that failed, or what Apple found wrong. What was in
    /// `root` stays there, unless only the ticket is missing.
    fn notarize(&self, bundles: &Bundles, app: Option<PathBuf>) -> Result<()> {
        let Some(notary) = self.signer.notary() else {
            return Ok(());
        };
        let component = bundles
            .component
            .as_ref()
            .map(|component| &component.bundle);
        let laid_out: Vec<PathBuf> = [bundles.vst3.as_ref(), component]
            .into_iter()
            .flatten()
            .map(|bundle| bundle.path.clone())
            .chain(app)
            .collect();
        if laid_out.is_empty() {
            return Ok(());
        }
        // Each has the name under `staging` that it has in `root`.
        let staged: Vec<PathBuf> = laid_out
            .iter()
            .filter_map(|path| Some(self.staging.join(path.file_name()?)))
            .collect();
        notary
            .notarize(&staged, &self.staging.with_file_name("notarize"))
            .context("Apple hasn't notarized the new bundles, so target/bundle has none of them")?;
        for (staged, path) in staged.iter().zip(&laid_out) {
            self.move_in(staged, path)?;
        }
        notary.staple(&laid_out)
    }

    /// Moves `staged`, a bundle or an app put together under `staging`, to
    /// `path` in `root`, in place of the one there, which goes aside first
    /// ([`put_aside`](Site::put_aside)).
    ///
    /// # Errors
    ///
    /// Returns the path that couldn't be made or renamed. The one that was
    /// there is back in its place then.
    fn move_in(&self, staged: &Path, path: &Path) -> Result<()> {
        fs::create_dir_all(&self.root).with_context(|| self.root.display().to_string())?;
        let aside = self.put_aside(path)?;
        if let Err(error) = fs::rename(staged, path) {
            if let Some(aside) = aside {
                let _ = fs::rename(aside, path);
            }
            return Err(error).with_context(|| path.display().to_string());
        }
        self.sweep();
        println!("bundled {}", path.display());
        Ok(())
    }

    /// Returns the folder that holds what [`put_aside`](Site::put_aside)
    /// took out of `root`: `replaced`, beside the staging folder.
    fn replaced(&self) -> PathBuf {
        self.staging.with_file_name("replaced")
    }

    /// Moves the bundle or the app at `path` out of `root`, to a name of its
    /// own in [`replaced`](Site::replaced), and returns where it went, or
    /// `None` when nothing was there. [`sweep`](Site::sweep) removes it.
    ///
    /// A removal in place stops at a file that is in use, as an app's
    /// program is on Windows while the app runs, and leaves half of what was
    /// there. A rename moves the whole folder even then. Windows refuses the
    /// rename too while a program has the folder as its working folder or
    /// holds one of its files open, and then nothing has changed.
    ///
    /// # Errors
    ///
    /// Returns the path that couldn't be made or renamed, and on Windows
    /// what to quit.
    fn put_aside(&self, path: &Path) -> Result<Option<PathBuf>> {
        if !path.exists() {
            return Ok(None);
        }
        let folder = self.replaced();
        fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let name = path.file_name().context("a bundle's path has no name")?;
        let name = name.to_string_lossy();
        // An earlier one may still be there, in use.
        let aside = (0_u32..)
            .map(|turn| folder.join(format!("{turn} {name}")))
            .find(|aside| !aside.exists())
            .context("no name is free")?;
        fs::rename(path, &aside).with_context(|| {
            let hint = if cfg!(windows) {
                ". Quit a program that has it as its working folder or holds one of its files \
                 open, or leave the folder in a shell, and build again"
            } else {
                ""
            };
            format!("{} couldn't be moved out of the way{hint}", path.display())
        })?;
        Ok(Some(aside))
    }

    /// Removes what [`put_aside`](Site::put_aside) took out of `root`, in
    /// this run and in earlier ones, as far as it can. What is still in use
    /// stays for a later sweep.
    fn sweep(&self) {
        let Ok(entries) = fs::read_dir(self.replaced()) else {
            return;
        };
        for entry in entries.flatten() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }

    /// Removes the bundle of `layout` that an earlier build laid out, if there
    /// is one, and returns where it was.
    ///
    /// # Errors
    ///
    /// Returns why the bundle couldn't be removed.
    fn remove(&self, layout: &'static Layout) -> Result<Bundle> {
        let path = layout.bundle(&self.root, &self.file);
        if path.exists() {
            remove_dir(&path)?;
            println!("removed {}, which this build doesn't make", path.display());
        }
        Ok(Bundle { path, layout })
    }
}

/// Removes the folder `path` and what it holds, if it is there.
fn remove_dir(path: &Path) -> Result<()> {
    if path.exists() {
        fs::remove_dir_all(path).with_context(|| path.display().to_string())?;
    }
    Ok(())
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
