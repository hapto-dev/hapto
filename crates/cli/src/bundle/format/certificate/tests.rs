//! A program or library is signed when its certificate table has a size,
//! wherever in the file its header is. A file of another kind is neither
//! signed nor unsigned.

use super::is_signed;
use crate::tests::temp;

/// Where [`pe_file`] puts the PE header.
const HEADER: usize = 0x80;

/// Returns a PE file of 64 bits, or 32, that is a header alone, with a
/// certificate table when `signed`.
pub(in crate::bundle) fn pe_file(bits: u32, signed: bool) -> Vec<u8> {
    pe_file_at(HEADER, bits, signed)
}

/// Returns what [`pe_file`] does, with the PE header at `header`.
fn pe_file_at(header: usize, bits: u32, signed: bool) -> Vec<u8> {
    let mut file = vec![0; header + 0x200];
    let mut put = |at: usize, bytes: &[u8]| {
        file[at..at + bytes.len()].copy_from_slice(bytes);
    };
    let optional = header + 24;
    let (magic, count_at): (u16, usize) = if bits == 64 {
        (0x20b, optional + 108)
    } else {
        (0x10b, optional + 92)
    };
    let offset = u32::try_from(header).expect("a small offset");
    put(0, b"MZ");
    put(0x3c, &offset.to_le_bytes());
    put(header, b"PE\0\0");
    put(optional, &magic.to_le_bytes());
    put(count_at, &16_u32.to_le_bytes());
    if signed {
        // The fifth directory: where the certificates are, and their size.
        put(count_at + 4 + 32, &0x400_u32.to_le_bytes());
        put(count_at + 4 + 36, &0x1f08_u32.to_le_bytes());
    }
    file
}

/// Returns what [`is_signed`] finds in a file that holds `bytes`, named by
/// `test`, whose own file it is.
fn found(test: &str, bytes: &[u8]) -> anyhow::Result<Option<bool>> {
    let dir = temp(test);
    std::fs::create_dir_all(&dir).expect("made");
    let file = dir.join("file");
    std::fs::write(&file, bytes).expect("written");
    let found = is_signed(&file);
    let _ = std::fs::remove_dir_all(&dir);
    found
}

#[test]
fn a_file_is_signed_when_its_certificate_table_has_a_size() {
    for bits in [32, 64] {
        // The second header starts past the first 64 KiB, after a long DOS
        // program.
        for header in [HEADER, 0x1_6000] {
            for signed in [true, false] {
                let file = pe_file_at(header, bits, signed);
                let found = found("is-signed", &file).expect("read");
                assert_eq!(found, Some(signed), "{bits} bits at {header:#x}");
            }
        }
    }
}

#[test]
fn a_header_with_no_certificate_table_holds_no_signature() {
    let mut file = pe_file(64, true);
    // The header then counts four directories, and the table is the fifth.
    file[HEADER + 24 + 108] = 4;
    assert_eq!(found("no-table", &file).expect("read"), Some(false));
}

#[test]
fn a_file_that_is_no_program_is_neither_signed_nor_unsigned() {
    for text in [
        &b"MZ"[..],
        b"RIFF",
        b"",
        &[b"MZ".as_slice(), &[b' '; 90]].concat(),
    ] {
        assert_eq!(found("not-a-program", text).expect("read"), None);
    }
}

#[test]
fn a_program_whose_header_is_cut_short_is_an_error() {
    let mut file = pe_file(64, false);
    file.truncate(HEADER + 40);
    assert!(found("cut-short", &file).is_err());
}
