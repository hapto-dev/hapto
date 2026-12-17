//! `cargo hapto dev`: a plugin running while its author edits it.
//!
//! - **Standalone**, the default: the crate's standalone binary, the plugin
//!   through Hapto's standalone exporter in a window of its own. A change to
//!   a member's Rust rebuilds it, and the running app is asked to quit,
//!   keeping its saved block, and started again with it.
//! - **`--host`**: the same binary, built with the dev host, which runs the
//!   plugin through the VST3 exporter or the C interface with a settings
//!   window, and restarts the same way.
//!
//! In each, the page comes from its dev server, so an edit to the page shows
//! at once, and the app writes the page's bindings again after each build.
//! In each, a plugin that takes MIDI gets a keyboard in a window of its own.
//! On Linux the page's helper is built too, and put beside the app. A real
//! host takes the debug bundle instead, with its page from `cargo hapto
//! serve`.

#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};

use crate::bundle::{Format, Profile, Resources, cargo_build};
use crate::helper;
use crate::page::{self, DEV_PORT, DevServer, PAGE_DEV_URL};
use crate::page_bindings;
use crate::tool;
use crate::watch::Watch;
use crate::workspace::{Plugin, Workspace};

/// The exit code with which the app asks to be started again at once, as a
/// switch of the dev host's format does: `hapto-standalone`'s own, which a
/// test reads, since this command links no Hapto crate. Not 3, which the C
/// runtime's `abort` can exit with, nor 101, a panic's.
pub(crate) const RELAUNCH: i32 = 75;

/// The file in the session that says the author closed the app's keyboard:
/// `hapto-standalone`'s own name for it, which a test reads. Each run of
/// this command removes it, so the keyboard stays closed for one run.
const KEYBOARD_CLOSED: &str = "keyboard-closed";

/// How often the app and the sources are looked at.
const POLL: Duration = Duration::from_millis(400);

/// Where the app's page comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageSource {
    /// No page: the crate has none, or `--no-page`.
    None,
    /// The dev server, whose address a debug build reads.
    Server,
    /// Built into the app, as a release build embeds it.
    Built,
}

/// Returns where the page comes from, for a crate that `has_page` and a
/// run that `wants` it, built in `profile`.
fn page_source(has_page: bool, wants: bool, profile: Profile) -> PageSource {
    match (has_page && wants, profile) {
        (false, _) => PageSource::None,
        (true, Profile::Debug) => PageSource::Server,
        (true, Profile::Release) => PageSource::Built,
    }
}

/// How the app ended, and what the dev loop does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    /// It asked with [`RELAUNCH`] to be started again at once.
    Relaunch,
    /// It closed, with exit code 0: the session ends.
    Closed,
    /// It failed or crashed, with this code, or none: the session goes on,
    /// and the next build that succeeds starts it again.
    Failed(Option<i32>),
}

impl Ended {
    /// Reads the app's exit `code`, `None` for an app ended with none.
    fn of(code: Option<i32>) -> Ended {
        match code {
            Some(RELAUNCH) => Ended::Relaunch,
            Some(0) => Ended::Closed,
            other => Ended::Failed(other),
        }
    }
}

/// What the dev loop finds of the app once a build ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    /// It runs the last build.
    Running,
    /// It ended while the build ran.
    Ended(Ended),
    /// None runs, since one crashed before the build began.
    Stopped,
}

/// What a build in the dev loop did to the app's binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Build {
    /// It failed: the last binary is the one there is.
    Failed,
    /// Cargo found the binary up to date and wrote nothing.
    Unchanged,
    /// It wrote a new binary.
    New,
}

/// What the dev loop does once a build ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// End the session: the app was closed.
    End,
    /// Start the app: the new build, or the last one when the build failed
    /// and the app asked to be started again.
    Start,
    /// Leave the app running the binary it runs.
    Keep,
    /// Run nothing until a build succeeds.
    Wait,
}

/// What the dev loop does once a `build` ends, the app as `seen`. A close
/// while the build ran ends the session, as it does between builds, and a
/// build that wrote no new binary leaves a running app as it is.
fn after_build(seen: Seen, build: Build) -> Next {
    match (seen, build) {
        (Seen::Ended(Ended::Closed), _) => Next::End,
        (Seen::Ended(Ended::Relaunch), _) | (Seen::Running, Build::New) => Next::Start,
        (Seen::Running, Build::Unchanged | Build::Failed) => Next::Keep,
        (Seen::Ended(Ended::Failed(_)) | Seen::Stopped, Build::New | Build::Unchanged) => {
            Next::Start
        }
        (Seen::Ended(Ended::Failed(_)) | Seen::Stopped, Build::Failed) => Next::Wait,
    }
}

/// An app's exit code, as the loop's lines name it.
fn exit_code(code: Option<i32>) -> String {
    code.map_or("no exit code".to_owned(), |c| format!("exit code {c}"))
}

/// How long the app has to quit once asked, before it is ended.
const QUIT: Duration = Duration::from_secs(5);

/// What the plugin runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The standalone app.
    Standalone,
    /// The standalone app's dev host.
    DevHost,
}

/// What `cargo hapto dev` reads from its command line.
#[derive(Clone, Debug, PartialEq, Eq, clap::Args)]
pub(crate) struct Line {
    /// The plugin crate, by its package name; else the one the folder is
    /// in, or the workspace's only one.
    #[arg(short, long, value_name = "CRATE")]
    package: Option<String>,
    /// Run it through the dev host: the VST3 exporter or the C interface,
    /// with a settings window.
    #[arg(long)]
    host: bool,
    /// What plays into the plugin's inputs; silence by default.
    #[arg(long, value_parser = ["sine", "noise", "silence"])]
    signal: Option<String>,
    /// The audio system that the app plays through, such as ALSA or PipeWire
    /// on Linux. The app checks the name, not this command. `pipewire` also
    /// builds the app with hapto-standalone's pipewire feature. Without this
    /// flag, the app plays through the system that its code names. If its
    /// code names none, the app plays through PipeWire if the plugin crate
    /// turns that feature on and PipeWire is running, and otherwise through
    /// the system's default.
    #[arg(long, value_name = "SYSTEM")]
    audio: Option<String>,
    /// The page's dev server's port, on 127.0.0.1.
    #[arg(long, default_value_t = DEV_PORT, value_parser = clap::value_parser!(u16).range(1..))]
    port: u16,
    /// Run with no page.
    #[arg(long)]
    no_page: bool,
    /// Build in release, the page built into the app, since a release build
    /// reads no dev server.
    #[arg(long)]
    release: bool,
}

impl From<Line> for Options {
    fn from(line: Line) -> Options {
        Options {
            package: line.package,
            mode: if line.host {
                Mode::DevHost
            } else {
                Mode::Standalone
            },
            signal: line.signal,
            audio: line.audio,
            port: line.port,
            page: !line.no_page,
            profile: if line.release {
                Profile::Release
            } else {
                Profile::Debug
            },
        }
    }
}

/// What `cargo hapto dev` was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    /// The plugin crate, by its package name; `None` finds it.
    pub(crate) package: Option<String>,
    /// What the plugin runs in.
    pub(crate) mode: Mode,
    /// The app's test signal, by name.
    pub(crate) signal: Option<String>,
    /// The app's audio system, by name.
    pub(crate) audio: Option<String>,
    /// The dev server's port.
    pub(crate) port: u16,
    /// Whether to serve the page from its dev server.
    pub(crate) page: bool,
    /// The build to run.
    pub(crate) profile: Profile,
}

/// The systems that the standalone app and its dev host run on. This command
/// links no Hapto crate, so it keeps a copy of `hapto-standalone`'s list, and
/// a test checks the copy.
const APP_SYSTEMS: &[&str] = &["windows", "linux", "macos"];

/// The audio systems whose clients `hapto-standalone` builds only with a
/// feature, each with that feature. This command links no Hapto crate, so it
/// keeps a copy of the names, and a test checks the copy.
const FEATURED_AUDIO: &[(&str, &str)] = &[("PipeWire", "hapto-standalone/pipewire")];

/// Returns an error if the standalone app and its dev host don't run on `os`
/// yet. [`run`] calls it first, so it fails before the page's packages are
/// installed and the plugin is built.
///
/// # Errors
///
/// Returns an error that names `os`.
fn check_system(os: &str) -> Result<()> {
    ensure!(
        APP_SYSTEMS.contains(&os),
        "dev doesn't run the plugin's standalone app or its dev host on {os} yet"
    );
    Ok(())
}

/// Runs `cargo hapto dev` with `options`, until the plugin's window closes.
///
/// # Errors
///
/// Returns the step that failed and why.
pub(crate) fn run(options: &Options) -> Result<()> {
    check_system(std::env::consts::OS)?;
    let (workspace, plugin) = Workspace::find(options.package.as_deref())?;
    // A crate with no standalone binary, or with a resource that is not
    // there, is told so before the page's packages and server, which take
    // time.
    let session = workspace
        .target
        .join("hapto")
        .join("dev")
        .join(&plugin.package);
    // Missing is the usual case, and a mark that stays only keeps the
    // keyboard closed.
    let _removed = std::fs::remove_file(session.join(KEYBOARD_CLOSED));
    let app = App::of(&plugin, options, &session)?;
    let resources = Resources::of(&plugin)?;
    let source = page_source(plugin.page().is_some(), options.page, options.profile);
    let server = match (source, plugin.page()) {
        (PageSource::Server, Some(page)) => Some(DevServer::start(&page, options.port)?),
        (PageSource::Built, Some(page)) => {
            page::prepare(&workspace, &plugin, &page)?;
            println!(
                "a release build embeds the page, built now: a change to the page shows \
                 once cargo hapto dev starts again"
            );
            None
        }
        _ => None,
    };
    if let Some(server) = &server {
        println!("the page is served from {}", server.url);
    }
    let url = server.as_ref().map(|s| s.url.as_str());
    in_app(
        &workspace, &plugin, options, &app, &resources, &session, url,
    )
}

/// The app's binary and how it is built and run, for a mode that runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct App {
    /// The binary's name.
    pub(crate) bin: String,
    /// The features `cargo build` takes for it.
    pub(crate) features: Vec<&'static str>,
    /// The arguments the binary takes.
    pub(crate) args: Vec<String>,
}

impl App {
    /// Returns how `plugin`'s app is built and run for `options`, with its
    /// dev session in `session`.
    ///
    /// # Errors
    ///
    /// Says how to give the crate a standalone binary, when it has none.
    pub(crate) fn of(plugin: &Plugin, options: &Options, session: &Path) -> Result<App> {
        let bin = plugin.standalone_bin()?.to_owned();
        let mut features = vec!["standalone"];
        let mut args = vec!["--dev".to_owned(), session.display().to_string()];
        // The dev host's feature turns the keyboard's on too.
        if options.mode == Mode::DevHost {
            features.push("hapto-standalone/dev-host");
            args.push("--host".to_owned());
        } else {
            features.push("hapto-standalone/keyboard");
        }
        if let Some(signal) = &options.signal {
            args.extend(["--signal".to_owned(), signal.clone()]);
        }
        if let Some(audio) = &options.audio {
            let featured = FEATURED_AUDIO
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(audio));
            features.extend(featured.map(|(_, feature)| *feature));
            args.extend(["--audio".to_owned(), audio.clone()]);
        }
        Ok(App {
            bin,
            features,
            args,
        })
    }
}

/// Decides what a failed build of the page's helper does. The app's build
/// stands without the helper, and the app's page then says that the helper
/// is missing. The dev host's bar and settings window can't open without
/// it, so the dev host's build fails.
///
/// # Errors
///
/// Returns `error` in `mode` [`Mode::DevHost`].
fn helper_failed(mode: Mode, error: anyhow::Error) -> Result<()> {
    let error = error.context("the page's helper");
    match mode {
        Mode::Standalone => {
            eprintln!("{error:#}");
            Ok(())
        }
        Mode::DevHost => {
            Err(error.context("dev --host needs the page's helper for its bar and settings window"))
        }
    }
}

fn in_app(
    workspace: &Workspace,
    plugin: &Plugin,
    options: &Options,
    app: &App,
    resources: &Resources,
    session: &Path,
    url: Option<&str>,
) -> Result<()> {
    let watch = Watch::new(&workspace.root, workspace.member_dirs());
    // Taken before the first build, which can take minutes, so a change
    // saved while it runs starts the next.
    let mut built = watch.fingerprint();
    let folder = session.join("app");
    let mut copies = Copies::new(folder.clone());
    // Beside the app, where `hapto_host::resources_folder` is for a program
    // outside a bundle. They are copied once, so a change to one, or to the
    // list, shows when this command starts again.
    resources.copy_to(&folder)?;
    let build_all = || -> Result<(PathBuf, Build)> {
        let built = build_app(workspace, plugin, app, options.profile)?;
        let kept = keep(&built.exe, &session.join("build"))?;
        if let Some(page) = plugin.page() {
            let writer =
                page_bindings::Writer::new(kept.clone(), &workspace.target, &plugin.package);
            // The app may still run without its page's bindings, which the
            // page's type check reports.
            if let Err(error) = writer.write(&page) {
                eprintln!("{error:#}");
            }
        }
        if let Some(webview) = &built.webview
            && let Err(error) =
                helper::build_beside(webview, &workspace.target, options.profile, &folder)
        {
            helper_failed(options.mode, error)?;
        }
        Ok((kept, built.build))
    };
    let (mut exe, _) = build_all()?;
    let mut launch = |exe: &Path| Running::start(&copies.next(exe)?, &app.args, url);
    // The app that runs; none after a crash, until a build succeeds.
    let mut running = Some(launch(&exe)?);
    loop {
        std::thread::sleep(POLL);
        let ended = match running.as_mut() {
            Some(app) => app.ended()?,
            None => None,
        };
        match ended {
            Some(Ended::Closed) => return Ok(()),
            Some(Ended::Relaunch) => {
                running = Some(launch(&exe)?);
                continue;
            }
            Some(Ended::Failed(code)) => {
                eprintln!(
                    "the app ended with {}; the next build that succeeds starts it again",
                    exit_code(code)
                );
                running = None;
            }
            None => {}
        }
        let now = watch.fingerprint();
        if now == built {
            continue;
        }
        built = now;
        let build = match build_all() {
            Ok((new, build)) => {
                exe = new;
                build
            }
            Err(error) => {
                eprintln!("{error:#}");
                Build::Failed
            }
        };
        // The app may have ended while it built, which can take minutes.
        let seen = match running.as_mut() {
            Some(app) => app.ended()?.map_or(Seen::Running, Seen::Ended),
            None => Seen::Stopped,
        };
        if let Seen::Ended(Ended::Failed(code)) = seen {
            eprintln!("the app ended with {} while it built", exit_code(code));
        }
        match after_build(seen, build) {
            Next::End => return Ok(()),
            Next::Start => {
                if let Some(mut app) = running.take() {
                    app.quit();
                }
                println!(
                    "{}",
                    match build {
                        Build::New => "rebuilt: starting the app with its saved block",
                        Build::Unchanged => "starting the app again with its saved block",
                        Build::Failed => "starting the app again with the last build, as it asked",
                    }
                );
                running = Some(launch(&exe)?);
            }
            Next::Keep if build == Build::Unchanged => {
                println!("the build is unchanged: the app plays on");
            }
            Next::Keep => eprintln!("the app runs the last build until the next change"),
            Next::Wait => {
                running = None;
                eprintln!("the next change builds again");
            }
        }
    }
}

/// What a build of the app wrote, as Cargo's messages say.
struct Built {
    /// The app's binary.
    exe: PathBuf,
    /// Whether the build wrote the binary afresh.
    build: Build,
    /// On Linux, the manifest of the `hapto-webview` that the app links,
    /// whose helper the app's page runs in.
    webview: Option<PathBuf>,
}

/// Builds the app's binary.
///
/// # Errors
///
/// Returns why the build failed, or that it wrote no such binary.
fn build_app(workspace: &Workspace, plugin: &Plugin, app: &App, profile: Profile) -> Result<Built> {
    let artifacts = tool::build(
        cargo_build(workspace, plugin, profile)
            .args(["--bin", &app.bin])
            .args(["--features", &app.features.join(",")]),
    )?;
    let (exe, fresh) = tool::executable(&artifacts, &app.bin)?;
    let build = if fresh { Build::Unchanged } else { Build::New };
    Ok(Built {
        exe,
        build,
        webview: helper::needed_by(Format::of_system(std::env::consts::OS), &artifacts)
            .map(Path::to_path_buf),
    })
}

/// Copies `exe`, a build of the app, into `folder` and returns the copy,
/// which the session starts the app from until the next build. Another
/// command's build, such as `cargo hapto build`'s with other features, may
/// replace the binary in the target folder meanwhile.
///
/// # Errors
///
/// Returns why the copy couldn't be made.
fn keep(exe: &Path, folder: &Path) -> Result<PathBuf> {
    let kept = folder.join(exe.file_name().unwrap_or_default());
    std::fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    std::fs::copy(exe, &kept)
        .with_context(|| format!("copying {} to {}", exe.display(), kept.display()))?;
    Ok(kept)
}

/// The command that runs the app at `exe` with `args`, its stdin piped,
/// reading its page from the dev server at `url`, or from none: a variable
/// the environment set is removed, so `--no-page` holds.
fn app_command(exe: &Path, args: &[String], url: Option<&str>) -> Command {
    let mut command = Command::new(exe);
    command.args(args).stdin(Stdio::piped());
    match url {
        Some(url) => command.env(PAGE_DEV_URL, url),
        None => command.env_remove(PAGE_DEV_URL),
    };
    command
}

/// Numbered copies of the built app, each run in place of the build itself:
/// on Windows a running executable cannot be replaced, so a rebuild while
/// the app runs would fail.
#[derive(Debug)]
pub(crate) struct Copies {
    dir: PathBuf,
    count: u32,
}

impl Copies {
    /// Copies builds into `dir`, one for each run, clearing what an earlier
    /// session left there: its copies, each a whole build, when Ctrl+C ended
    /// it before it could, and the plugin's resources beside them. A copy
    /// still running stays, and is passed over.
    pub(crate) fn new(dir: PathBuf) -> Copies {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
        }
        Copies { dir, count: 0 }
    }

    /// Copies `built`, the build's binary, under the next number no file
    /// has, and returns the copy.
    ///
    /// # Errors
    ///
    /// Returns why the copy could not be made.
    pub(crate) fn next(&mut self, built: &Path) -> Result<PathBuf> {
        let stem = built.file_stem().unwrap_or_default().to_string_lossy();
        let copy = loop {
            self.count += 1;
            let copy = self.dir.join(format!(
                "{stem}-{}{}",
                self.count,
                std::env::consts::EXE_SUFFIX
            ));
            if !copy.exists() {
                break copy;
            }
        };
        std::fs::create_dir_all(&self.dir).with_context(|| self.dir.display().to_string())?;
        std::fs::copy(built, &copy)
            .with_context(|| format!("copying {} to {}", built.display(), copy.display()))?;
        Ok(copy)
    }
}

/// The app, running from its copy, with its stdin held: closing it asks the
/// app to quit. The copy is deleted once the app has ended.
#[derive(Debug)]
struct Running {
    child: Child,
    stdin: Option<ChildStdin>,
    exe: PathBuf,
}

impl Running {
    fn start(exe: &Path, args: &[String], url: Option<&str>) -> Result<Running> {
        let mut child = app_command(exe, args, url)
            .spawn()
            .with_context(|| exe.display().to_string())?;
        let stdin = child.stdin.take();
        Ok(Running {
            child,
            stdin,
            exe: exe.to_path_buf(),
        })
    }

    /// Returns how the app ended, once it has; `None` while it runs.
    fn ended(&mut self) -> Result<Option<Ended>> {
        let status = self.child.try_wait().context("the app")?;
        Ok(status.map(|status| Ended::of(status.code())))
    }

    /// Asks the app to quit, keeping its saved block, and ends it if it has
    /// not within [`QUIT`].
    fn quit(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.flush();
        }
        let end = Instant::now() + QUIT;
        while Instant::now() < end {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.quit();
        let _ = std::fs::remove_file(&self.exe);
    }
}
