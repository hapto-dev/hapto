//! Whether a Windows program or library holds an Authenticode signature,
//! which its header's certificate table says.

#[cfg(test)]
pub(in crate::bundle) mod tests;

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;

use anyhow::{Context as _, Result};

use super::{IMAGE_DOS_SIGNATURE, IMAGE_NT_SIGNATURE, bytes};

// Offsets of `winnt.h`'s structs.

/// The offset of `e_lfanew`, where the PE header starts, in the DOS header.
const PE_HEADER: usize = 0x3c;
/// The offset of the optional header in the PE header, after its signature
/// and the file header.
const OPTIONAL_HEADER: usize = 24;
/// The `Magic` of a 64-bit file's optional header.
const IMAGE_NT_OPTIONAL_HDR64_MAGIC: u16 = 0x20b;
/// The offset of `NumberOfRvaAndSizes` in a 32-bit file's optional header.
/// The data directories follow it.
const DIRECTORIES_32: usize = 92;
/// The same in a 64-bit file's.
const DIRECTORIES_64: usize = 108;
/// The index of the certificate table among the data directories.
const IMAGE_DIRECTORY_ENTRY_SECURITY: u32 = 4;

/// Returns whether the file at `path` holds a signature, or `None` when it
/// is no Windows program or library. It doesn't check the signature.
///
/// # Errors
///
/// Returns why the file couldn't be read, or that a program's header is cut
/// short.
pub(in crate::bundle) fn is_signed(path: &Path) -> Result<Option<bool>> {
    pe_header(path)
        .and_then(|header| header.map(|header| has_certificate(&header)).transpose())
        .with_context(|| path.display().to_string())
}

/// Returns the PE header of the file at `path`, up to the certificate table's
/// entry and past it, or `None` when the file has none. The DOS header says
/// where it is, which may be anywhere in the file.
fn pe_header(path: &Path) -> Result<Option<Vec<u8>>> {
    let mut file = File::open(path)?;
    let mut dos = Vec::new();
    file.by_ref().take(64).read_to_end(&mut dos)?;
    let Ok(at) = bytes(&dos, PE_HEADER) else {
        return Ok(None);
    };
    if !dos.starts_with(IMAGE_DOS_SIGNATURE) {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(u32::from_le_bytes(at).into()))?;
    let mut header = Vec::new();
    file.take(256).read_to_end(&mut header)?;
    Ok(header.starts_with(&IMAGE_NT_SIGNATURE).then_some(header))
}

/// Returns whether the certificate table that `header`, a file's PE header,
/// names has a size.
fn has_certificate(header: &[u8]) -> Result<bool> {
    let magic = u16::from_le_bytes(bytes(header, OPTIONAL_HEADER)?);
    let count_at = OPTIONAL_HEADER.saturating_add(if magic == IMAGE_NT_OPTIONAL_HDR64_MAGIC {
        DIRECTORIES_64
    } else {
        DIRECTORIES_32
    });
    if u32::from_le_bytes(bytes(header, count_at)?) <= IMAGE_DIRECTORY_ENTRY_SECURITY {
        return Ok(false);
    }
    // Each directory is an address and a size, of four bytes each.
    let entry = usize::try_from(IMAGE_DIRECTORY_ENTRY_SECURITY)?.saturating_mul(8);
    let size_at = count_at.saturating_add(4 + 4).saturating_add(entry);
    Ok(u32::from_le_bytes(bytes(header, size_at)?) != 0)
}
