//! [`mach_o_section`] finds a section by its segment and its name, past load
//! commands of other kinds and other segments, and refuses a file of another
//! kind and a section that runs past the file's end.

use super::mach_o_section;

/// A load command of a fixture module.
pub(in crate::bundle) enum Load<'a> {
    /// A segment's command, with the segment's name and its sections, each a
    /// name and its bytes.
    Segment(&'a str, &'a [(&'a str, &'a [u8])]),
    /// An `LC_UUID`, whose 16 bytes are `name`'s, so that they lie where a
    /// segment's command holds the segment's name.
    Uuid(&'a str),
}

/// Returns a 16-byte name field holding `text`.
fn name(text: &str) -> [u8; 16] {
    let mut field = [0; 16];
    field[..text.len()].copy_from_slice(text.as_bytes());
    field
}

/// Returns `value` as a little-endian 32-bit word.
fn word(value: usize) -> [u8; 4] {
    u32::try_from(value).expect("small").to_le_bytes()
}

/// Returns a 64-bit Mach-O module for arm64 with the load commands `loads`,
/// and each section's bytes after them.
pub(in crate::bundle) fn module(loads: &[Load<'_>]) -> Vec<u8> {
    let size = |load: &Load<'_>| match load {
        Load::Segment(_, sections) => 72 + 80 * sections.len(),
        Load::Uuid(_) => 24,
    };
    let commands: usize = loads.iter().map(size).sum();
    let mut file = Vec::new();
    file.extend(0xfeed_facf_u32.to_le_bytes()); // MH_MAGIC_64
    file.extend(0x0100_000c_u32.to_le_bytes()); // CPU_TYPE_ARM64
    file.extend([0; 8]); // cpusubtype and filetype
    file.extend(word(loads.len())); // ncmds
    file.extend(word(commands)); // sizeofcmds
    file.extend([0; 8]); // flags and reserved
    let mut data = Vec::new();
    for load in loads {
        match load {
            Load::Segment(segment, sections) => {
                file.extend(0x19_u32.to_le_bytes()); // LC_SEGMENT_64
                file.extend(word(size(load)));
                file.extend(name(segment));
                // vmaddr, vmsize, fileoff, filesize, maxprot and initprot.
                file.extend([0; 40]);
                file.extend(word(sections.len()));
                file.extend([0; 4]); // flags
                for (section, bytes) in *sections {
                    file.extend(name(section));
                    file.extend(name(segment));
                    file.extend([0; 8]); // addr
                    file.extend(u64::try_from(bytes.len()).expect("small").to_le_bytes());
                    file.extend(word(32 + commands + data.len())); // offset
                    // align, reloff, nreloc, flags and reserved1 to reserved3.
                    file.extend([0; 28]);
                    data.extend_from_slice(bytes);
                }
            }
            Load::Uuid(uuid) => {
                file.extend(0x1b_u32.to_le_bytes()); // LC_UUID
                file.extend(word(size(load)));
                file.extend(name(uuid));
            }
        }
    }
    file.extend(data);
    file
}

#[test]
fn a_section_is_found_by_its_segment_and_its_name() {
    let file = module(&[Load::Segment(
        "__DATA",
        &[("__data", b"first"), ("__hapto_au", b"record")],
    )]);
    let found = |segment, section| mach_o_section(&file, segment, section).expect("readable");
    assert_eq!(found("__DATA", "__hapto_au"), Some(&b"record"[..]));
    assert_eq!(found("__DATA", "__data"), Some(&b"first"[..]));
    assert_eq!(found("__DATA", "__other"), None);
    assert_eq!(found("__TEXT", "__hapto_au"), None);
}

#[test]
fn a_section_is_found_past_a_command_of_another_kind_and_another_segment() {
    let file = module(&[
        Load::Uuid("__DATA"),
        Load::Segment("__TEXT", &[("__hapto_au", b"text")]),
        Load::Segment("__DATA", &[("__hapto_au", b"record")]),
    ]);
    let found = mach_o_section(&file, "__DATA", "__hapto_au").expect("readable");
    assert_eq!(found, Some(&b"record"[..]));
}

#[test]
fn a_section_past_the_file_s_end_or_a_file_of_another_kind_is_refused() {
    let file = module(&[Load::Segment("__DATA", &[("__hapto_au", b"record")])]);
    let cut = &file[..file.len() - 1];
    let refused = mach_o_section(cut, "__DATA", "__hapto_au").expect_err("cut short");
    assert!(
        format!("{refused:#}").contains("past its end"),
        "{refused:#}"
    );
    let mut thirty_two = file.clone();
    thirty_two[..4].copy_from_slice(&0xfeed_face_u32.to_le_bytes()); // MH_MAGIC
    let universal = 0xcafe_babe_u32.to_be_bytes().to_vec(); // FAT_MAGIC
    for other in [thirty_two, universal, b"\x7fELF".to_vec(), Vec::new()] {
        mach_o_section(&other, "__DATA", "__hapto_au").expect_err("not a thin 64-bit Mach-O");
    }
}

/// This test's own executable, which the system's linker wrote, has code in
/// `__TEXT,__text`.
#[cfg(target_os = "macos")]
#[test]
fn a_module_built_here_has_code_in_its_text_section() {
    let exe = std::env::current_exe().expect("this test's own executable");
    let file = std::fs::read(&exe).expect("read");
    let text = mach_o_section(&file, "__TEXT", "__text").expect("readable");
    assert!(text.is_some_and(|code| !code.is_empty()), "no code found");
    let other = mach_o_section(&file, "__TEXT", "__hapto_none").expect("readable");
    assert_eq!(other, None);
}
