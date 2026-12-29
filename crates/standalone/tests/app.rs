//! The app runs as `cargo hapto dev` runs it: its window opens, a test signal
//! plays through the plugin to an audio device, and once its stdin closes the
//! app quits and keeps its saved block. With the dev host's feature on, the
//! dev host does the same, with its bar and settings window open. On Linux
//! the windows open in the X server, and the dev host's pages open in the
//! page's helper. On macOS the app and the dev host also keep their block
//! when the app menu's Quit ends them.
//!
//! The app's window needs the process's main thread, which libtest keeps for
//! itself, so this test has no harness. It starts its own binary again as the
//! app, in a home folder of its own.
//!
//! On Linux the home folder's `.asoundrc` makes ALSA's default device the null
//! device, because CI's runners have no sound card. The app plays through
//! ALSA, or through the audio system that `HAPTO_TEST_AUDIO` names, as
//! `scripts/run-audio-server-tests.sh` names PipeWire. The test needs an X
//! server, as the VST3 view's tests do. The dev host also needs the page's
//! helper, which a build with `hapto-webview`'s `helper` feature puts in the
//! target folder.
//!
//! On macOS the app plays to the system's default output, so the test needs
//! one, and a desktop session, as the page's tests do.
//!
//! On every system the app also writes the page's bindings when its command
//! line is `--page-bindings <folder>`, with no window and no device. On Windows
//! that run also ends while a driver's cleanup at exit waits for good, and
//! while a thread writes to a stdout that nobody reads. An unknown argument
//! gives the exit code of a failure.

use std::process::ExitCode;
#[cfg(hapto_app)]
use std::process::{Child, ExitStatus};
#[cfg(hapto_app)]
use std::time::{Duration, Instant};

/// Set in the environment of this binary when it runs as the app.
const AS_APP: &str = "HAPTO_TEST_AS_APP";

/// How long the app has to play its first block, and then to quit.
#[cfg(hapto_app)]
const PATIENCE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    if std::env::var_os(AS_APP).is_some() {
        #[cfg(all(target_os = "linux", hapto_dev_host))]
        if let Some(helper) = std::env::var_os(on_linux::HELPER_PATH) {
            hapto_webview::set_helper(helper.into());
        }
        #[cfg(windows)]
        {
            on_windows::wait_for_good_at_exit();
            on_windows::fill_stdout();
        }
        return hapto_standalone::App::<plugin::FirstBlock>::new().run();
    }
    #[cfg(hapto_app)]
    {
        writes_the_page_bindings_and_exits();
        fails_on_an_unknown_argument();
    }
    #[cfg(target_os = "linux")]
    for &run in runs::RUNS {
        on_linux::plays_and_keeps_its_block_once_stdin_closes(run);
    }
    #[cfg(target_os = "macos")]
    for &run in runs::RUNS {
        for quit in [on_macos::Quit::StdinCloses, on_macos::Quit::AppMenu] {
            on_macos::plays_and_keeps_its_block(run, quit);
        }
    }
    ExitCode::SUCCESS
}

/// With `--page-bindings <folder>` the app writes the page's bindings into the
/// folder and exits at once, as `cargo hapto` runs it. It opens no window and
/// no device, so this runs on every system that the app runs on.
#[cfg(hapto_app)]
fn writes_the_page_bindings_and_exits() {
    let dir = std::env::temp_dir()
        .join("hapto-standalone-tests")
        .join(format!("app-page-bindings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = std::process::Command::new(std::env::current_exe().expect("this test's binary"))
        .env(AS_APP, "1")
        .arg("--page-bindings")
        .arg(&dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the app started");
    let status = exited(&mut app);
    let bindings = std::fs::read_to_string(dir.join("hapto.ts"));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        status.is_some_and(|status| status.success()),
        "the app ended with {status:?}"
    );
    let bindings = bindings.expect("the app wrote the bindings");
    for part in [
        "export const PARAMS = {",
        "export interface Commands {",
        "export interface Values {",
    ] {
        assert!(bindings.contains(part), "{part:?} in {bindings}");
    }
}

/// An argument that the app doesn't know ends it with the code of a failure.
#[cfg(hapto_app)]
fn fails_on_an_unknown_argument() {
    let mut app = std::process::Command::new(std::env::current_exe().expect("this test's binary"))
        .env(AS_APP, "1")
        .arg("--no-such-argument")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the app started");
    let status = exited(&mut app);
    assert_eq!(status.and_then(|status| status.code()), Some(1));
}

/// Returns how `app` exited, or `None` when it hadn't within [`PATIENCE`] and
/// was ended.
#[cfg(hapto_app)]
fn exited(app: &mut Child) -> Option<ExitStatus> {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        if let Some(status) = app.try_wait().expect("the app's status") {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = app.kill();
    let _ = app.wait();
    None
}

/// A plugin that reports when its first block plays.
mod plugin {
    use std::sync::Once;

    use hapto_host::layout::Stereo;
    use hapto_host::{
        AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    };

    /// The line that the plugin writes to stderr when its first block plays.
    pub(crate) const PLAYED: &str = "First Block: a block played";

    pub(crate) struct ReportsFirstBlock;

    impl Processor for ReportsFirstBlock {
        type Layout = Stereo;

        fn process(&mut self, _: Block<'_, Stereo>) -> Status {
            static FIRST: Once = Once::new();
            FIRST.call_once(|| eprintln!("{PLAYED}"));
            Status::Continue
        }
    }

    /// An effect that takes MIDI, so the app reads the computer's inputs.
    pub(crate) struct FirstBlock;

    impl Plugin for FirstBlock {
        const INFO: PluginInfo = PluginInfo {
            name: "First Block",
            vendor: "Hapto",
            url: "",
            email: "",
            description: "",
            version: "0.1.0",
            id: "dev.hapto.test.first-block",
            vst3_class_id: [0; 16],
            au_codes: AuCodes {
                subtype: *b"frst",
                manufacturer: *b"Hapt",
            },
            category: Category::Effect,
            features: &[],
            layouts: &[],
            midi_input: true,
            midi_output: false,
            midi_groups: 1,
            note_controllers: &[],
            registered_controllers: &[],
        };
        type Params = ();
        type Processor = ReportsFirstBlock;

        fn new((): (), _: Parts) -> Self {
            FirstBlock
        }

        fn activate(&mut self, _: &ProcessSetup) -> ReportsFirstBlock {
            ReportsFirstBlock
        }
    }
}

/// Helpers that start the app, watch one run of it and check what it did.
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod runs {
    use std::io::{BufRead as _, BufReader};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::time::Instant;

    use super::plugin::PLAYED;
    use super::{AS_APP, PATIENCE, exited};

    /// How the test runs the app.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Run {
        /// The app alone.
        App,
        /// The app's dev host, in VST3. The plugin has no editor, so the
        /// settings window opens with the bar. A clean exit also means that
        /// both pages opened, because the dev host opens its windows before it
        /// handles a quit, and ends with an error if either doesn't open.
        #[cfg(hapto_dev_host)]
        DevHost,
    }

    /// Every way that this build runs the app.
    pub(crate) const RUNS: &[Run] = &[
        Run::App,
        #[cfg(hapto_dev_host)]
        Run::DevHost,
    ];

    /// A home folder of the run's own, made empty, and removed when it drops,
    /// even when a check fails.
    pub(crate) struct Home(PathBuf);

    impl Home {
        /// Makes an empty home folder for the run that `label` names.
        pub(crate) fn new(label: &str) -> Home {
            let path =
                std::env::temp_dir().join(format!("hapto-app-test-{}-{label}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("a home folder");
            Home(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Returns the command that starts this binary as the app, run as `run`
    /// says, in `home`, with a sine on its inputs and its stdin and stderr
    /// piped. Each system adds its own arguments.
    pub(crate) fn command(run: Run, home: &Home) -> Command {
        let mut command = Command::new(std::env::current_exe().expect("this test's binary"));
        command
            .args(["--signal", "sine"])
            .env(AS_APP, "1")
            .env("HOME", home.path())
            .stdin(Stdio::piped())
            .stderr(Stdio::piped());
        match run {
            Run::App => {}
            #[cfg(hapto_dev_host)]
            Run::DevHost => {
                command.arg("--host");
            }
        }
        command
    }

    /// Closes `app`'s stdin, which makes an app under `--dev` keep its block
    /// and quit, as under `cargo hapto dev`.
    pub(crate) fn close_stdin(app: &mut Child) {
        drop(app.stdin.take());
    }

    /// What the test saw of a run.
    pub(crate) struct Seen {
        played: bool,
        status: Option<ExitStatus>,
        kept: bool,
    }

    /// Waits for `app` to play its first block, then calls `quit` to end it
    /// and waits for it to exit. `saved` is the file that the app keeps its
    /// saved block in.
    pub(crate) fn watch(mut app: Child, quit: impl FnOnce(&mut Child), saved: &Path) -> Seen {
        let played = first_block_played(&mut app);
        quit(&mut app);
        let status = exited(&mut app);
        Seen {
            played,
            status,
            kept: saved.is_file(),
        }
    }

    impl Seen {
        /// Checks that the run played a block, exited successfully and kept
        /// its saved block. `label` names the run in the messages.
        pub(crate) fn check(&self, label: &str) {
            assert!(
                self.played,
                "{label}: the app played no block, and its lines above say why"
            );
            assert!(
                self.status.is_some_and(|status| status.success()),
                "{label}: the app ended with {:?}",
                self.status
            );
            assert!(self.kept, "{label}: the app kept no saved block");
        }
    }

    /// Echoes `app`'s stderr, and returns whether the app said within
    /// [`PATIENCE`] that its first block played.
    fn first_block_played(app: &mut Child) -> bool {
        let stderr = app.stderr.take().expect("the app's stderr");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("app: {line}");
                let _ = send.send(line);
            }
        });
        let deadline = Instant::now() + PATIENCE;
        std::iter::from_fn(|| {
            lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        })
        .any(|line| line == PLAYED)
    }
}

#[cfg(windows)]
mod on_windows {
    use std::ffi::c_int;
    use std::time::Duration;

    // SAFETY: C declares `int atexit(void (*)(void))`, and any function without
    // arguments may be given to it.
    #[allow(unsafe_code, reason = "the test calls the C runtime's `atexit`")]
    unsafe extern "C" {
        /// Has the C runtime call `function` as the process exits, which a
        /// return from `main` leads to.
        safe fn atexit(function: extern "C" fn()) -> c_int;
    }

    /// Has this process wait for good when it exits, in place of the cleanup
    /// of WinMM's driver, which does so when a MIDI device leaves as the app
    /// quits.
    pub(crate) fn wait_for_good_at_exit() {
        extern "C" fn wait() {
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        assert_eq!(atexit(wait), 0, "the C runtime took the function");
    }

    /// Has a thread write lines for as long as the process runs, as a plugin
    /// that prints its meter does. Once the pipe that stdout goes to is full,
    /// the thread keeps stdout for good.
    pub(crate) fn fill_stdout() {
        std::thread::spawn(|| {
            loop {
                println!("a line that nobody reads");
            }
        });
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(target_os = "linux")]
mod on_linux {
    use std::ffi::OsString;
    use std::path::Path;
    use std::process::Child;

    use super::runs::{self, Home, Run};

    /// ALSA's default device as the null device, which takes any format and
    /// discards it. The hint makes ALSA list the device, because cpal finds a
    /// device by its id in that list.
    const NULL_DEFAULT: &str = r#"pcm.!default {
    type null
    hint.description "Hapto's test output"
}
"#;

    /// Names the audio system that the app plays through, when it is set.
    const AUDIO: &str = "HAPTO_TEST_AUDIO";

    /// Set to the page's helper when this binary runs as the dev host,
    /// because the helper isn't beside the binary, where the dev host would
    /// look for it.
    #[cfg(hapto_dev_host)]
    pub(crate) const HELPER_PATH: &str = "HAPTO_TEST_HELPER";

    pub(crate) fn plays_and_keeps_its_block_once_stdin_closes(run: Run) {
        let label = format!("{run:?}");
        let home = Home::new(&label);
        std::fs::write(home.path().join(".asoundrc"), NULL_DEFAULT).expect("an .asoundrc");
        let session = home.path().join("session");
        let app = start(run, &home, &session);
        runs::watch(app, runs::close_stdin, &session.join("saved.json")).check(&label);
    }

    /// Starts this binary as the app, run as `run` says, in `home`, with its
    /// dev session in `session`.
    fn start(run: Run, home: &Home, session: &Path) -> Child {
        // ALSA's default device here is the null device. The test names an
        // audio system because an app built with the pipewire feature would
        // otherwise play through PipeWire whenever PipeWire is running.
        let audio = std::env::var(AUDIO).unwrap_or_else(|_| "alsa".to_owned());
        let mut command = runs::command(run, home);
        command.arg("--dev").arg(session).args(["--audio", &audio]);
        #[cfg(hapto_dev_host)]
        if let Run::DevHost = run {
            command.env(HELPER_PATH, helper());
        }
        if let Some(file) = xauthority() {
            command.env("XAUTHORITY", file);
        }
        command.spawn().expect("the app starts")
    }

    /// Returns the page's helper, which the build puts in the target folder.
    /// How deep the target folder holds this test's binary depends on Cargo's
    /// version, so this looks in every folder above the binary.
    #[cfg(hapto_dev_host)]
    fn helper() -> std::path::PathBuf {
        let binary = std::env::current_exe().expect("this test's binary");
        binary
            .ancestors()
            .skip(1)
            .map(|folder| folder.join(hapto_webview::HELPER))
            .find(|helper| helper.is_file())
            .unwrap_or_else(|| {
                panic!(
                    "the dev host needs the page's helper in the target folder, \
                     above {}, and a build with hapto-webview's helper feature \
                     puts it there",
                    binary.display()
                )
            })
    }

    /// Returns the X server's authority file as the test found it. The app's
    /// home folder is the test's own, so the file that Xlib looks for there
    /// is not the user's.
    fn xauthority() -> Option<OsString> {
        std::env::var_os("XAUTHORITY").or_else(|| {
            let home = std::env::var_os("HOME")?;
            Some(Path::new(&home).join(".Xauthority").into_os_string())
        })
    }
}

#[cfg(target_os = "macos")]
mod on_macos {
    use std::process::Child;

    use hapto_host::Plugin as _;
    use hapto_testkit::sync::wait_until;
    use objc2_app_kit::NSRunningApplication;

    use super::plugin::FirstBlock;
    use super::runs::{self, Home, Run};

    /// How the test ends the app.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Quit {
        /// Closing the app's stdin, as `cargo hapto dev` does. The app keeps
        /// its block in the session that `--dev` names.
        StdinCloses,
        /// The quit Apple event, which AppKit handles by calling `terminate:`,
        /// as the app menu's Quit does, and then by ending the process. The
        /// app runs without `--dev`, so it keeps its block in the plugin's
        /// data folder, and only as it quits.
        AppMenu,
    }

    pub(crate) fn plays_and_keeps_its_block(run: Run, quit: Quit) {
        let label = format!("{run:?}-{quit:?}");
        let home = Home::new(&label);
        let mut command = runs::command(run, &home);
        let session = match quit {
            Quit::StdinCloses => {
                let session = home.path().join("session");
                command.arg("--dev").arg(&session);
                session
            }
            Quit::AppMenu => {
                let data = home.path().join("Library").join("Application Support");
                hapto_host::plugin_folder(&data, FirstBlock::INFO.id).join("Standalone")
            }
        };
        let app = command.spawn().expect("the app starts");
        let end: fn(&mut Child) = match quit {
            Quit::StdinCloses => runs::close_stdin,
            Quit::AppMenu => send_quit_event,
        };
        runs::watch(app, end, &session.join("saved.json")).check(&label);
    }

    /// Sends `app` the quit Apple event through
    /// `NSRunningApplication::terminate`. AppKit lists the app only once its
    /// application object exists, which may be after the first block plays,
    /// because the app starts its audio before its event loop, so this waits
    /// for that.
    fn send_quit_event(app: &mut Child) {
        let pid = i32::try_from(app.id()).expect("a process id");
        wait_until("AppKit to list the app and take the quit event", || {
            NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                .is_some_and(|app| app.terminate())
        });
    }
}
