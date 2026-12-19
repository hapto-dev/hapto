//! The frame check reads each function's frame from an object's
//! `.stack_sizes` sections, refuses an object that it can't read without a
//! panic, checks the frames of a guard test against their budgets, and exits
//! with a code that says what it found.

use std::io::Write as _;
use std::process::{Command, Stdio};

use xtask::frames::{
    CODE_FLAGS, Checked, EXCEPTIONS, Exception, Frame, GUARDS, Guard, LOCALS, OBJECT_FLAGS,
    Watched, check, frames, is_nightly, matches, owner, tally, unused,
};

/// A symbol's type for a function, and for a section.
const FUNCTION: u8 = 2;
const SECTION: u8 = 3;

/// The types of the sections that the objects hold.
const PROGBITS: u32 = 1;
const SYMTAB: u32 = 2;
const STRTAB: u32 = 3;
const RELA: u32 = 4;
const REL: u32 = 9;

/// A function in a test's object.
struct Function {
    symbol: &'static str,
    size: u64,
    /// The text section that holds it, from 0, and its offset there.
    text: u16,
    offset: u64,
    /// Whether its stack size's relocation names its text section's symbol,
    /// with the function's offset as the addend, or the function's own
    /// symbol.
    through_section: bool,
    /// The `.stack_sizes` section that holds its entry, from 0.
    sizes: usize,
}

impl Function {
    /// A function at the start of text section `text`, whose entry is in the
    /// first `.stack_sizes` section and names the text section.
    fn new(symbol: &'static str, size: u64, text: u16) -> Self {
        Function {
            symbol,
            size,
            text,
            offset: 0,
            through_section: true,
            sizes: 0,
        }
    }
}

/// How an object's stack sizes are relocated.
#[derive(Clone, Copy, PartialEq)]
enum Relocations {
    /// With their addends in the relocations, as `x86_64` does.
    Rela,
    /// With their addends in the section that they relocate.
    Rel,
    /// Not at all.
    None,
}

/// Returns a relocatable ELF object for `x86_64` with `texts` text sections
/// and a section symbol for each. It has a function symbol for each of
/// `functions`, and then one for each of `aliases`, given by its name, its
/// text section and its offset there. Each function has a `.stack_sizes`
/// entry, whose address is relocated as `relocations` says, and each
/// `.stack_sizes` section has a relocation section of its own.
fn object(
    texts: u16,
    functions: &[Function],
    aliases: &[(&str, u16, u64)],
    relocations: Relocations,
) -> Vec<u8> {
    let mut names = vec![0_u8];
    let mut name = |text: &str| -> u32 {
        let at = names.len() as u32;
        names.extend_from_slice(text.as_bytes());
        names.push(0);
        at
    };
    let [
        shstrtab,
        strtab,
        symtab,
        text_name,
        sizes_name,
        rela_name,
        rel_name,
    ] = [
        ".shstrtab",
        ".strtab",
        ".symtab",
        ".text",
        ".stack_sizes",
        ".rela.stack_sizes",
        ".rel.stack_sizes",
    ]
    .map(&mut name);
    let section_names = names.clone();

    // The symbols: one for each text section, then one for each function and
    // each alias.
    let mut strings = vec![0_u8];
    let mut symbols = vec![0_u8; 24];
    for index in 0..texts {
        symbols.extend(symbol(0, SECTION, 4 + index, 0));
    }
    let named = functions
        .iter()
        .map(|function| (function.symbol, function.text, function.offset))
        .chain(aliases.iter().copied());
    for (function, text, offset) in named {
        let at = strings.len() as u32;
        strings.extend_from_slice(function.as_bytes());
        strings.push(0);
        symbols.extend(symbol(at, FUNCTION, 4 + text, offset));
    }

    // The entries and their relocations, in each `.stack_sizes` section.
    let count = functions.iter().map(|f| f.sizes + 1).max().unwrap_or(1);
    let mut entries = vec![Vec::new(); count];
    let mut relocated = vec![Vec::new(); count];
    for (index, function) in functions.iter().enumerate() {
        let entries = &mut entries[function.sizes];
        let (target, addend) = if function.through_section {
            (1 + u64::from(function.text), function.offset)
        } else {
            (1 + u64::from(texts) + index as u64, 0)
        };
        // R_X86_64_64 at the entry's address.
        let relocation = &mut relocated[function.sizes];
        relocation.extend((entries.len() as u64).to_le_bytes());
        relocation.extend(((target << 32) | 1).to_le_bytes());
        if relocations == Relocations::Rela {
            relocation.extend(addend.to_le_bytes());
        }
        entries.extend(addend.to_le_bytes());
        entries.extend(uleb128(function.size));
    }

    // Each section: its name, type, link, info and data.
    let mut sections: Vec<(u32, u32, u32, u32, Vec<u8>)> = vec![
        (0, 0, 0, 0, Vec::new()),
        (shstrtab, STRTAB, 0, 0, section_names),
        (strtab, STRTAB, 0, 0, strings),
        (symtab, SYMTAB, 2, 1, symbols),
    ];
    for _ in 0..texts {
        sections.push((text_name, PROGBITS, 0, 0, vec![0xc3; 0x80]));
    }
    for (entries, relocated) in entries.into_iter().zip(relocated) {
        let sizes = sections.len() as u32;
        sections.push((sizes_name, PROGBITS, 0, 0, entries));
        match relocations {
            Relocations::Rela => sections.push((rela_name, RELA, 3, sizes, relocated)),
            Relocations::Rel => sections.push((rel_name, REL, 3, sizes, relocated)),
            Relocations::None => {}
        }
    }
    file(&sections)
}

/// Returns an object that holds `sections`, each given by its name's offset,
/// its type, its link, its info and its data, after an ELF header.
fn file(sections: &[(u32, u32, u32, u32, Vec<u8>)]) -> Vec<u8> {
    let mut file = vec![0_u8; 64];
    let mut headers = Vec::new();
    for (name, kind, link, info, data) in sections {
        let offset = file.len() as u64;
        file.extend(data);
        let entry_size: u64 = match *kind {
            SYMTAB | RELA => 24,
            REL => 16,
            _ => 0,
        };
        headers.extend(name.to_le_bytes());
        headers.extend(kind.to_le_bytes());
        headers.extend(0_u64.to_le_bytes());
        headers.extend(0_u64.to_le_bytes());
        headers.extend(offset.to_le_bytes());
        headers.extend((data.len() as u64).to_le_bytes());
        headers.extend(link.to_le_bytes());
        headers.extend(info.to_le_bytes());
        headers.extend(1_u64.to_le_bytes());
        headers.extend(entry_size.to_le_bytes());
    }
    let table = file.len() as u64;
    file.extend(headers);
    header(&mut file, table, sections.len() as u16);
    file
}

/// Writes an ELF header for a relocatable `x86_64` object at the start of
/// `file`, with `count` section headers at `table`.
fn header(file: &mut [u8], table: u64, count: u16) {
    file[..16].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    file[0x10..0x12].copy_from_slice(&1_u16.to_le_bytes());
    file[0x12..0x14].copy_from_slice(&62_u16.to_le_bytes());
    file[0x14..0x18].copy_from_slice(&1_u32.to_le_bytes());
    file[0x28..0x30].copy_from_slice(&table.to_le_bytes());
    file[0x34..0x36].copy_from_slice(&64_u16.to_le_bytes());
    file[0x3a..0x3c].copy_from_slice(&64_u16.to_le_bytes());
    file[0x3c..0x3e].copy_from_slice(&count.to_le_bytes());
    file[0x3e..0x40].copy_from_slice(&1_u16.to_le_bytes());
}

/// Returns a symbol table entry, global, at `offset` in section `section`.
fn symbol(name: u32, kind: u8, section: u16, offset: u64) -> Vec<u8> {
    let mut entry = Vec::with_capacity(24);
    entry.extend(name.to_le_bytes());
    entry.push(0x10 | kind);
    entry.push(0);
    entry.extend(section.to_le_bytes());
    entry.extend(offset.to_le_bytes());
    entry.extend(0_u64.to_le_bytes());
    entry
}

fn uleb128(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}

/// Returns the name and the size of each of `frames`.
fn named(frames: &[Frame]) -> Vec<(&str, u64)> {
    frames
        .iter()
        .map(|frame| (frame.function.as_str(), frame.size))
        .collect()
}

#[test]
fn each_entry_names_its_function_through_its_section_or_its_own_symbol() {
    let functions = [
        Function::new("_RNvC7mycrate4tick", 1_048_808, 0),
        Function {
            through_section: false,
            ..Function::new("_RNvC7mycrate4with", 88, 1)
        },
        Function::new("not_rust", 0, 2),
    ];
    let read = frames(&object(3, &functions, &[], Relocations::Rela)).expect("a readable object");
    let expected = [
        ("mycrate::tick", 1_048_808, Some("mycrate")),
        ("mycrate::with", 88, Some("mycrate")),
        ("not_rust", 0, None),
    ]
    .map(|(function, size, owner)| Frame {
        function: function.to_owned(),
        size,
        owner: owner.map(str::to_owned),
    });
    assert_eq!(read, expected);
}

/// Without a section for each function, the compiler names each function
/// through the section that they share, with the function's offset in it as
/// the relocation's addend.
#[test]
fn functions_that_share_a_section_are_named_through_its_symbol_and_their_offsets() {
    let functions = [
        Function::new("first", 8, 0),
        Function {
            offset: 0x40,
            ..Function::new("second", 16, 0)
        },
    ];
    let read = frames(&object(1, &functions, &[], Relocations::Rela)).expect("a readable object");
    assert_eq!(named(&read), [("first", 8), ("second", 16)]);
}

/// With a section for each function, as the guard tests are built, the
/// compiler writes a `.stack_sizes` section for each, with relocations of its
/// own.
#[test]
fn each_stack_sizes_section_is_read_with_its_own_relocations() {
    let functions = [
        Function::new("first", 8, 0),
        Function {
            sizes: 1,
            ..Function::new("second", 16, 1)
        },
        Function {
            sizes: 2,
            through_section: false,
            ..Function::new("third", 24, 2)
        },
    ];
    let read = frames(&object(3, &functions, &[], Relocations::Rela)).expect("a readable object");
    assert_eq!(named(&read), [("first", 8), ("second", 16), ("third", 24)]);
}

#[test]
fn a_second_symbol_at_a_function_s_place_doesn_t_rename_it() {
    let functions = [Function::new("function", 8, 0)];
    let alias = [("alias", 0, 0)];
    let read = frames(&object(1, &functions, &alias, Relocations::Rela)).expect("readable");
    assert_eq!(named(&read), [("function", 8)]);
}

#[test]
fn an_object_that_it_cant_read_is_refused() {
    let one = [Function::new("f", 8, 0)];
    let refused = |bytes: &[u8], why: &str| {
        let error = frames(bytes).expect_err("refused");
        assert!(error.contains(why), "{error}");
    };
    refused(b"MZ\x90\0", "not an ELF object");
    let mut linked = object(1, &one, &[], Relocations::Rela);
    linked[0x10] = 2;
    refused(&linked, "was linked");
    // An entry whose function no relocation names.
    refused(
        &object(1, &one, &[], Relocations::None),
        "has no relocation",
    );
    // Relocations of the type that keeps its addends in the section, which
    // x86_64 doesn't use.
    refused(
        &object(1, &one, &[], Relocations::Rel),
        "reads only SHT_RELA",
    );
    // An object built without `-Z emit-stack-sizes`, whose section of that
    // name is renamed.
    let mut bare = object(1, &one, &[], Relocations::Rela);
    let at = bare
        .windows(13)
        .position(|name| name == b".stack_sizes\0")
        .expect("the section's name");
    bare[at + 11] = b'z';
    refused(&bare, "no `.stack_sizes` section");
    let mut cut = object(1, &one, &[], Relocations::Rela);
    cut.truncate(cut.len() - 1);
    refused(&cut, "past the end");
}

/// Returns an object of `count` section headers at `table`, which are
/// `headers` and then the object's end.
fn headers(table: u64, count: u16, headers: &[[u8; 64]]) -> Vec<u8> {
    let mut file = vec![0_u8; 64];
    header(&mut file, table, count);
    for header in headers {
        file.extend(header);
    }
    file
}

/// Returns a section header with `size` at its offset 32 and, unless it is
/// `None`, `offset` at its offset 24.
fn section(offset: Option<u64>, size: u64) -> [u8; 64] {
    let mut header = [0_u8; 64];
    header[4..8].copy_from_slice(&PROGBITS.to_le_bytes());
    if let Some(offset) = offset {
        header[24..32].copy_from_slice(&offset.to_le_bytes());
    }
    header[32..40].copy_from_slice(&size.to_le_bytes());
    header
}

#[test]
fn a_header_that_points_past_the_end_is_refused_without_a_panic() {
    let refused = |bytes: &[u8], why: &str| {
        let error = frames(bytes).expect_err("refused");
        assert!(error.contains(why), "{error}");
    };
    // A table of section headers that ends past the largest address.
    refused(&headers(u64::MAX - 8, 1, &[]), "past the end");
    // A section whose end is past the largest address.
    refused(
        &headers(64, 1, &[section(Some(u64::MAX - 4), 16)]),
        "past the end",
    );
    // A count of sections, kept in the first header, with no room for them.
    refused(
        &headers(64, 0, &[section(None, 1 << 58)]),
        "more section headers than the object has room for",
    );
    // A table of names that is no section.
    let mut names = headers(64, 1, &[section(Some(0), 0)]);
    names[0x3e..0x40].copy_from_slice(&7_u16.to_le_bytes());
    refused(&names, "no section holds the sections' names");
}

/// A value of 1 MiB that Hapto takes by reference, and one of 16 KiB that a
/// frame may hold once.
static VALUES: [Watched; 2] = [
    Watched {
        name: "tests::Large",
        size: 1 << 20,
        copies: 0,
    },
    Watched {
        name: "[u32; 4096]",
        size: 16 << 10,
        copies: 1,
    },
];

/// A guard test whose crate is `tests`.
static GUARD: Guard = Guard {
    package: "hapto-tests",
    test: "tests",
    values: &VALUES,
};

static EXCEPTION: [Exception; 1] = [Exception {
    functions: "hapto_bridge::decoded::<*>",
    copies: 3,
    why: "a test's",
}];

/// Returns the frame of `function` with no owner, as a generic function has
/// none.
fn frame(function: &str, size: u64) -> Frame {
    Frame {
        function: function.to_owned(),
        size,
        owner: None,
    }
}

/// Returns the functions among `checked` that are over their budget.
fn over(checked: &[Checked]) -> Vec<&str> {
    checked
        .iter()
        .filter(|frame| frame.is_over())
        .map(|frame| frame.function.as_str())
        .collect()
}

#[test]
fn a_frame_with_room_for_more_copies_than_it_may_hold_is_over_its_budget() {
    let frames = [
        frame("<hapto_params::Live<tests::Large>>::tick", LOCALS + 1),
        frame("<hapto_params::Live<tests::Large>>::with", LOCALS),
        frame(
            "<hapto_params::Value<[u32; 4096]>>::set",
            (16 << 10) + LOCALS,
        ),
        frame("<hapto_params::Value<[u32; 4096]>>::read", (32 << 10) + 8),
    ];
    let mut used = [false];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut used);
    assert_eq!(checked.len(), 4);
    assert_eq!(
        over(&checked),
        [
            "<hapto_params::Live<tests::Large>>::tick",
            "<hapto_params::Value<[u32; 4096]>>::read"
        ]
    );
    assert_eq!(used, [false]);
}

#[test]
fn a_function_is_checked_for_each_value_whose_whole_type_its_name_holds() {
    let frames = [
        // The standard library's, instantiated with the value alone.
        frame("core::ptr::drop_in_place::<tests::Large>", 1 << 20),
        // Types whose names start or end with the watched one's.
        frame("core::ptr::drop_in_place::<tests::LargeView>", 1 << 20),
        frame("core::ptr::drop_in_place::<mytests::Large>", 1 << 20),
        frame("core::ptr::drop_in_place::<other::tests::Large>", 1 << 20),
        frame("<hapto_params::Value<[u32; 4096]>>::set", 8),
    ];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut [false]);
    assert_eq!(over(&checked), ["core::ptr::drop_in_place::<tests::Large>"]);
    assert_eq!(checked.len(), 2);
}

#[test]
fn the_test_s_own_functions_that_aren_t_generic_aren_t_checked() {
    let own = Frame {
        owner: Some("tests".into()),
        ..frame("<tests::Large as core::default::Default>::default", 1 << 20)
    };
    let frames = [
        own,
        // A trait's provided method, which belongs to the trait's crate, and
        // a generic function of the test's.
        frame("<tests::Large as core::clone::Clone>::clone_from", 1 << 20),
        frame("tests::helper::<tests::Large>", 1 << 20),
    ];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut [false]);
    assert_eq!(
        over(&checked),
        [
            "<tests::Large as core::clone::Clone>::clone_from",
            "tests::helper::<tests::Large>"
        ]
    );
}

#[test]
fn a_function_of_hapto_s_that_holds_none_of_the_values_may_take_its_locals() {
    let frames = [
        frame("hapto_params::live::finite_all::<4096>", LOCALS + 1),
        frame("<hapto_params::Live<f32>>::tick", LOCALS),
        frame(
            "<<hapto_bridge::Message as serde::Deserialize>::deserialize::Visitor>::visit_map",
            2 * LOCALS,
        ),
        // Not Hapto's, and named by an exception.
        frame(
            "core::array::from_fn::<f32, 4096, hapto_params::F>",
            16 << 10,
        ),
        frame("hapto_bridge::decoded::<f32>", 1 << 20),
    ];
    let mut used = [false];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut used);
    assert_eq!(
        over(&checked),
        [
            "hapto_params::live::finite_all::<4096>",
            "<<hapto_bridge::Message as serde::Deserialize>::deserialize::Visitor>::visit_map"
        ]
    );
    assert_eq!(checked.len(), 3);
    assert!(checked.iter().all(|frame| frame.value.is_none()));
    assert_eq!(used, [true]);
}

#[test]
fn an_exception_allows_its_copies_and_is_marked_used() {
    let frames = [
        frame("hapto_bridge::decoded::<tests::Large>", (3 << 20) + LOCALS),
        frame("hapto_bridge::decoded::<[u32; 4096]>", (64 << 10) + 8),
    ];
    let mut used = [false];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut used);
    assert_eq!(over(&checked), ["hapto_bridge::decoded::<[u32; 4096]>"]);
    assert_eq!(used, [true]);
}

#[test]
fn the_tally_counts_and_reports_each_frame_over_its_budget() {
    let frames = [
        frame("<hapto_params::Live<tests::Large>>::tick", 1 << 20),
        frame("<hapto_params::Live<tests::Large>>::with", 8),
        frame("<hapto_params::Value<[u32; 4096]>>::set", 64 << 10),
        frame("hapto_params::finite_all::<4096>", 16 << 10),
    ];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut [false]);
    let mut report = String::new();
    let found = tally(&GUARD, &checked, &mut report).expect("both found");
    assert_eq!(found, 3, "{report}");
    for line in [
        "hapto-tests --test tests\n",
        "  tests::Large: 2 functions, the largest frame 1048576 bytes",
        "  OVER: <hapto_params::Live<tests::Large>>::tick has a frame of 1048576 bytes, \
         and may take 4096 for `tests::Large`\n",
        "  OVER: <hapto_params::Value<[u32; 4096]>>::set has a frame of 65536 bytes, and \
         may take 20480 for `[u32; 4096]`\n",
        "  OVER: hapto_params::finite_all::<4096> has a frame of 16384 bytes, and may \
         take 4096 as a function of Hapto's for none of the test's values\n",
    ] {
        assert!(report.contains(line), "{line} isn't in {report}");
    }
}

#[test]
fn a_value_that_no_function_of_hapto_s_is_instantiated_for_fails_after_the_report() {
    let frames = [
        frame("<hapto_params::Live<tests::Large>>::tick", 1 << 20),
        // The standard library's alone.
        frame("core::ptr::drop_in_place::<[u32; 4096]>", 8),
    ];
    let checked = check(&frames, &GUARD, &EXCEPTION, &mut [false]);
    let mut report = String::new();
    let error = tally(&GUARD, &checked, &mut report).expect_err("one is missing");
    assert!(error.contains("`[u32; 4096]`"), "{error}");
    assert!(report.contains("OVER: <hapto_params::Live<tests::Large>>::tick"));
}

#[test]
fn an_exception_that_matched_no_function_fails_the_check() {
    let two = [
        Exception {
            functions: "first",
            copies: 1,
            why: "a test's",
        },
        Exception {
            functions: "second::<*>",
            copies: 1,
            why: "a test's",
        },
    ];
    assert_eq!(unused(&two, &[true, true]), Ok(()));
    let error = unused(&two, &[true, false]).expect_err("the second is unused");
    assert!(error.contains("`second::<*>`"), "{error}");
}

#[test]
fn a_pattern_matches_a_whole_name_where_each_star_stands_for_any_text() {
    let merge = "<hapto_params::live::LiveWriter<[f32; 4096]>>::merge::<tests::f>";
    assert!(matches(
        "<hapto_params::live::LiveWriter<*>>::merge::<*>",
        merge
    ));
    assert!(matches("*::merge::<*>", merge));
    assert!(matches(merge, merge));
    assert!(!matches(
        "<hapto_params::live::LiveWriter<*>>::merge",
        merge
    ));
    assert!(!matches("hapto_params::*", merge));
    assert!(!matches("a*a", "a"));
    assert!(matches("a*", "a"));
}

/// Symbols from the host's guard test, `values`, as the check builds it.
#[test]
fn a_function_s_owner_is_its_crate_only_when_it_isn_t_generic() {
    let values = Some("values".to_owned());
    for (symbol, crate_name) in [
        // `<values::KeyView as core::default::Default>::default`, the test's
        // impl of a trait.
        (
            "_RNvXs8_Cs4TkNtmFx0U1_6valuesNtB5_7KeyViewNtNtCsf4D1KrMFDZ7_4core7default7Default\
             7default",
            &values,
        ),
        // `<values::Plain>::ping`, a method of the test's own impl.
        ("_RNvMss_Cs4TkNtmFx0U1_6valuesNtB5_5Plain4ping", &values),
        // `values::main` and a closure in a test.
        ("_RNvCs4TkNtmFx0U1_6values4main", &values),
        (
            "_RNCNvCs4TkNtmFx0U1_6values42an_editor_that_binds_another_struct_panics0B3_",
            &values,
        ),
        // `<values::KeyView as core::cmp::PartialEq>::ne`, a provided method
        // of the standard library's trait.
        (
            "_RNvYNtCs4TkNtmFx0U1_6values7KeyViewNtNtCsf4D1KrMFDZ7_4core3cmp9PartialEq2neB4_",
            &None,
        ),
        // `values::short_names::keys::<values::short_names::T>`.
        (
            "_RINvNtCs4TkNtmFx0U1_6values11short_names4keysNtB2_1TEB4_",
            &None,
        ),
        // `<values::Viewing as hapto_host::values::private::MakeFields<
        // hapto_params::set::ParamSet>>::make`, which the derive writes in
        // the test, of a trait with a generic argument.
        (
            "_RNvXsX_Cs4TkNtmFx0U1_6valuesNtB5_7ViewingINtNtNtCs3XZiHRQotBy_10hapto_host6values\
             7private10MakeFieldsNtNtCsheDhsIqU4tH_12hapto_params3set8ParamSetE4makeB5_",
            &None,
        ),
        // A legacy symbol, and one that isn't Rust's.
        ("_ZN4core3ptr13drop_in_place17h0123456789abcdefE", &None),
        ("memcpy", &None),
    ] {
        assert_eq!(&owner(symbol), crate_name, "{symbol}");
    }
}

#[test]
fn the_check_reads_a_debug_build_without_inlining_and_symbols_that_name_generics() {
    for (flag, why) in [
        (
            "-Copt-level=0",
            "a profile mustn't optimise the code that it reads",
        ),
        ("-Cdebug-assertions=on", "a debug build's code"),
        ("-Coverflow-checks=on", "a debug build's code"),
        (
            "-Zinline-llvm=no",
            "an inlined copy moves into its caller's frame",
        ),
        (
            "-Zinline-mir=no",
            "an inlined copy moves into its caller's frame",
        ),
        ("-Cdebuginfo=2", "line tables alone give smaller frames"),
    ] {
        assert!(CODE_FLAGS.contains(&flag), "{flag}: {why}");
    }
    for (flag, why) in [
        ("-Zemit-stack-sizes", "the frames"),
        ("-Zno-link", "no linker for the target"),
        ("-Ccodegen-units=1", "one object"),
        (
            "-Csymbol-mangling-version=v0",
            "names with their generic arguments",
        ),
    ] {
        assert!(OBJECT_FLAGS.contains(&flag), "{flag}: {why}");
    }
}

#[test]
fn a_nightly_is_told_from_another_compiler_by_its_version() {
    assert!(is_nightly("rustc 1.100.0-nightly (58cf8f9c3 2026-11-03)\n"));
    assert!(is_nightly("rustc 1.100.0-dev\n"));
    assert!(!is_nightly("rustc 1.99.1 (cad5e1a5b 2026-11-20)\n"));
    assert!(!is_nightly("rustc 1.100.0-beta.3 (0a1b2c3d4 2026-11-18)\n"));
    assert!(!is_nightly(""));
}

/// Runs the tool with `args`, `NIGHTLY` set to `nightly` and `stdin` on its
/// standard input, and returns its exit code and what it wrote to stderr.
fn xtask(args: &[&str], nightly: &str, stdin: &str) -> (Option<i32>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .env("NIGHTLY", nightly)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the tool runs");
    child
        .stdin
        .take()
        .expect("its stdin")
        .write_all(stdin.as_bytes())
        .expect("the tool reads its stdin");
    let output = child.wait_with_output().expect("the tool ends");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The tool exits 0 when a task finds nothing, 1 when it finds something,
/// such as a frame over its budget, and 2 when an error stops it. The frame
/// check needs a nightly to find anything, so a quicker task shows the first
/// two.
#[test]
fn the_tool_s_exit_code_says_whether_a_task_found_something_or_failed() {
    let file = xtask::root().join("xtask/src/main.rs");
    let file = file.to_str().expect("a path in UTF-8");
    assert_eq!(xtask(&["scan"], "nightly", file).0, Some(0));
    assert_eq!(
        xtask(&["wrap", "--markdown", "--max", "1"], "nightly", "").0,
        Some(1)
    );
    let (code, stderr) = xtask(&["frames", "more"], "nightly", "");
    assert_eq!(code, Some(2));
    assert!(stderr.contains("usage"), "{stderr}");
    let (code, stderr) = xtask(&["frames"], "no-such-toolchain-for-the-frame-check", "");
    assert_eq!(code, Some(2));
    assert!(stderr.contains("NIGHTLY"), "{stderr}");
}

#[test]
fn each_guard_test_and_exception_in_the_table_exists() {
    let root = xtask::root();
    for guard in GUARDS {
        let folder = guard.package.trim_start_matches("hapto-");
        let test = root.join(format!("crates/{folder}/tests/{}.rs", guard.test));
        assert!(
            test.is_file(),
            "{} has no test {}",
            guard.package,
            guard.test
        );
        assert!(!guard.values.is_empty(), "{} watches nothing", guard.test);
    }
    for exception in EXCEPTIONS {
        assert!(
            exception.copies > 0 && !exception.why.is_empty(),
            "{}",
            exception.functions
        );
    }
}
