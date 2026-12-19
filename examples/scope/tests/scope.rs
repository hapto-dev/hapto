//! The scope driven directly, where only the plugin's own code reads its
//! trace, and through the VST3 exporter and the C interface, as a host drives
//! it, where its audio plays through unchanged.

use hapto_example_scope::{LENGTH, STEP, Scope, ScopeProcessor};
use hapto_host::layout::Width;
use hapto_host::vst3::{Refused, TestHost};
use hapto_host::{
    Audio, Block, Driver, EventList, Midi, MidiOut, Parts, Plugin, ProcessSetup, Processor,
};

/// The scope, made as an exporter makes it, and the driver that ticks its
/// parts as the exporter's engine would.
fn built() -> (Scope, Driver) {
    let ((), parts) = Parts::for_plugin::<Scope>().expect("valid declarations");
    let driver = Driver::of(&parts);
    (Scope::new((), parts), driver)
}

/// Plays `left` and `right` through `processor` as one block.
fn play(processor: &mut ScopeProcessor, left: &mut [f32], right: &mut [f32]) {
    let frames = left.len();
    let mut channels = [left, right];
    let mut out = EventList::with_capacity(0);
    let block = Block::new(
        Audio::new(&mut channels, frames),
        Midi::default(),
        MidiOut::new(&mut out),
    );
    processor.process(block);
}

#[test]
fn the_trace_holds_the_mean_of_the_last_samples_that_played() {
    let (mut scope, driver) = built();
    let mut processor = scope.activate(&ProcessSetup::new(48_000.0, 64, Width::STEREO));
    play(&mut processor, &mut [0.5; 64], &mut [0.25; 64]);
    driver.tick();
    scope.with_trace(|trace| {
        let (older, newest) = trace.samples().split_at(LENGTH - 64);
        assert!(older.iter().all(|&sample| sample == 0.0), "silence before");
        assert!(newest.iter().all(|&sample| sample == 0.375), "{newest:?}");
    });

    // A block longer than the trace leaves its last frames, a ramp here.
    let mut ramp: Vec<f32> = (0..LENGTH + 100).map(|frame| frame as f32).collect();
    let mut same = ramp.clone();
    play(&mut processor, &mut ramp, &mut same);
    driver.tick();
    scope.with_trace(|trace| {
        let samples = trace.samples();
        assert_eq!((samples[0], samples[LENGTH - 1]), (100.0, 8291.0));
    });

    // A sample that isn't finite is kept as 0, so the page gets a number.
    play(
        &mut processor,
        &mut [f32::NAN, 1.0],
        &mut [0.0, f32::INFINITY],
    );
    driver.tick();
    scope.with_trace(|trace| assert_eq!(trace.samples()[LENGTH - 2..], [0.0, 0.0]));

    // The trace rests at silence once the processor is gone.
    scope.deactivate(processor);
    driver.tick();
    scope.with_trace(|trace| assert!(trace.samples().iter().all(|&sample| sample == 0.0)));
}

#[test]
fn the_page_gets_the_sample_furthest_from_0_among_each_sixteen() {
    let (mut scope, driver) = built();
    let mut processor = scope.activate(&ProcessSetup::new(48_000.0, LENGTH, Width::STEREO));
    let mut left = vec![0.25_f32; LENGTH];
    left[STEP - 1] = -0.5;
    left[STEP] = 0.75;
    let mut right = left.clone();
    play(&mut processor, &mut left, &mut right);
    driver.tick();
    let sent = scope
        .with_trace(|trace| serde_json::to_value(trace))
        .expect("JSON");
    let points = sent.as_array().expect("an array");
    assert_eq!(points.len(), LENGTH / STEP);
    assert_eq!(points[..3], [-0.5, 0.75, 0.25]);
}

#[test]
fn audio_plays_through_the_vst3_exporter_unchanged() -> Result<(), Refused> {
    let mut host = TestHost::<Scope>::new();
    assert_eq!(host.parameter_count(), 0);
    host.setup(48_000.0, 64)?;
    host.activate()?;
    host.start()?;
    let (mut left, mut right) = ([0.5_f32; 64], [-0.25_f32; 64]);
    for _ in 0..200 {
        host.process_in_place(&mut [&mut left[..], &mut right[..]], 64, &[])?;
        host.tick();
    }
    assert_eq!((left, right), ([0.5; 64], [-0.25; 64]));
    Ok(())
}

#[test]
fn audio_plays_through_the_c_interface_unchanged() -> Result<(), hapto_host::cabi::Refused> {
    let host = hapto_host::cabi_test_host!(Scope);
    host.activate(48_000.0, 64, Width::STEREO)?;
    let (mut left, mut right) = ([0.5_f32; 64], [-0.25_f32; 64]);
    for _ in 0..200 {
        host.process_in_place(&mut [&mut left[..], &mut right[..]], 64);
        host.idle();
    }
    assert_eq!((left, right), ([0.5; 64], [-0.25; 64]));
    host.deactivate();
    Ok(())
}
