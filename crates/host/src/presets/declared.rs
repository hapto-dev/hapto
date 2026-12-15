//! The check of a plugin's declared presets that runs at compile time, for
//! the mistakes that its source can make.

use hapto_midi::Program;

use super::{MidiProgram, Presets};

/// The slots of each table that finds two presets with one name or one
/// program. A list of up to half as many presets is checked for them here,
/// and a longer one only by [`check_presets`](super::check_presets).
const SLOTS: usize = 8192;

/// Checks `presets`, of a plugin that takes MIDI input if `midi_input`, as
/// [`Presets`] says: an empty name, two presets with one name or one MIDI
/// program, and Program Change turned on without MIDI input.
///
/// It looks each name and program up in a table, so a long list takes few
/// steps, which the compiler limits in a constant.
///
/// # Panics
///
/// At the first mistake, with what to change.
pub(crate) const fn check_declared(presets: Presets, midi_input: bool) {
    if presets.program_change && !midi_input {
        panic!(
            "Program Change loads the presets from MIDI input: set the plugin's `midi_input`, \
             or don't call `Presets::with_program_change`"
        );
    }
    let factory = presets.factory;
    let mut index = 0;
    while index < factory.len() {
        if factory[index].name.is_empty() {
            panic!("a factory preset has an empty name: give each preset a name");
        }
        index += 1;
    }
    if factory.len() > SLOTS / 2 {
        return;
    }
    let mut names = [0_u16; SLOTS];
    let mut programs = [0_u16; SLOTS];
    let mut index = 0;
    while index < factory.len() {
        // Each slot holds a preset's place plus one, or 0 while it's free.
        let held = (index + 1) as u16;
        let name = factory[index].name;
        let mut slot = hash_name(name) % SLOTS;
        loop {
            let other = names[slot] as usize;
            if other == 0 {
                names[slot] = held;
                break;
            }
            if same_name(factory[other - 1].name, name) {
                panic!("two factory presets have one name: give each preset a name of its own");
            }
            slot = (slot + 1) % SLOTS;
        }
        let program = key(program_of(presets, index));
        let mut slot = hash_program(program) % SLOTS;
        loop {
            let other = programs[slot] as usize;
            if other == 0 {
                programs[slot] = held;
                break;
            }
            if key(program_of(presets, other - 1)) == program {
                panic!(
                    "two factory presets have one MIDI program: give each a program of its \
                     own with `Preset::with_program`"
                );
            }
            slot = (slot + 1) % SLOTS;
        }
        index += 1;
    }
}

/// Returns the MIDI program of the preset at `index`, as
/// [`Presets::program`] does.
const fn program_of(presets: Presets, index: usize) -> MidiProgram {
    match presets.factory[index].program {
        Some(program) => program,
        None => MidiProgram {
            bank: (index / 128) as u16 & 0x3FFF,
            program: Program::from_wire((index % 128) as u8),
        },
    }
}

/// Returns `program` as one number: its bank above its 7-bit program.
const fn key(program: MidiProgram) -> u32 {
    ((program.bank as u32) << 7) | program.program.wire() as u32
}

/// Returns a slot for `program`, from Fibonacci hashing.
const fn hash_program(program: u32) -> usize {
    (program.wrapping_mul(0x9E37_79B1) >> 16) as usize
}

/// Returns a slot for `name`, from its FNV-1a hash.
const fn hash_name(name: &str) -> usize {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0x811C_9DC5;
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        index += 1;
    }
    hash as usize
}

/// Returns whether two names are the same.
const fn same_name(one: &str, two: &str) -> bool {
    let (one, two) = (one.as_bytes(), two.as_bytes());
    if one.len() != two.len() {
        return false;
    }
    let mut index = 0;
    while index < one.len() {
        if one[index] != two[index] {
            return false;
        }
        index += 1;
    }
    true
}
