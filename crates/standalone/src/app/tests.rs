//! The app loads the session's saved block, keeps it while it runs, and keeps
//! a block the plugin refused as it was, rather than save the plugin's defaults
//! over it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use hapto_host::layout::{AnyLayout, Width};
use hapto_host::standalone::Standalone;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_params::{Declarer, Params};

use super::{App, load_saved};
use crate::device::AudioSystem;
use crate::session::Session;
use crate::signal::Signal;

#[derive(Clone)]
struct NoParams;

impl Params for NoParams {
    fn declare(_: &mut Declarer) -> Self {
        NoParams
    }
}

struct Through;

impl Processor for Through {
    type Layout = AnyLayout;

    fn process(&mut self, _block: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }
}

struct Quiet;

impl Plugin for Quiet {
    const INFO: PluginInfo = PluginInfo {
        name: "Quiet",
        vendor: "Test",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.test.quiet",
        vst3_class_id: [2; 16],
        au_codes: AuCodes {
            subtype: *b"quie",
            manufacturer: *b"Test",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = NoParams;
    type Processor = Through;

    fn new(_params: NoParams, _parts: Parts) -> Self {
        Quiet
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// A fresh folder of the test's own under the system's temporary folder,
/// holding `saved` as its saved block.
fn session_with(name: &str, saved: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("hapto-standalone-tests")
        .join(format!("app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("made");
    std::fs::write(dir.join("saved.json"), saved).expect("written");
    dir
}

#[test]
fn a_block_the_plugin_refuses_is_kept_as_it_was() {
    let dir = session_with("refused", b"not a block");
    let mut session = Session::in_dir(dir.clone()).expect("opened");
    let plugin = Standalone::<Quiet>::new();
    load_saved(&mut session, &plugin);
    // As the app keeps the block each second, and when it quits.
    session.keep(plugin.save()).expect("nothing to write");
    assert_eq!(
        std::fs::read(dir.join("saved.json")).expect("read"),
        b"not a block"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_block_the_plugin_takes_is_kept_as_it_changes() {
    let own = Standalone::<Quiet>::new().save();
    let dir = session_with("taken", &own);
    let mut session = Session::in_dir(dir.clone()).expect("opened");
    let plugin = Standalone::<Quiet>::new();
    load_saved(&mut session, &plugin);
    session.keep(b"{}".to_vec()).expect("written");
    assert_eq!(std::fs::read(dir.join("saved.json")).expect("read"), b"{}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_app_keeps_its_block_while_it_runs() {
    let dir = session_with("while-it-runs", b"{}");
    let mut app = App::<Quiet> {
        audio: None,
        system: AudioSystem::new(None, "Quiet", "dev.test.quiet").expect("an audio system"),
        midi: None,
        keys: None,
        #[cfg(hapto_keyboard)]
        keyboard: None,
        editor: None,
        window: None,
        failed: None,
        signal: Signal::Silence,
        failing: None,
        shows: showing(super::EditorShown::None),
        next_tick: Instant::now(),
        // Past the test's end, because a look opens the default output.
        next_look: Instant::now() + Duration::from_secs(3600),
        next_keep: Instant::now(),
        not_kept: None,
        session: Session::in_dir(dir.clone()).expect("opened"),
        plugin: Standalone::new(),
    };
    // Nothing closes the window, as when the system ends the app.
    let due = app.next_keep;
    app.periodic();
    let saved = std::fs::read(dir.join("saved.json")).expect("read");
    assert_eq!(saved, app.plugin.save());
    assert!(app.next_keep >= due + super::KEEP, "not at each tick");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_minimized_window_s_size_is_none_to_hand_an_editor() {
    use winit::dpi::PhysicalSize;
    assert!(
        super::minimized(PhysicalSize::new(0, 0)),
        "as winit gives it"
    );
    assert!(super::minimized(PhysicalSize::new(0, 480)));
    assert!(!super::minimized(PhysicalSize::new(800, 600)));
}

/// What the title shows with the editor `editor` and nothing else to say.
fn showing(editor: super::EditorShown) -> super::TitleShows {
    super::TitleShows {
        editor,
        audio_stopped: false,
        faults: 0,
    }
}

#[test]
fn the_window_s_title_says_what_it_shows_of_the_editor() {
    use super::{EditorShown, title};
    assert_eq!(title("Gain", showing(EditorShown::Open)), "Gain");
    assert_eq!(
        title("Gain", showing(EditorShown::None)),
        "Gain (no editor)"
    );
    assert_eq!(
        title("Gain", showing(EditorShown::Failed)),
        "Gain (its editor did not open)"
    );
}

#[test]
fn the_window_s_title_counts_the_faults_beside_what_else_it_says() {
    use super::{EditorShown, TitleShows, title};
    let one = TitleShows {
        faults: 1,
        ..showing(EditorShown::Open)
    };
    assert_eq!(title("Gain", one), "Gain (1 fault, see the terminal)");
    let all = TitleShows {
        editor: EditorShown::Failed,
        audio_stopped: true,
        faults: 3,
    };
    assert_eq!(
        title("Gain", all),
        "Gain (its editor did not open; audio stopped; 3 faults, see the terminal)"
    );
}

#[test]
fn the_window_s_title_says_the_audio_stopped_until_it_plays_again() {
    use super::{EditorShown, TitleShows, title};
    let stopped = TitleShows {
        audio_stopped: true,
        ..showing(EditorShown::Open)
    };
    assert_eq!(title("Gain", stopped), "Gain (audio stopped)");
    let again = TitleShows {
        audio_stopped: false,
        ..stopped
    };
    assert_eq!(title("Gain", again), "Gain", "cleared");
}

#[test]
fn an_effect_s_inputs_are_said_to_hear_silence_and_an_instrument_s_are_not() {
    use super::silence_note;
    use crate::signal::Signal;
    let note = silence_note("Gain", Width::STEREO, Signal::Silence).unwrap_or_default();
    assert!(note.contains("--signal sine"), "{note}");
    assert_eq!(silence_note("Gain", Width::STEREO, Signal::Sine), None);
    let instrument = Width::new(0, 2);
    assert_eq!(silence_note("Synth", instrument, Signal::Silence), None);
}

#[test]
fn a_refused_block_s_line_says_where_it_is_and_how_to_start_afresh() {
    let dir = session_with("where", b"not a block");
    let mut session = Session::in_dir(dir.clone()).expect("opened");
    let plugin = Standalone::<Quiet>::new();
    let line = load_saved(&mut session, &plugin).unwrap_or_default();
    let path = dir.join("saved.json").display().to_string();
    assert!(line.contains(&format!("delete {path}")), "{line}");
    assert!(line.contains("plugin's defaults"), "{line}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_block_the_plugin_takes_says_nothing() {
    let own = Standalone::<Quiet>::new().save();
    let dir = session_with("quiet", &own);
    let mut session = Session::in_dir(dir.clone()).expect("opened");
    let plugin = Standalone::<Quiet>::new();
    assert_eq!(load_saved(&mut session, &plugin), None);
    let _ = std::fs::remove_dir_all(dir);
}

/// A test process that a signal ended would fail this test, and every other.
#[cfg(unix)]
#[test]
#[allow(unsafe_code, reason = "the test raises signals at itself")]
fn a_signal_asks_the_app_to_quit_and_a_second_ctrl_c_ends_it() {
    use std::sync::atomic::Ordering;
    super::quit_at_signals();
    for signal in [libc::SIGINT, libc::SIGHUP, libc::SIGTERM] {
        super::SIGNALLED.store(false, Ordering::Relaxed);
        // SAFETY: the signal has a handler, or fails the test.
        assert_eq!(unsafe { libc::raise(signal) }, 0);
        assert!(super::SIGNALLED.load(Ordering::Relaxed), "signal {signal}");
        // SAFETY: no handler is given. The answer is the action before.
        let next = unsafe { libc::signal(signal, libc::SIG_DFL) };
        // A terminal that closes sends SIGHUP twice, so only that one stays.
        let ends = next == libc::SIG_DFL;
        assert_eq!(ends, signal != libc::SIGHUP, "signal {signal}");
    }
}
