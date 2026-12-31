//! A PE module holds Arm64EC code when its load configuration points at
//! hybrid metadata. One that is cut short, or whose load configuration is in
//! no section, is refused.

use super::holds_arm64ec;

/// Where the made-up module's PE signature is.
pub(in crate::bundle::format) const SIGNATURE: usize = 0x80;
/// Where its section starts in the file.
const RAW: usize = 0x200;
/// The section's address in the loaded module, which differs from its place
/// in the file, as a real one does.
const LOADED: u32 = 0x3000;
/// Where the load configuration is in the section.
const INSIDE: u32 = 0x40;

/// Returns a PE module for `machine` with one section, which holds a load
/// configuration whose pointer to hybrid metadata is `pointer`.
pub(in crate::bundle::format) fn module(machine: u16, pointer: u64) -> Vec<u8> {
    let mut file = vec![0; RAW + 0x200];
    let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"MZ");
    put(0x3c, &(SIGNATURE as u32).to_le_bytes());
    put(SIGNATURE, b"PE\0\0");
    put(SIGNATURE + 4, &machine.to_le_bytes());
    put(SIGNATURE + 6, &1_u16.to_le_bytes());
    put(SIGNATURE + 20, &240_u16.to_le_bytes());
    let optional = SIGNATURE + 24;
    put(optional + 108, &16_u32.to_le_bytes());
    put(optional + 192, &(LOADED + INSIDE).to_le_bytes());
    let section = optional + 240;
    put(section + 12, &LOADED.to_le_bytes());
    put(section + 16, &0x200_u32.to_le_bytes());
    put(section + 20, &(RAW as u32).to_le_bytes());
    let config = RAW + INSIDE as usize;
    put(config, &320_u32.to_le_bytes());
    put(config + 200, &pointer.to_le_bytes());
    file
}

/// Returns the made-up module with `bytes` at `at`.
fn with(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut file = module(0x8664, 0x1_800f_0748);
    file[at..at + bytes.len()].copy_from_slice(bytes);
    file
}

#[test]
fn a_module_with_a_pointer_to_hybrid_metadata_holds_arm64ec_code() {
    for (machine, what) in [(0x8664, "x86-64"), (0xaa64, "Arm64")] {
        let hybrid = module(machine, 0x1_800f_0748);
        assert!(holds_arm64ec(&hybrid, SIGNATURE).expect(what), "{what}");
        let plain = module(machine, 0);
        assert!(!holds_arm64ec(&plain, SIGNATURE).expect(what), "{what}");
    }
}

#[test]
fn a_module_with_no_pointer_to_read_holds_no_arm64ec_code() {
    let optional = SIGNATURE + 24;
    let directories = with(optional + 108, &10_u32.to_le_bytes());
    let configuration = with(optional + 192, &0_u32.to_le_bytes());
    let older = with(RAW + INSIDE as usize, &200_u32.to_le_bytes());
    for (file, what) in [
        (directories, "fewer data directories"),
        (configuration, "no load configuration"),
        (older, "a load configuration that ends before the pointer"),
    ] {
        assert!(!holds_arm64ec(&file, SIGNATURE).expect(what), "{what}");
    }
}

#[test]
fn a_module_cut_short_or_with_its_load_configuration_in_no_section_is_an_error() {
    // The first address past the section's end.
    let past = with(SIGNATURE + 24 + 192, &(LOADED + 0x200).to_le_bytes());
    let refused = holds_arm64ec(&past, SIGNATURE).expect_err("past the section");
    assert!(refused.to_string().contains("load configuration"));
    let elsewhere = with(SIGNATURE + 24 + 192, &0x9000_u32.to_le_bytes());
    let refused = holds_arm64ec(&elsewhere, SIGNATURE).expect_err("in no section");
    assert!(refused.to_string().contains("load configuration"));
    let whole = module(0x8664, 1);
    for (length, what) in [
        (SIGNATURE + 24, "before the optional header"),
        (SIGNATURE + 24 + 240, "before the sections' headers"),
        (RAW, "before the section"),
        (RAW + INSIDE as usize + 204, "inside the pointer"),
    ] {
        let refused = holds_arm64ec(&whole[..length], SIGNATURE).expect_err(what);
        assert!(refused.to_string().contains("cut short"), "{what}");
    }
}
