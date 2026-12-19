//! The frame sizes in an ELF object that the compiler wrote with
//! `-Z emit-stack-sizes`, read before the object is linked.
//!
//! Each function has an entry in a `.stack_sizes` section, which is the
//! function's address, eight bytes, and its frame's size, an unsigned LEB128.
//! The compiler writes a `.stack_sizes` section for each function's section,
//! or one for the object when its functions share a section. The object isn't
//! linked, so each address is a relocation, against the function's symbol or
//! against its section with the function's offset as the addend. So each
//! entry's function is the function symbol at the place that the entry's
//! relocation names.

use std::collections::HashMap;

/// A section's type that holds the symbol table.
const SHT_SYMTAB: u32 = 2;
/// A section's type that holds relocations with addends.
const SHT_RELA: u32 = 4;
/// A section's type that holds relocations whose addends are in the section
/// that they relocate.
const SHT_REL: u32 = 9;
/// A section's type that takes no room in the file.
const SHT_NOBITS: u32 = 8;
/// A section's type that holds the section index of each symbol whose index
/// doesn't fit its 16 bits.
const SHT_SYMTAB_SHNDX: u32 = 18;
/// A symbol's type for a function.
const STT_FUNC: u8 = 2;
/// The section index of a symbol whose index is in `SHT_SYMTAB_SHNDX`.
const SHN_XINDEX: u16 = 0xffff;

/// One section of the object.
struct Section<'a> {
    name: &'a str,
    kind: u32,
    link: u32,
    info: u32,
    data: &'a [u8],
}

/// One symbol: its name, its type and where it is.
struct Symbol<'a> {
    name: &'a str,
    kind: u8,
    section: u32,
    value: u64,
}

/// Returns the frame size of each function in `object`, a relocatable ELF
/// object for a 64-bit little-endian target, by the function's symbol.
///
/// # Errors
///
/// Returns why `object` can't be read, such as when it isn't such an object,
/// has no `.stack_sizes` section, has an entry that names no function, or has
/// a header that points past its end.
pub(crate) fn stack_sizes(object: &[u8]) -> Result<Vec<(String, u64)>, String> {
    let sections = sections(object)?;
    let symbols = symbols(&sections)?;
    // Of two function symbols at one place, the first in the table names the
    // function.
    let mut functions: HashMap<(u32, u64), &str> = HashMap::new();
    for symbol in symbols.iter().filter(|symbol| symbol.kind == STT_FUNC) {
        functions
            .entry((symbol.section, symbol.value))
            .or_insert(symbol.name);
    }
    let mut sizes = Vec::new();
    let mut read_any = false;
    for (index, section) in sections.iter().enumerate() {
        if section.name != ".stack_sizes" {
            continue;
        }
        read_any = true;
        if sections
            .iter()
            .any(|other| other.kind == SHT_REL && other.info as usize == index)
        {
            return Err(
                "the stack sizes' relocations are SHT_REL, and the reader reads only \
                 SHT_RELA, which x86_64 uses"
                    .into(),
            );
        }
        let mut targets: HashMap<u64, (u32, u64)> = HashMap::new();
        for relocations in &sections {
            if relocations.kind != SHT_RELA || relocations.info as usize != index {
                continue;
            }
            for entry in relocations.data.as_chunks::<24>().0 {
                let offset = u64_at(entry, 0)?;
                let symbol = u64_at(entry, 8)? >> 32;
                let addend = u64_at(entry, 16)?;
                let symbol = usize::try_from(symbol)
                    .ok()
                    .and_then(|symbol| symbols.get(symbol))
                    .ok_or("a relocation names a symbol that isn't in the table")?;
                let place = symbol.value.wrapping_add(addend);
                targets.insert(offset, (symbol.section, place));
            }
        }
        let mut offset = 0;
        while offset < section.data.len() {
            let target = targets.get(&(offset as u64)).ok_or_else(|| {
                format!(
                    "the stack size at {offset:#x} has no relocation, so its function is unknown"
                )
            })?;
            let function = functions.get(target).ok_or_else(|| {
                format!("the stack size at {offset:#x} points at no function symbol")
            })?;
            let (size, read) = uleb128(section.data.get(offset + 8..).unwrap_or_default())?;
            sizes.push(((*function).to_owned(), size));
            offset += 8 + read;
        }
    }
    if !read_any {
        return Err(
            "the object has no `.stack_sizes` section, so it wasn't built with \
             `-Z emit-stack-sizes`"
                .into(),
        );
    }
    Ok(sizes)
}

/// Returns the sections of `object`, after checking that it is a
/// relocatable ELF object for a 64-bit little-endian target.
fn sections(object: &[u8]) -> Result<Vec<Section<'_>>, String> {
    if object.get(..4) != Some(b"\x7fELF".as_slice()) {
        return Err("not an ELF object".into());
    }
    if object.get(4..6) != Some([2, 1].as_slice()) {
        return Err("not a 64-bit little-endian ELF object".into());
    }
    if u16_at(object, 0x10)? != 1 {
        return Err("not a relocatable ELF object, so it was linked".into());
    }
    let table = usize_of(u64_at(object, 0x28)?)?;
    if u16_at(object, 0x3a)? != 64 {
        return Err("an ELF section header that isn't 64 bytes".into());
    }
    let header = |index: usize| -> Result<&[u8], String> {
        index
            .checked_mul(64)
            .and_then(|at| at.checked_add(table))
            .and_then(|start| slice_at(object, start, 64))
            .ok_or_else(|| "a section header past the end of the object".into())
    };
    // An object of 0xff00 sections or more keeps the count and the index of
    // the section names in the first header.
    let mut count = usize::from(u16_at(object, 0x3c)?);
    if count == 0 {
        count = usize_of(u64_at(header(0)?, 32)?)?;
    }
    // Each header takes 64 bytes of the object, so a larger count is wrong,
    // and room for it couldn't be reserved.
    if count > object.len() / 64 {
        return Err("more section headers than the object has room for".into());
    }
    let mut names = usize::from(u16_at(object, 0x3e)?);
    if names == usize::from(SHN_XINDEX) {
        names = u32_at(header(0)?, 40)? as usize;
    }
    let mut sections = Vec::with_capacity(count);
    let mut name_offsets = Vec::with_capacity(count);
    for index in 0..count {
        let header = header(index)?;
        let kind = u32_at(header, 4)?;
        let data = if kind == SHT_NOBITS {
            &[]
        } else {
            let start = usize_of(u64_at(header, 24)?)?;
            let size = usize_of(u64_at(header, 32)?)?;
            slice_at(object, start, size).ok_or("a section past the end of the object")?
        };
        name_offsets.push(u32_at(header, 0)? as usize);
        sections.push(Section {
            name: "",
            kind,
            link: u32_at(header, 40)?,
            info: u32_at(header, 44)?,
            data,
        });
    }
    let strings = sections
        .get(names)
        .ok_or("no section holds the sections' names")?
        .data;
    for (section, offset) in sections.iter_mut().zip(name_offsets) {
        section.name = string_at(strings, offset)?;
    }
    Ok(sections)
}

/// Returns the symbols of the object's symbol table, in its order.
fn symbols<'a>(sections: &[Section<'a>]) -> Result<Vec<Symbol<'a>>, String> {
    let (index, table) = sections
        .iter()
        .enumerate()
        .find(|(_, section)| section.kind == SHT_SYMTAB)
        .ok_or("the object has no symbol table")?;
    let names = sections
        .get(table.link as usize)
        .ok_or("no section holds the symbols' names")?
        .data;
    let wide = sections
        .iter()
        .find(|section| section.kind == SHT_SYMTAB_SHNDX && section.link as usize == index)
        .map(|section| section.data);
    let mut symbols = Vec::with_capacity(table.data.len() / 24);
    for (number, entry) in table.data.as_chunks::<24>().0.iter().enumerate() {
        let mut section = u32::from(u16_at(entry, 6)?);
        if section == u32::from(SHN_XINDEX) {
            let at = number
                .checked_mul(4)
                .ok_or("a symbol's section index is missing")?;
            section = u32_at(wide.ok_or("a symbol's section index is missing")?, at)?;
        }
        symbols.push(Symbol {
            name: string_at(names, u32_at(entry, 0)? as usize)?,
            kind: entry.get(4).ok_or("a short symbol")? & 0xf,
            section,
            value: u64_at(entry, 8)?,
        });
    }
    Ok(symbols)
}

/// Returns the unsigned LEB128 at the start of `bytes`, and how many bytes
/// it takes.
fn uleb128(bytes: &[u8]) -> Result<(u64, usize), String> {
    let mut value = 0_u64;
    for (index, byte) in bytes.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok((value, index + 1));
        }
    }
    Err("a stack size that doesn't end".into())
}

/// Returns the NUL-terminated string at `offset` in `strings`.
fn string_at(strings: &[u8], offset: usize) -> Result<&str, String> {
    let rest = strings
        .get(offset..)
        .ok_or("a name past its string table")?;
    let end = rest
        .iter()
        .position(|&byte| byte == 0)
        .ok_or("a name that doesn't end")?;
    std::str::from_utf8(&rest[..end]).map_err(|_| "a name that isn't UTF-8".into())
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, String> {
    Ok(u16::from_le_bytes(array_at(bytes, at)?))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(array_at(bytes, at)?))
}

fn u64_at(bytes: &[u8], at: usize) -> Result<u64, String> {
    Ok(u64::from_le_bytes(array_at(bytes, at)?))
}

fn array_at<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], String> {
    slice_at(bytes, at, N)
        .and_then(|slice| slice.try_into().ok())
        .ok_or_else(|| "a field past the end of the object".into())
}

/// Returns the `len` bytes at `start` in `bytes`, or `None` when they run
/// past its end, or past the largest address.
fn slice_at(bytes: &[u8], start: usize, len: usize) -> Option<&[u8]> {
    bytes.get(start..start.checked_add(len)?)
}

fn usize_of(value: u64) -> Result<usize, String> {
    usize::try_from(value).map_err(|_| "an offset too large for this system".into())
}
