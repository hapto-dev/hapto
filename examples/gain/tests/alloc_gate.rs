//! The example gain's audio thread never allocates, from the first block
//! after activation on: driven directly, as learn captures a controller and the
//! learned controller then drives the gain, and through the VST3 exporter
//! with every parameter moving.

hapto_testkit::install_alloc_gate!();

use std::sync::Arc;

use hapto_example_gain::Gain;
use hapto_host::layout::Width;
use hapto_host::midi::MidiList;
use hapto_host::vst3::TestHost;
use hapto_host::{
    Audio, Block, Driver, EventList, MidiOut, Parts, Plugin, ProcessSetup, Processor,
};
use hapto_learn::Takes;
use hapto_params::host_id;
use hapto_testkit::alloc::assert_no_allocations;
use hapto_ump::{Midi1Message, Midi1Voice, Upgrade};

const GAIN: &str = "gain";
const MODE: &str = "mode";
const BYPASS: &str = "bypass";

/// Makes `events` hold one control change, at the block's first frame.
fn control_change(events: &mut EventList, controller: u8, value: u8) {
    events.clear();
    let message = Midi1Message::ControlChange { controller, value };
    let sent = Midi1Voice {
        group: 0,
        channel: 0,
        message,
    }
    .event(0);
    Upgrade::new().block(&[sent], events);
}

#[test]
fn learning_and_a_learned_controller_never_allocate() {
    let (params, parts) = Parts::for_plugin::<Gain>().expect("valid declarations");
    let set = Arc::clone(parts.set());
    let driver = Driver::of(&parts);
    let mut plugin = Gain::new(params, parts);
    let program = set.program();
    let [gain, mode, bypass] = [GAIN, MODE, BYPASS].map(|key| set.id(key).expect("declared"));
    let mut setup = ProcessSetup::new(48_000.0, 256, Width::STEREO);
    setup.max_events = 4;
    let mut processor = plugin.activate(&setup);
    // As an activation takes it, and as each block runs it.
    let mut learn = driver.learn_audio().expect("learn is on");
    let mut events = EventList::with_capacity(4);
    // The block's MIDI, decoded as the engine decodes it.
    let mut midi = MidiList::new();
    let mut out = EventList::with_capacity(0);
    let (mut left, mut right) = (vec![0.25f32; 256], vec![-0.25f32; 256]);

    // The page's Learn on the gain.
    let armed = driver.with_learn(|learn| learn.arm(gain, Takes::CONTROLLER));
    assert_eq!(armed, Some(Ok(())));
    control_change(&mut events, 7, 64);
    assert_no_allocations("the first block, capturing a controller to learn", || {
        learn.process(&mut events);
        midi.read(&events, 256);
        let mut channels: [&mut [f32]; 2] = [&mut left, &mut right];
        processor.process(Block::new(
            Audio::new(&mut channels, 256),
            midi.midi(),
            MidiOut::new(&mut out),
        ));
    });
    driver.tick();
    assert!(
        driver.with_learn(|learn| learn.mapping(gain).is_some()) == Some(true),
        "the tick committed what the block captured"
    );

    for round in 0..64u8 {
        control_change(&mut events, 7, round * 2);
        program.sync(mode, f32::from(round % 3));
        program.sync(bypass, f32::from(u8::from(round % 8 == 7)));
        assert_no_allocations("a block, the learned controller moving the gain", || {
            learn.process(&mut events);
            midi.read(&events, 256);
            let mut channels: [&mut [f32]; 2] = [&mut left, &mut right];
            processor.process(Block::new(
                Audio::new(&mut channels, 256),
                midi.midi(),
                MidiOut::new(&mut out),
            ));
        });
    }
    // The last block's controller, 126 of 127, set the gain near the top of
    // its range, 12 dB.
    assert!(set.value(gain) > 11.0, "{}", set.value(gain));
    plugin.deactivate(processor);
}

#[test]
fn the_first_block_through_the_vst3_exporter_allocates_nothing() {
    let mut host = TestHost::<Gain>::new();
    assert_eq!(host.setup(48_000.0, 256), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    let (gain, mode, bypass) = (host_id(GAIN), host_id(MODE), host_id(BYPASS));
    let (mut left, mut right) = (vec![0.25f32; 600], vec![-0.25f32; 600]);
    let (input_left, input_right) = (vec![0.5f32; 600], vec![-0.5f32; 600]);
    for round in 0..64u8 {
        let changes = [
            (gain, f64::from(round % 24) / 24.0),
            (mode, f64::from(round % 3) / 2.0),
            (bypass, f64::from(u8::from(round % 8 == 7))),
        ];
        assert_no_allocations("a block through VST3, in place, retuning", || {
            assert_eq!(
                host.process_in_place(&mut [&mut left, &mut right], 256, &changes),
                Ok(())
            );
        });
        let ramp = [
            (0, f64::from(round % 24) / 24.0),
            (128, 0.5),
            (255, f64::from(23 - round % 24) / 24.0),
        ];
        assert_no_allocations("a block through VST3 with points at offsets", || {
            assert_eq!(
                host.process_queues(
                    &mut [&mut left, &mut right],
                    256,
                    &[(gain, &ramp), (mode, &[(0, 0.0), (100, 1.0)])],
                ),
                Ok(())
            );
        });
        assert_no_allocations(
            "a block through VST3, separate and longer than the setup",
            || {
                assert_eq!(
                    host.process(
                        &[&input_left, &input_right],
                        &mut [&mut left, &mut right],
                        600,
                        &changes,
                    ),
                    Ok(())
                );
            },
        );
    }
}
