//! The example EQ as a VST3 host sees it, through Hapto's exporter: its
//! parameter list, its saved state, and audio that matches the processor
//! driven directly, sample for sample.

use std::sync::LazyLock;

use hapto_example_eq::ExampleEq;
use hapto_host::layout::Width;
use hapto_host::vst3::TestHost;
use hapto_host::{Audio, Block, EventList, Midi, MidiOut, Plugin, ProcessSetup, Processor};
use hapto_params::{Kind, ParamDecl, host_id};

mod common;
use common::{Noise, bits, built, declarations};

/// Every parameter's declaration, in the order hosts list them.
static DECLARATIONS: LazyLock<Vec<ParamDecl>> = LazyLock::new(declarations);

const RATE: f64 = 48_000.0;
const MAX_FRAMES: usize = 512;

fn running() -> TestHost<ExampleEq> {
    let host = TestHost::<ExampleEq>::new();
    assert_eq!(host.setup(RATE, MAX_FRAMES), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    host
}

#[test]
fn the_host_lists_every_parameter_by_its_key_hash() {
    let host = TestHost::<ExampleEq>::new();
    assert_eq!(host.parameter_count(), DECLARATIONS.len());
    for (index, decl) in DECLARATIONS.iter().enumerate() {
        let info = host.parameter(index).expect("listed");
        assert_eq!(info.id, host_id(decl.key), "{}", decl.key);
        assert_eq!(
            (info.title.as_str(), info.units.as_str()),
            (decl.name, decl.unit)
        );
        let steps = if matches!(decl.kind, Kind::Bool) {
            1
        } else {
            0
        };
        assert_eq!(info.step_count, steps, "{}", decl.key);
        assert_eq!(
            info.default_normalized,
            decl.kind.normalize(decl.default_value())
        );
        assert!(info.can_automate && !info.is_bypass, "{}", decl.key);
    }
    assert_eq!(host.layout(), Width::STEREO);
    assert_eq!(host.arrange(Width::MONO), Ok(()), "mono too");
    assert!(host.arrange(Width::new(1, 2)).is_err());
}

#[test]
fn a_frequency_shows_in_hertz_or_kilohertz_and_reads_either() {
    let host = TestHost::<ExampleEq>::new();
    // The host's id, the 0..1 of a frequency, and the place in the list.
    let param = |key: &str| {
        let index = DECLARATIONS
            .iter()
            .position(|decl| decl.key == key)
            .expect("declared");
        let kind = DECLARATIONS[index].kind;
        (host_id(key), move |hz: f32| kind.normalize(hz), index)
    };
    let (high, at, index) = param("high.freq");
    assert_eq!(host.text(high, at(12_000.0)).as_deref(), Some("12.00 kHz"));
    assert_eq!(host.text(high, at(1_500.0)).as_deref(), Some("1.50 kHz"));
    // Its text has the unit, so the host is given none to show beside it.
    assert_eq!(host.parameter(index).expect("listed").units, "");
    assert_eq!(host.parse(high, "12.00 kHz"), Some(at(12_000.0)));
    assert_eq!(host.parse(high, "2k"), Some(at(2_000.0)));
    assert_eq!(host.parse(high, "8000 Hz"), Some(at(8_000.0)));
    assert_eq!(host.parse(high, "bright"), None);
    let (lowmid, at, _) = param("lowmid.freq");
    assert_eq!(host.text(lowmid, at(440.0)).as_deref(), Some("440 Hz"));
}

#[test]
fn audio_through_the_exporter_matches_the_processor_driven_directly() {
    let mut host = running();
    let (mut plugin, saved) = built();
    let mut processor = plugin.activate(&ProcessSetup::new(RATE, MAX_FRAMES, Width::STEREO));
    let writes = saved.set().audio();
    let mut out_events = EventList::with_capacity(0);

    let mut noise = Noise(0x1234_5678);
    let mut chooser = Noise(0x9E37_79B9);
    for block in 0..400 {
        let frames = [1, 16, 37, 64, 128, 255, 512][chooser.below(7)];
        let changes: Vec<(u32, f64)> = (0..chooser.below(4))
            .map(|_| {
                let decl = &DECLARATIONS[chooser.below(DECLARATIONS.len())];
                (host_id(decl.key), chooser.unit())
            })
            .collect();
        // Each change is a queue of its own, and of two queues for one
        // parameter the exporter takes the first, so the direct side does too.
        let mut named = Vec::new();
        for &(id, normalized) in &changes {
            if named.contains(&id) {
                continue;
            }
            named.push(id);
            let id = saved.set().by_host_id(id).expect("declared");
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
            assert_eq!(
                host.process(
                    &[&left, &right],
                    &mut [&mut got_left, &mut got_right],
                    frames,
                    &changes
                ),
                Ok(())
            );
        } else {
            got_left.copy_from_slice(&left);
            got_right.copy_from_slice(&right);
            assert_eq!(
                host.process_in_place(&mut [&mut got_left, &mut got_right], frames, &changes),
                Ok(())
            );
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
fn a_project_saved_through_the_exporter_reopens_the_same() {
    let mut host = running();
    let changes: Vec<(u32, f64)> = DECLARATIONS
        .iter()
        .enumerate()
        .map(|(index, decl)| (host_id(decl.key), (index as f64 * 0.37) % 1.0))
        .collect();
    let mut left = [0.0f32; 4];
    assert_eq!(host.process_in_place(&mut [&mut left], 4, &changes), Ok(()));
    let block = host.save().expect("a saved block");

    let reopened = TestHost::<ExampleEq>::new();
    assert_eq!(reopened.load(&block), Ok(()));
    for decl in DECLARATIONS.iter() {
        let id = host_id(decl.key);
        assert_eq!(reopened.normalized(id), host.normalized(id), "{}", decl.key);
    }
    assert_eq!(reopened.save().as_ref(), Ok(&block), "byte for byte");
}
