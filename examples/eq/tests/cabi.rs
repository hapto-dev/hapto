//! The example EQ as the JUCE adapter sees it, through the C interface: its
//! parameter list, its saved state, and audio that matches the processor
//! driven directly, sample for sample.

use hapto_example_eq::ExampleEq;
use hapto_host::cabi::{KIND_BOOL, KIND_CONTINUOUS, TestHost};
use hapto_host::layout::Width;
use hapto_host::{Audio, Block, EventList, Midi, MidiOut, Plugin, ProcessSetup, Processor};
use hapto_params::{Kind, host_id};

mod common;
use common::{Noise, bits, built, declarations};

const RATE: f64 = 48_000.0;
const MAX_FRAMES: usize = 512;

#[test]
fn the_adapter_lists_every_parameter_with_its_key() {
    let host = TestHost::<ExampleEq>::new();
    let declarations = declarations();
    assert_eq!(host.parameter_count(), declarations.len());
    assert_eq!(host.layouts(), [Width::STEREO, Width::MONO]);
    for index in 0..declarations.len() as u32 {
        let info = host.parameter(index).expect("listed");
        let decl = declarations
            .iter()
            .find(|decl| decl.key == info.key)
            .expect("a declared key");
        assert_eq!(info.host_id, host_id(decl.key), "{}", decl.key);
        assert_eq!(
            (info.name.as_str(), info.unit.as_str()),
            (decl.name, decl.unit)
        );
        let (kind, steps) = match decl.kind {
            Kind::Bool => (KIND_BOOL, 2),
            _ => (KIND_CONTINUOUS, 0),
        };
        assert_eq!((info.kind, info.steps), (kind, steps), "{}", decl.key);
        assert_eq!(
            info.default_normalized,
            decl.kind.normalize(decl.default_value())
        );
        assert_eq!(info.flags, 0, "no bypass parameter");
    }
}

#[test]
fn a_frequency_shows_in_hertz_or_kilohertz_and_reads_either() {
    let host = TestHost::<ExampleEq>::new();
    let declarations = declarations();
    let index = |key: &str| {
        let index = declarations
            .iter()
            .position(|decl| decl.key == key)
            .expect("declared");
        (index as u32, declarations[index].kind)
    };
    let (high, kind) = index("high.freq");
    assert_eq!(host.text(high, kind.normalize(16_000.0), 64).0, "16.00 kHz");
    assert_eq!(host.parameter(high).expect("listed").unit, "");
    assert_eq!(host.parse(high, "4.9 kHz"), Some(kind.normalize(4_900.0)));
    assert_eq!(host.parse(high, "loud"), None);
    let (low, kind) = index("low.freq");
    assert_eq!(host.text(low, kind.normalize(116.0), 64).0, "116 Hz");
}

#[test]
fn audio_through_the_c_interface_matches_the_processor_driven_directly() {
    let host = TestHost::<ExampleEq>::new();
    assert_eq!(host.activate(RATE, MAX_FRAMES, Width::STEREO), Ok(()));
    let (mut plugin, saved) = built();
    let mut processor = plugin.activate(&ProcessSetup::new(RATE, MAX_FRAMES, Width::STEREO));
    let writes = saved.set().audio();
    let mut out_events = EventList::with_capacity(0);
    let keys: Vec<String> = (0..host.parameter_count() as u32)
        .map(|index| host.parameter(index).expect("listed").key)
        .collect();

    let mut noise = Noise(0x1234_5678);
    let mut chooser = Noise(0x9E37_79B9);
    for block in 0..400 {
        let frames = [1, 16, 37, 64, 128, 255, 512][chooser.below(7)];
        for _ in 0..chooser.below(4) {
            let index = chooser.below(keys.len());
            let normalized = chooser.unit();
            host.set(index as u32, normalized);
            let id = saved.set().id(&keys[index]).expect("declared");
            writes.host_write(id, normalized);
        }
        let left: Vec<f32> = (0..frames).map(|_| noise.sample()).collect();
        let right: Vec<f32> = left.iter().map(|sample| -sample).collect();

        let (mut expected_left, mut expected_right) = (left.clone(), right.clone());
        let mut channels: [&mut [f32]; 2] = [&mut expected_left, &mut expected_right];
        processor.process(Block::new(
            Audio::new(&mut channels, frames),
            Midi::default(),
            MidiOut::new(&mut out_events),
        ));

        let (mut got_left, mut got_right) = (vec![0.0f32; frames], vec![0.0f32; frames]);
        if block % 2 == 0 {
            host.process(
                &[&left, &right],
                &mut [&mut got_left, &mut got_right],
                frames,
            );
        } else {
            got_left.copy_from_slice(&left);
            got_right.copy_from_slice(&right);
            host.process_in_place(&mut [&mut got_left, &mut got_right], frames);
        }
        assert_eq!(bits(&got_left), bits(&expected_left), "block {block}, left");
        assert_eq!(
            bits(&got_right),
            bits(&expected_right),
            "block {block}, right"
        );
    }
    plugin.deactivate(processor);
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_saved_block_through_the_c_interface_loads_through_vst3() {
    let adapter = TestHost::<ExampleEq>::new();
    let index = (0..adapter.parameter_count() as u32)
        .find(|&index| adapter.parameter(index).expect("listed").key == "mid.gain")
        .expect("declared");
    adapter.set(index, 0.75);
    let saved = adapter.save().expect("a block");
    let native = hapto_host::vst3::TestHost::<ExampleEq>::new();
    assert_eq!(native.load(&saved), Ok(()));
    assert_eq!(native.normalized(host_id("mid.gain")), adapter.get(index));
}
