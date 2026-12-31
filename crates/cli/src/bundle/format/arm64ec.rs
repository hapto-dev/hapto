//! Whether a PE module holds Arm64EC code, read from its load configuration.
//!
//! Arm64EC is Arm code that loads in a process with x86-64 code in it. The
//! header of an Arm64EC module names x86-64 as the processor, and that of an
//! Arm64X module, which also holds an Arm64 half, names Arm64. What tells them
//! from an x86-64 and an Arm64 module is the pointer to the module's hybrid
//! metadata, which says where its Arm64EC code is, and which is 0 in a module
//! that has none.

#[cfg(test)]
pub(super) mod tests;

use anyhow::{Result, bail};

use super::bytes;

// The offsets and sizes of `winnt.h`'s 64-bit structs that `holds_arm64ec`
// reads. Those of the file header count from the PE signature.

/// The offset of `NumberOfSections` in the file header.
const NUMBER_OF_SECTIONS: usize = 6;
/// The offset of `SizeOfOptionalHeader` in the file header.
const SIZE_OF_OPTIONAL_HEADER: usize = 20;
/// The offset of the optional header, which the sections' headers follow.
const OPTIONAL_HEADER: usize = 24;
/// The offset of `NumberOfRvaAndSizes`, the number of data directories, in
/// `IMAGE_OPTIONAL_HEADER64`.
const NUMBER_OF_RVA_AND_SIZES: usize = 108;
/// The offset of the load configuration's entry in `IMAGE_OPTIONAL_HEADER64`,
/// which starts with its address in the loaded module.
const LOAD_CONFIG_ENTRY: usize = 112 + 8 * IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG;
/// The load configuration's index among the data directories.
const IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG: usize = 10;
/// The size of `IMAGE_SECTION_HEADER`.
const SECTION_HEADER: usize = 40;
/// The offset of `VirtualAddress`, the section's address in the loaded
/// module, in `IMAGE_SECTION_HEADER`.
const VIRTUAL_ADDRESS: usize = 12;
/// The offset of `SizeOfRawData`, the section's length in the file, in
/// `IMAGE_SECTION_HEADER`.
const SIZE_OF_RAW_DATA: usize = 16;
/// The offset of `PointerToRawData`, where the section starts in the file, in
/// `IMAGE_SECTION_HEADER`.
const POINTER_TO_RAW_DATA: usize = 20;
/// The offset of `CHPEMetadataPointer`, the pointer to the hybrid metadata,
/// in `IMAGE_LOAD_CONFIG_DIRECTORY64`, which starts with its own size.
const CHPE_METADATA_POINTER: usize = 200;

/// Returns whether `file`, a 64-bit PE module whose signature is at
/// `signature`, holds Arm64EC code.
///
/// # Errors
///
/// Returns an error if the module's headers or its load configuration run
/// past the file's end, or if no section holds the load configuration.
pub(super) fn holds_arm64ec(file: &[u8], signature: usize) -> Result<bool> {
    let optional = signature.saturating_add(OPTIONAL_HEADER);
    let directories = word(file, optional.saturating_add(NUMBER_OF_RVA_AND_SIZES))?;
    if usize::try_from(directories)? <= IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG {
        return Ok(false);
    }
    let address = word(file, optional.saturating_add(LOAD_CONFIG_ENTRY))?;
    if address == 0 {
        return Ok(false);
    }
    let size = half(file, signature.saturating_add(SIZE_OF_OPTIONAL_HEADER))?;
    let sections = optional.saturating_add(size);
    for index in 0..half(file, signature.saturating_add(NUMBER_OF_SECTIONS))? {
        let header = sections.saturating_add(SECTION_HEADER.saturating_mul(index));
        let field = |at: usize| word(file, header.saturating_add(at));
        let length = field(SIZE_OF_RAW_DATA)?;
        let Some(inside) = address
            .checked_sub(field(VIRTUAL_ADDRESS)?)
            .filter(|inside| *inside < length)
        else {
            continue;
        };
        let config = usize::try_from(field(POINTER_TO_RAW_DATA)?.saturating_add(inside))?;
        // An older linker writes a load configuration that ends before the
        // pointer.
        let end = CHPE_METADATA_POINTER + size_of::<u64>();
        if usize::try_from(word(file, config)?)? < end {
            return Ok(false);
        }
        let pointer = bytes(file, config.saturating_add(CHPE_METADATA_POINTER))?;
        return Ok(u64::from_le_bytes(pointer) != 0);
    }
    bail!("no section of the built module holds its load configuration")
}

/// Returns the little-endian 32-bit word of `file` at `at`.
fn word(file: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(file, at)?))
}

/// Returns the little-endian 16-bit word of `file` at `at`, a count or a
/// size.
fn half(file: &[u8], at: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(bytes(file, at)?).into())
}
