//! A section of a 64-bit Mach-O module for one processor, found through the
//! module's load commands.

#[cfg(test)]
pub(in crate::bundle) mod tests;

use anyhow::{Context as _, Result, ensure};

use super::{MH_MAGIC_64, bytes};

// The command, sizes and offsets of `mach-o/loader.h`'s 64-bit structs that
// `mach_o_section` reads.

/// The `cmd` of a segment's load command, `segment_command_64`.
const LC_SEGMENT_64: u32 = 0x19;
/// The size of `mach_header_64`, after which the load commands start.
const HEADER_64: usize = 32;
/// The offset of `ncmds`, the number of load commands, in `mach_header_64`.
const NCMDS: usize = 16;
/// The offset of `cmdsize`, the load command's size, in every load command.
const CMDSIZE: usize = 4;
/// The offset of `segname`, the segment's name, in `segment_command_64`.
const SEGNAME: usize = 8;
/// The offset of `nsects`, the number of sections, in `segment_command_64`.
const NSECTS: usize = 64;
/// The size of `segment_command_64`, after which its sections' headers start.
const SEGMENT_COMMAND_64: usize = 72;
/// The size of `section_64`, a section's header.
const SECTION_64: usize = 80;
/// The offset of the `size` field, the section's length, in `section_64`.
const SIZE_FIELD: usize = 40;
/// The offset of the `offset` field, where the section's bytes start in the
/// file, in `section_64`.
const OFFSET_FIELD: usize = 48;

/// Returns the bytes of the section `section` in the segment `segment` of
/// `file`, a 64-bit Mach-O file for one processor, or `None` when the file has
/// no such section.
///
/// # Errors
///
/// Returns an error if `file` isn't such a file, or if its load commands or
/// the section run past its end.
pub(in crate::bundle) fn mach_o_section<'a>(
    file: &'a [u8],
    segment: &str,
    section: &str,
) -> Result<Option<&'a [u8]>> {
    ensure!(
        word(file, 0)? == MH_MAGIC_64,
        "the module isn't a 64-bit Mach-O file for one processor"
    );
    let mut command = HEADER_64;
    for _ in 0..word(file, NCMDS)? {
        let is_segment = word(file, command)? == LC_SEGMENT_64
            && name(bytes(file, command.saturating_add(SEGNAME))?) == segment;
        if is_segment && let Some(found) = section_of(file, command, segment, section)? {
            return Ok(Some(found));
        }
        let size = usize::try_from(word(file, command.saturating_add(CMDSIZE))?)?;
        ensure!(size > 0, "the module has a load command of no size");
        command = command
            .checked_add(size)
            .context("the module's load commands overflow")?;
    }
    Ok(None)
}

/// Returns the bytes of the section `section` of the segment `segment`, whose
/// load command starts at `command` in `file`, or `None` when the segment has
/// no such section.
fn section_of<'a>(
    file: &'a [u8],
    command: usize,
    segment: &str,
    section: &str,
) -> Result<Option<&'a [u8]>> {
    let count = usize::try_from(word(file, command.saturating_add(NSECTS))?)?;
    for index in 0..count {
        let header = command
            .saturating_add(SEGMENT_COMMAND_64)
            .saturating_add(SECTION_64.saturating_mul(index));
        if name(bytes(file, header)?) != section {
            continue;
        }
        let start = usize::try_from(word(file, header.saturating_add(OFFSET_FIELD))?)?;
        let length = u64::from_le_bytes(bytes(file, header.saturating_add(SIZE_FIELD))?);
        let end = start.checked_add(usize::try_from(length)?);
        return end
            .and_then(|end| file.get(start..end))
            .map(Some)
            .with_context(|| format!("the module's {segment},{section} runs past its end"));
    }
    Ok(None)
}

/// Returns the little-endian 32-bit word of `file` at `at`.
fn word(file: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(file, at)?))
}

/// Returns a 16-byte name field of `mach-o/loader.h`, up to its first NUL.
fn name(field: [u8; 16]) -> String {
    let end = field.iter().position(|&byte| byte == 0).unwrap_or(16);
    String::from_utf8_lossy(&field[..end]).into_owned()
}
