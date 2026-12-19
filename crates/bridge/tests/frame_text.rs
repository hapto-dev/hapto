//! The text that the page receives for a large bound value, a frame of about
//! 61 KB of meters and spectrum bands. A test run by hand prints the frame's
//! size and the time that a tick takes to send it.

use std::hint::black_box;
use std::time::{Duration, Instant};

use hapto_bridge::{BoundValues, Dispatcher, PROTOCOL_VERSION};
use hapto_params::{ParamSet, Value};
use serde::{Deserialize, Serialize};

/// One frame of a view of meters and a spectrum, as the page gets it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Frame {
    meters: Vec<Meter>,
    /// Each spectrum band's frequency and its level in dB.
    bands: Vec<(f32, f32)>,
    master_db: Vec<f32>,
    focus: Option<u8>,
}

/// One channel's meter.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meter {
    channel: u8,
    level_db: f32,
    peak_db: f32,
    rms_db: f32,
    /// Its loudness in LUFS.
    lufs: f32,
    /// Its last 16 levels, the newest last.
    levels_db: Vec<f32>,
    /// Its last 16 peaks.
    peaks_db: Vec<f32>,
    /// Its last 16 RMS levels.
    rms_history_db: Vec<f32>,
    gain_db: f32,
    pan: f32,
    width: f32,
    held_db: Option<f32>,
    clipped: bool,
    muted: bool,
    solo: bool,
}

/// A frame of 88 meters and 1,024 bands, whose numbers an `f32` holds only
/// approximately.
fn full() -> Frame {
    let meters = (0..88_u8)
        .map(|channel| Meter {
            channel,
            level_db: -12.3,
            peak_db: -6.2,
            rms_db: -18.7,
            lufs: -14.2,
            levels_db: vec![-23.4; 16],
            peaks_db: vec![-45.6; 16],
            rms_history_db: vec![-81.3; 16],
            gain_db: -60.1,
            pan: 0.33,
            width: 0.61,
            held_db: Some(-70.2),
            clipped: false,
            muted: false,
            solo: false,
        })
        .collect();
    let bands = (0..1024_u16)
        .map(|i| (27.5 + f32::from(i) * 7.3, -39.1))
        .collect();
    Frame {
        meters,
        bands,
        master_db: vec![-6.0; 2],
        focus: Some(60),
    }
}

/// A plugin's frame bound under the key `view`, and the dispatcher of a page
/// that listens to it, its snapshot taken.
fn listening() -> (Value<Frame>, Dispatcher<Vec<String>>) {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let view = Value::new(full(), &set);
    let values = BoundValues::new().value("view", &view);
    let ui = set.take_ui().expect("the first UI handle");
    let mut native = Dispatcher::new(ui, values, Vec::new());
    native.receive(&format!(
        r#"{{"type":"ready","protocol":{PROTOCOL_VERSION}}}"#
    ));
    native.outbox_mut().clear();
    (view, native)
}

#[test]
fn a_frame_reaches_the_page_as_the_text_that_serde_writes_for_its_type() {
    let (view, mut native) = listening();
    let frame = full();
    view.set(frame.clone());
    native.tick();
    let text = serde_json::to_string(&frame).expect("JSON");
    // Every `f32` as its own shortest text, and each struct's fields in the
    // order that it declares them.
    assert!(text.contains(r#"{"channel":0,"level_db":-12.3,"peak_db":-6.2,"#));
    assert_eq!(
        *native.outbox_mut(),
        [format!(
            r#"{{"type":"value","state":{{"key":"view","value":{text}}}}}"#
        )]
    );
}

/// Returns the median time of `rounds` runs of `step`, and the bytes that the
/// last run returned. It first runs `step` `rounds` times to warm the heap
/// up, because the first few hundred runs of a path in a process are slower.
fn median(rounds: usize, mut step: impl FnMut() -> (Duration, usize)) -> (Duration, usize) {
    for _ in 0..rounds {
        step();
    }
    let mut bytes = 0;
    let mut times: Vec<Duration> = (0..rounds)
        .map(|_| {
            let (time, made) = step();
            bytes = made;
            time
        })
        .collect();
    times.sort_unstable();
    (times[rounds / 2], bytes)
}

/// Returns how long `make` took, and the length of the text that it made.
fn timed(make: impl FnOnce() -> String) -> (Duration, usize) {
    let start = Instant::now();
    let text = black_box(make());
    (start.elapsed(), text.len())
}

#[test]
#[ignore = "prints a frame's size and time, run by hand in a release build"]
fn a_frames_size_and_the_time_to_send_it() {
    const ROUNDS: usize = 500;
    let (view, mut native) = listening();
    let frame = full();
    let (tick, sent) = median(ROUNDS, || {
        view.set(frame.clone());
        let start = Instant::now();
        native.tick();
        let time = start.elapsed();
        let sent = native.outbox_mut().drain(..).map(|text| text.len()).sum();
        (time, sent)
    });
    let (tree, tree_bytes) = median(ROUNDS, || {
        timed(|| {
            let tree = serde_json::to_value(black_box(&frame)).expect("JSON");
            serde_json::to_string(&tree).expect("JSON")
        })
    });
    let (once, once_bytes) = median(ROUNDS, || {
        timed(|| serde_json::to_string(black_box(&frame)).expect("JSON"))
    });
    println!("88 meters and 1,024 bands, the median of {ROUNDS} rounds:");
    println!("  a tick that sends the frame       {tick:>10.1?} {sent:>8} bytes");
    println!("  the value through a tree          {tree:>10.1?} {tree_bytes:>8} bytes");
    println!("  the value written once as text    {once:>10.1?} {once_bytes:>8} bytes");
}
