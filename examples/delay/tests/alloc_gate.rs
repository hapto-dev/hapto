//! The delay's audio thread never allocates while its song's tempo changes
//! from block to block.

hapto_testkit::install_alloc_gate!();

use hapto_example_delay::Delay;
use hapto_host::layout::Width;
use hapto_host::midi::MidiList;
use hapto_host::{Audio, Block, EventList, MidiOut, Parts, Plugin, ProcessSetup, Processor};
use hapto_host::{Status, Transport};
use hapto_testkit::alloc::assert_no_allocations;

#[test]
fn following_a_tempo_never_allocates() {
    let (params, parts) = Parts::for_plugin::<Delay>().expect("valid declarations");
    let mut plugin = Delay::new(params, parts);
    let mut processor = plugin.activate(&ProcessSetup::new(48_000.0, 256, Width::STEREO));
    let midi = MidiList::new();
    let mut out = EventList::with_capacity(0);
    let (mut left, mut right) = (vec![0.25_f32; 256], vec![0.25_f32; 256]);

    let played = assert_no_allocations("the delay's blocks", || {
        (0..256).all(|round| {
            let mut transport = Transport::default();
            // Every other block has no tempo.
            transport.tempo = (round % 2 == 0).then_some(60.0 + f64::from(round));
            let mut channels: [&mut [f32]; 2] = [&mut left, &mut right];
            let audio = Audio::new(&mut channels, 256);
            let block = Block::new(audio, midi.midi(), MidiOut::new(&mut out));
            processor.process(block.with_transport(transport)) == Status::Continue
        })
    });
    assert!(played);
}
