//! Tests that the audio thread's sides of the app's MIDI neither allocate
//! nor free:
//!
//! - Every input's packets read into a block, merged in time order and
//!   upgraded, with a SysEx held until whole, and the pushes that feed them.
//! - A loss in an input's ring, which ends what the input held down.
//! - A block whose list is full, and the next block, which ends what the
//!   input held down at its first frame.
//! - Each block's MIDI handed to every output that is read, each event in an
//!   entry of the output's ring, or to the output in one of the app's output
//!   slots.
//! - A block read with the slot of each run of packets passed on.

hapto_testkit::install_alloc_gate!();

use hapto_midi_devices::{
    InputSlot, Instant, MAX_INPUTS, MAX_OUTPUTS, OutputSlot, inputs, outputs,
};
use hapto_testkit::alloc::assert_no_allocations;
use hapto_ump::{Event, EventList};

#[test]
fn reading_every_input_into_blocks_does_not_allocate() {
    let (mut inputs, mut reader) = inputs(64);
    let mut block = EventList::with_capacity(256);
    let seen = assert_no_allocations("inputs read into blocks", || {
        let mut seen = 0;
        for round in 0..8_u64 {
            for input in 0..MAX_INPUTS {
                let at = Instant::from_nanos(round * 1_000 + input as u64);
                let note = [0x2090_3C7F, 0, 0, 0];
                // The first input also gets a SysEx in two halves, which
                // waits a block for its end and then goes out whole.
                match (input, round % 2) {
                    (0, 0) => {
                        inputs.push(input, at, note);
                        inputs.push(input, at, [0x3016_0101, 0, 0, 0]);
                    }
                    (0, _) => {
                        inputs.push(input, at, [0x3032_0101, 0, 0, 0]);
                        inputs.push(input, at, note);
                    }
                    _ => {
                        inputs.push(input, at, note);
                    }
                }
            }
            block.clear();
            reader.read(Instant::from_nanos(round * 1_000 + 999), 128, &mut block);
            seen += block.as_slice().len();
        }
        seen
    });
    // Every note, and each SysEx's two halves once whole.
    assert_eq!(seen, 8 * MAX_INPUTS + 8, "every packet, every block");
    assert_eq!(reader.dropped(), 0);
}

#[test]
fn a_loss_that_ends_every_held_note_does_not_allocate() {
    let (mut inputs, mut reader) = inputs(64);
    let mut block = EventList::with_capacity(256);
    let ended = assert_no_allocations("a loss read into a block", || {
        // 128 note-ons into a room of 64, so half are lost, and the loss at
        // the end ends the 64 that came.
        for note in 0..128_u32 {
            let at = Instant::from_nanos(u64::from(note));
            inputs.push(0, at, [0x2090_0064 | note << 8, 0, 0, 0]);
        }
        reader.read(Instant::from_nanos(1_000), 128, &mut block);
        block.as_slice().len()
    });
    assert_eq!(ended, 64 + 64, "each note that came, and its note-off");
    assert_eq!(reader.dropped(), 64);
}

#[test]
fn a_full_block_and_the_offs_it_left_for_the_next_do_not_allocate() {
    let (mut inputs, mut reader) = inputs(64);
    let mut block = EventList::with_capacity(16);
    let read = assert_no_allocations("a full block and the block after it", || {
        // 32 note-ons into a block of 16, so half find no room. The 16 that
        // came end at the next block's first frame.
        for note in 0..32_u32 {
            let at = Instant::from_nanos(u64::from(note));
            inputs.push(0, at, [0x2090_0064 | note << 8, 0, 0, 0]);
        }
        reader.read(Instant::from_nanos(1_000), 128, &mut block);
        let first = (block.as_slice().len(), block.dropped());
        block.clear();
        reader.read(Instant::from_nanos(2_000), 128, &mut block);
        (first, block.as_slice().len())
    });
    assert_eq!(
        read,
        ((16, 16), 16),
        "each note that came, then its note-off"
    );
    assert_eq!(reader.dropped(), 0);
}

#[test]
fn writing_blocks_to_every_output_does_not_allocate() {
    let (mut outputs, mut writer) = outputs(64);
    // Every output is read, as open devices read them.
    for output in 0..MAX_OUTPUTS {
        outputs.take(output);
    }
    // A note, a registered controller (one event, which its output's thread
    // sends as four controllers) and a SysEx.
    let block = [
        Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0]),
        Event::new(4, [0x4020_0000, 0x1800_0000, 0, 0]),
        Event::new(8, [0x3016_0102, 0x0304_0506, 0, 0]),
        Event::new(8, [0x3032_0708, 0, 0, 0]),
    ];
    assert_no_allocations("blocks written to every output", || {
        for round in 0..4_u64 {
            writer.write(Instant::from_nanos(round * 1_000_000), 48_000.0, &block);
        }
    });
    let taken = outputs.take(0).map(|taken| taken.len());
    assert_eq!(taken, Some(4 * 4), "each event once, as one entry");
    assert_eq!((writer.dropped(), writer.untranslated()), (0, 0));
}

#[test]
fn reading_each_packets_slot_does_not_allocate() {
    let (mut inputs, mut reader) = inputs(64);
    let mut block = EventList::with_capacity(256);
    // The caller's own room for a slot per packet, made outside the gate.
    let mut slots: Vec<InputSlot> = Vec::with_capacity(256);
    let read = assert_no_allocations("inputs read with their slots", || {
        for input in 0..MAX_INPUTS {
            let at = Instant::from_nanos(input as u64);
            inputs.push(input, at, [0x2090_3C7F, 0, 0, 0]);
        }
        reader.read_with_slots(
            Instant::from_nanos(1_000),
            128,
            &mut block,
            |slot, count| {
                slots.extend(std::iter::repeat_n(slot, count));
            },
        );
        block.as_slice().len()
    });
    assert_eq!(read, MAX_INPUTS);
    let indexes: Vec<usize> = slots.iter().map(|slot| slot.index()).collect();
    assert_eq!(indexes, (0..MAX_INPUTS).collect::<Vec<_>>());
}

#[test]
fn writing_blocks_to_one_output_does_not_allocate() {
    let (mut outputs, mut writer) = outputs(64);
    for output in 0..MAX_OUTPUTS {
        outputs.take(output);
    }
    let block = [Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
    let last = OutputSlot::new(MAX_OUTPUTS - 1).expect("a slot");
    assert_no_allocations("blocks written to one output", || {
        for round in 0..4_u64 {
            writer.write_to(
                last,
                Instant::from_nanos(round * 1_000_000),
                48_000.0,
                &block,
            );
        }
    });
    assert_eq!(outputs.take(0).map(|taken| taken.len()), Some(0));
    assert_eq!(
        outputs.take(MAX_OUTPUTS - 1).map(|taken| taken.len()),
        Some(4)
    );
}
