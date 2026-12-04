//! The app runs on Linux as `cargo hapto dev` runs it: its window opens in
//! the X server, a test signal plays through the plugin to an audio device,
//! and once its stdin closes the app quits and keeps its saved block.
//!
//! The app's window needs the process's main thread, which libtest keeps for
//! itself, so this test has no harness. It starts its own binary again as the
//! app, in a home folder of its own whose `.asoundrc` makes ALSA's default
//! device the null device, because CI's runners have no sound card. It needs
//! an X server, as the VST3 view's tests do.

use std::process::ExitCode;

/// Set in the environment of this binary when it runs as the app.
const AS_APP: &str = "HAPTO_TEST_AS_APP";

fn main() -> ExitCode {
    if std::env::var_os(AS_APP).is_some() {
        return hapto_standalone::App::<plugin::FirstBlock>::new().run();
    }
    #[cfg(target_os = "linux")]
    on_linux::the_app_plays_and_keeps_its_block_once_stdin_closes();
    ExitCode::SUCCESS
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

#[cfg(target_os = "linux")]
mod on_linux {
    use std::ffi::OsString;
    use std::io::{BufRead as _, BufReader};
    use std::path::Path;
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::AS_APP;
    use super::plugin::PLAYED;

    /// ALSA's default device as the null device, which takes any format and
    /// discards it. The hint makes ALSA list the device, because cpal finds a
    /// device by its id in that list.
    const NULL_DEFAULT: &str = r#"pcm.!default {
    type null
    hint.description "Hapto's test output"
}
"#;

    /// How long the app has to play its first block, and then to quit.
    const PATIENCE: Duration = Duration::from_secs(30);

    pub(crate) fn the_app_plays_and_keeps_its_block_once_stdin_closes() {
        let home = std::env::temp_dir().join(format!("hapto-app-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("a home folder");
        std::fs::write(home.join(".asoundrc"), NULL_DEFAULT).expect("an .asoundrc");
        let session = home.join("session");
        let mut app = start(&home, &session);
        let stderr = app.stderr.take().expect("the app's stderr");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                eprintln!("app: {line}");
                let _ = send.send(line);
            }
        });
        let deadline = Instant::now() + PATIENCE;
        let played = std::iter::from_fn(|| {
            lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        })
        .any(|line| line == PLAYED);
        // Closing stdin makes the app save its block and quit, as under
        // `cargo hapto dev`.
        drop(app.stdin.take());
        let status = exited(&mut app);
        let kept = session.join("saved.json").is_file();
        let _ = std::fs::remove_dir_all(&home);
        assert!(
            played,
            "the app played no block, and its lines above say why"
        );
        assert!(
            status.is_some_and(|status| status.success()),
            "the app ended with {status:?}"
        );
        assert!(kept, "the app kept no saved block");
    }

    /// Starts this binary as the app, in the home folder `home`, with its dev
    /// session in `session` and a sine on its inputs.
    fn start(home: &Path, session: &Path) -> Child {
        let mut command = Command::new(std::env::current_exe().expect("this test's binary"));
        command
            .arg("--dev")
            .arg(session)
            .args(["--signal", "sine"])
            .env(AS_APP, "1")
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(file) = xauthority() {
            command.env("XAUTHORITY", file);
        }
        command.spawn().expect("the app starts")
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

    /// Returns how `app` exited, or `None` when it hadn't within `PATIENCE`
    /// and was ended.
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
}
