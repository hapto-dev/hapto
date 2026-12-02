//! The app finds PipeWire's socket as libpipewire does, reads the graph's
//! rate from PipeWire's settings, fills only the frames that PipeWire
//! requests, and handles each change of the stream's state. With PipeWire
//! running and an output, the ignored test starts and drops the app's node.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ::pipewire::stream::StreamState;
use cpal::ErrorKind;
use hapto_host::Event;
use hapto_host::layout::Width;
use hapto_host::standalone::StandaloneBlock;

use super::{CHANNELS, DEFAULT_RATE, Rates, connect, fill, frame_limit, on_state, sockets};
use crate::block::{Plan, Player, Render};
use crate::device::{Answer, DeviceError, Heard, Reader, answer};
use crate::settings::Blocks;
use crate::signal::Signal;

/// Returns the paths that `sockets` returns when the environment holds
/// `vars`.
fn sockets_with(vars: &[(&str, &str)]) -> Vec<PathBuf> {
    sockets(|name| {
        vars.iter()
            .find(|(var, _)| *var == name)
            .map(|(_, value)| OsString::from(value))
    })
}

/// Returns the paths of the socket `name` in `folders`.
fn in_folders(folders: &[&str], name: &str) -> Vec<PathBuf> {
    folders
        .iter()
        .map(|folder| PathBuf::from(folder).join(name))
        .collect()
}

#[test]
fn the_socket_is_looked_for_in_the_runtime_folder_and_then_in_the_system_s() {
    let xdg = ("XDG_RUNTIME_DIR", "/run/user/1000");
    let system = "/run/pipewire";
    assert_eq!(
        sockets_with(&[xdg]),
        in_folders(&["/run/user/1000", system], "pipewire-0")
    );
    assert_eq!(
        sockets_with(&[
            ("PIPEWIRE_REMOTE", "pipewire-1"),
            ("PIPEWIRE_RUNTIME_DIR", "/run/pw"),
            xdg
        ]),
        in_folders(&["/run/pw", system], "pipewire-1"),
        "PipeWire's own runtime folder comes before XDG's"
    );
    assert_eq!(
        sockets_with(&[("USERPROFILE", "/home/me")]),
        in_folders(&["/home/me", system], "pipewire-0"),
        "the user's folder comes last of the three"
    );
    assert_eq!(
        sockets_with(&[]),
        in_folders(&[system], "pipewire-0"),
        "no runtime folder"
    );
}

#[test]
fn an_absolute_remote_is_the_socket_and_an_empty_variable_is_unset() {
    assert_eq!(
        sockets_with(&[("PIPEWIRE_REMOTE", "/tmp/pw.sock")]),
        [PathBuf::from("/tmp/pw.sock")]
    );
    assert_eq!(
        sockets_with(&[
            ("PIPEWIRE_REMOTE", ""),
            ("PIPEWIRE_RUNTIME_DIR", ""),
            ("XDG_RUNTIME_DIR", "/run/user/1000")
        ]),
        in_folders(&["/run/user/1000", "/run/pipewire"], "pipewire-0")
    );
}

#[test]
fn a_forced_rate_comes_before_the_graph_s_own_and_the_default_comes_last() {
    let rates = Rates::default();
    assert_eq!(rates.graph_rate(), DEFAULT_RATE, "no settings");
    let rates = rates.with(Some("clock.rate"), Some("44100"));
    assert_eq!(rates.graph_rate(), 44_100);
    let forced = rates.with(Some("clock.force-rate"), Some("96000"));
    assert_eq!(forced.graph_rate(), 96_000);
}

#[test]
fn a_value_that_isn_t_a_rate_clears_it_and_other_keys_are_ignored() {
    let forced = Rates::default()
        .with(Some("clock.rate"), Some("44100"))
        .with(Some("clock.force-rate"), Some("96000"));
    let zero = forced.with(Some("clock.force-rate"), Some("0"));
    assert_eq!(zero.graph_rate(), 44_100, "a forced rate of 0 forces none");
    let word = forced.with(Some("clock.force-rate"), Some("none"));
    assert_eq!(word.graph_rate(), 44_100, "a word isn't a rate");
    let other = forced.with(Some("clock.quantum"), Some("256"));
    assert_eq!(other, forced, "not a rate setting");
}

/// Writes 0.5 to every output, and counts the blocks it renders.
#[derive(Default)]
struct Constant(Arc<AtomicUsize>);

impl Render for Constant {
    fn render(&mut self, block: StandaloneBlock<'_, '_>, _sent: &mut dyn FnMut(&[Event])) {
        for output in block.outputs.iter_mut() {
            output.fill(0.5);
        }
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

fn player(render: Constant) -> Player<Constant> {
    let plan = Plan::new(Blocks::Device, Signal::Silence);
    let channels = usize::from(CHANNELS);
    Player::new(render, Width::STEREO, channels, 48_000.0, 64, plan)
}

/// Returns how many frames `fill` played into a buffer of `frames` frames
/// with a limit of `limit` frames, and how many samples it wrote.
fn filled(frames: usize, limit: usize) -> (usize, usize) {
    let mut samples = vec![9.0_f32; frames * usize::from(CHANNELS)];
    let mut player = player(Constant::default());
    let played = fill(
        &mut |block: &mut [f32]| player.play(block),
        bytemuck::cast_slice_mut(&mut samples),
        limit,
    );
    let written = samples.iter().filter(|sample| **sample == 0.5).count();
    (played, written)
}

#[test]
fn only_the_frames_that_pipewire_requests_are_played() {
    assert_eq!(filled(256, 128), (128, 256), "the frames requested");
    assert_eq!(filled(256, 1_000), (256, 512), "no more than the buffer");
    assert_eq!(frame_limit(128), 128);
    assert_eq!(frame_limit(0), usize::MAX, "0 is no request");
}

#[test]
fn a_buffer_that_isn_t_aligned_for_floats_gets_nothing() {
    let mut samples = vec![9.0_f32; 2 * usize::from(CHANNELS) + 1];
    let bytes: &mut [u8] = bytemuck::cast_slice_mut(&mut samples);
    // Four floats' worth of bytes, one byte past an aligned start.
    let misaligned = bytes.get_mut(1..17).expect("within the buffer");
    let mut player = player(Constant::default());
    let played = fill(
        &mut |block: &mut [f32]| player.play(block),
        misaligned,
        usize::MAX,
    );
    assert_eq!(played, 0);
}

/// What the start received, as `Ok` or the error's text, if it received
/// anything, and the error that was reported after the start.
type After = (Option<Result<(), String>>, Option<DeviceError>);

/// Returns what the start received and what was reported after the stream
/// changes to each of `states` in turn.
fn after(states: impl IntoIterator<Item = StreamState>) -> After {
    let (started, connected) = mpsc::channel();
    let (mut starting, heard) = (Some(started), Arc::new(Heard::default()));
    for state in states {
        on_state(state, &mut starting, &heard);
    }
    let start = connected
        .try_recv()
        .ok()
        .map(|result| result.map_err(|error| format!("{error:#}")));
    (start, Reader::new(heard).newest())
}

#[test]
fn the_node_starts_once_it_is_paused_or_streaming_or_fails_to() {
    assert_eq!(after([StreamState::Connecting]), (None, None), "waits");
    for connected in [StreamState::Paused, StreamState::Streaming] {
        let start = after([StreamState::Connecting, connected]);
        assert_eq!(start, (Some(Ok(())), None));
    }
    let refused = after([StreamState::Error("no memory".to_owned())]);
    assert_eq!(refused, (Some(Err("PipeWire: no memory".to_owned())), None));
    let gone = after([StreamState::Connecting, StreamState::Unconnected]);
    let disconnected = "PipeWire disconnected the app's node".to_owned();
    assert_eq!(gone, (Some(Err(disconnected)), None));
}

#[test]
fn after_the_start_an_error_plays_on_and_a_disconnect_reopens() {
    let error = StreamState::Error("no target node available".to_owned());
    let (start, Some(reported)) = after([StreamState::Connecting, StreamState::Paused, error])
    else {
        panic!("the error is reported");
    };
    assert_eq!(start, Some(Ok(())));
    let plays_on = DeviceError {
        kind: ErrorKind::DeviceChanged,
        text: "PipeWire: no target node available".to_owned(),
    };
    assert_eq!(reported, plays_on);
    assert_eq!(answer(reported.kind), Answer::PlaysOn);
    let states = [
        StreamState::Connecting,
        StreamState::Paused,
        StreamState::Unconnected,
    ];
    let (start, Some(reported)) = after(states) else {
        panic!("the disconnect is reported");
    };
    assert_eq!(start, Some(Ok(())));
    let reopens = DeviceError {
        kind: ErrorKind::StreamInvalidated,
        text: "PipeWire disconnected the app's node".to_owned(),
    };
    assert_eq!(reported, reopens);
    assert_eq!(answer(reported.kind), Answer::Reopen);
}

/// The linux lane runs this test against a PipeWire of its own, through
/// `scripts/run-audio-server-tests.sh`.
#[test]
#[ignore = "needs PipeWire running with an output"]
fn the_app_s_node_plays_and_stops_again_and_again() {
    let system = connect("Hapto Test", "dev.hapto.test.node").expect("PipeWire is running");
    assert!(system.has_output(), "PipeWire's graph has an audio output");
    for round in 1..=3 {
        let node = system.open_default_output().expect("the node opens");
        let blocks = Arc::new(AtomicUsize::new(0));
        let mut player = player(Constant(Arc::clone(&blocks)));
        let play = Box::new(move |block: &mut [f32]| player.play(block));
        let stream = node
            .start(node.sample_rate(), play, Arc::default())
            .expect("the node starts");
        let deadline = Instant::now() + Duration::from_secs(5);
        while blocks.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(stream);
        let played = blocks.load(Ordering::Relaxed);
        assert!(played > 0, "round {round}: no block played");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(
            blocks.load(Ordering::Relaxed),
            played,
            "round {round}: a block played after the stream dropped"
        );
    }
}
