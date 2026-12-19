//! The frame check reads each function's frame from an object's
//! `.stack_sizes` sections, refuses an object that it can't read, and checks
//! the frames of Hapto's functions for each value against their budgets.

use xtask::frames::{
    Checked, EXCEPTIONS, Exception, Frame, GUARDS, LOCALS, Watched, check, frames, matches,
};

/// A symbol's type for a function, and for a section.
const FUNCTION: u8 = 2;
const SECTION: u8 = 3;

/// A function in an object, its frame's size, and whether its stack size's
/// relocation names its section, as the compiler writes it, or the function
/// itself.
struct Function {
    symbol: &'static str,
    size: u64,
    through_section: bool,
}

/// Returns a relocatable ELF object for `x86_64`, laid out as the compiler
/// writes one with `-Z emit-stack-sizes`: each function in a section of its
/// own, and one `.stack_sizes` entry for each, whose address is a relocation.
/// With `relocated` false, the entries have no relocations.
fn object(functions: &[Function], relocated: bool) -> Vec<u8> {
    let mut names = vec![0_u8];
    let mut name = |text: &str| -> u32 {
        let at = names.len() as u32;
        names.extend_from_slice(text.as_bytes());
        names.push(0);
        at
    };
    let section_names: Vec<u32> = [".shstrtab", ".strtab", ".symtab"]
        .into_iter()
        .chain(functions.iter().map(|_| ".text.f"))
        .chain([".stack_sizes", ".rela.stack_sizes"])
        .map(&mut name)
        .collect();
    let section_names_table = names.clone();

    let mut strings = vec![0_u8];
    let mut symbols = vec![0_u8; 24];
    let mut entries = Vec::new();
    let mut relocations = Vec::new();
    for (index, function) in functions.iter().enumerate() {
        let text = 4 + index as u16;
        let symbol_name = strings.len() as u32;
        strings.extend_from_slice(function.symbol.as_bytes());
        strings.push(0);
        let section_symbol = (symbols.len() / 24) as u64;
        symbols.extend(symbol(0, SECTION, text));
        let function_symbol = (symbols.len() / 24) as u64;
        symbols.extend(symbol(symbol_name, FUNCTION, text));
        let target = if function.through_section {
            section_symbol
        } else {
            function_symbol
        };
        // R_X86_64_64 at the entry's address, with no addend.
        relocations.extend((entries.len() as u64).to_le_bytes());
        relocations.extend(((target << 32) | 1).to_le_bytes());
        relocations.extend(0_u64.to_le_bytes());
        entries.extend([0; 8]);
        entries.extend(uleb128(function.size));
    }

    // Each section: its name, type, link, info and data.
    let mut sections: Vec<(u32, u32, u32, u32, Vec<u8>)> = vec![
        (0, 0, 0, 0, Vec::new()),
        (section_names[0], 3, 0, 0, section_names_table),
        (section_names[1], 3, 0, 0, strings),
        (section_names[2], 2, 2, 1, symbols),
    ];
    for (index, _) in functions.iter().enumerate() {
        sections.push((section_names[3 + index], 1, 0, 0, vec![0xc3]));
    }
    let stack_sizes = sections.len() as u32;
    let count = section_names.len();
    sections.push((section_names[count - 2], 1, 0, 0, entries));
    if relocated {
        sections.push((section_names[count - 1], 4, 3, stack_sizes, relocations));
    }

    let mut file = vec![0_u8; 64];
    let mut headers = Vec::new();
    for (name, kind, link, info, data) in &sections {
        let offset = file.len() as u64;
        file.extend(data);
        headers.extend(name.to_le_bytes());
        headers.extend(kind.to_le_bytes());
        headers.extend(0_u64.to_le_bytes());
        headers.extend(0_u64.to_le_bytes());
        headers.extend(offset.to_le_bytes());
        headers.extend((data.len() as u64).to_le_bytes());
        headers.extend(link.to_le_bytes());
        headers.extend(info.to_le_bytes());
        headers.extend(1_u64.to_le_bytes());
        headers.extend(if *kind == 2 || *kind == 4 { 24_u64 } else { 0 }.to_le_bytes());
    }
    let table = file.len() as u64;
    file.extend(headers);
    file[..16].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
    file[0x10..0x12].copy_from_slice(&1_u16.to_le_bytes());
    file[0x12..0x14].copy_from_slice(&62_u16.to_le_bytes());
    file[0x14..0x18].copy_from_slice(&1_u32.to_le_bytes());
    file[0x28..0x30].copy_from_slice(&table.to_le_bytes());
    file[0x34..0x36].copy_from_slice(&64_u16.to_le_bytes());
    file[0x3a..0x3c].copy_from_slice(&64_u16.to_le_bytes());
    file[0x3c..0x3e].copy_from_slice(&(sections.len() as u16).to_le_bytes());
    file[0x3e..0x40].copy_from_slice(&1_u16.to_le_bytes());
    file
}

/// Returns a symbol table entry, global, at the start of section `section`.
fn symbol(name: u32, kind: u8, section: u16) -> Vec<u8> {
    let mut entry = Vec::with_capacity(24);
    entry.extend(name.to_le_bytes());
    entry.push(0x10 | kind);
    entry.push(0);
    entry.extend(section.to_le_bytes());
    entry.extend(0_u64.to_le_bytes());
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

#[test]
fn each_entry_names_its_function_through_its_section_or_its_own_symbol() {
    let functions = [
        Function {
            symbol: "_RNvC7mycrate4tick",
            size: 1_048_808,
            through_section: true,
        },
        Function {
            symbol: "_RNvC7mycrate4with",
            size: 88,
            through_section: false,
        },
        Function {
            symbol: "not_rust",
            size: 0,
            through_section: true,
        },
    ];
    let read = frames(&object(&functions, true)).expect("a readable object");
    let expected = [
        ("mycrate::tick", 1_048_808),
        ("mycrate::with", 88),
        ("not_rust", 0),
    ]
    .map(|(function, size)| Frame {
        function: function.to_owned(),
        size,
    });
    assert_eq!(read, expected);
}

#[test]
fn an_object_that_it_cant_read_is_refused() {
    let one = [Function {
        symbol: "f",
        size: 8,
        through_section: true,
    }];
    let refused = |bytes: &[u8], why: &str| {
        let error = frames(bytes).expect_err("refused");
        assert!(error.contains(why), "{error}");
    };
    refused(b"MZ\x90\0", "not an ELF object");
    let mut linked = object(&one, true);
    linked[0x10] = 2;
    refused(&linked, "was linked");
    // An entry whose function no relocation names.
    refused(&object(&one, false), "has no relocation");
    // An object built without `-Z emit-stack-sizes`, whose section of that
    // name is renamed.
    let mut bare = object(&one, true);
    let at = bare
        .windows(13)
        .position(|name| name == b".stack_sizes\0")
        .expect("the section's name");
    bare[at + 11] = b'z';
    refused(&bare, "no `.stack_sizes` section");
    let mut cut = object(&one, true);
    cut.truncate(cut.len() - 1);
    refused(&cut, "past the end");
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

static EXCEPTION: [Exception; 1] = [Exception {
    functions: "hapto_bridge::decoded::<*>",
    copies: 3,
    why: "a test's",
}];

fn frame(function: &str, size: u64) -> Frame {
    Frame {
        function: function.to_owned(),
        size,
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
fn a_frame_of_hapto_s_with_room_for_more_copies_than_it_may_hold_is_over_its_budget() {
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
    let checked = check(&frames, &VALUES, &EXCEPTION, &mut used).expect("both found");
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
fn only_functions_whose_names_hold_a_hapto_crate_and_the_whole_type_are_checked() {
    let frames = [
        // The test's own, and the standard library's that it calls itself.
        frame("tests::build::{closure#0}", 2 << 20),
        frame("<alloc::sync::Arc<tests::Large>>::new", 1 << 20),
        // A type whose name starts with the watched one's, and a path that
        // only ends with a Hapto crate's name.
        frame("<hapto_params::Live<tests::LargeView>>::tick", 1 << 20),
        frame("<my_hapto_params::Live<tests::Large>>::tick", 1 << 20),
        // Hapto's, in the standard library's function.
        frame(
            "core::ptr::drop_in_place::<hapto_params::Live<tests::Large>>",
            1 << 20,
        ),
        frame("<hapto_params::Value<[u32; 4096]>>::set", 8),
    ];
    let checked = check(&frames, &VALUES, &EXCEPTION, &mut [false]).expect("both found");
    assert_eq!(
        over(&checked),
        ["core::ptr::drop_in_place::<hapto_params::Live<tests::Large>>"]
    );
    assert_eq!(checked.len(), 2);
}

#[test]
fn an_exception_allows_its_copies_and_is_marked_used() {
    let frames = [
        frame("hapto_bridge::decoded::<tests::Large>", (3 << 20) + LOCALS),
        frame("hapto_bridge::decoded::<[u32; 4096]>", (64 << 10) + 8),
    ];
    let mut used = [false];
    let checked = check(&frames, &VALUES, &EXCEPTION, &mut used).expect("both found");
    assert_eq!(over(&checked), ["hapto_bridge::decoded::<[u32; 4096]>"]);
    assert_eq!(used, [true]);
}

#[test]
fn a_value_that_no_function_of_hapto_s_is_instantiated_for_fails_the_check() {
    let frames = [
        frame("<hapto_params::Live<tests::Large>>::tick", 8),
        frame("tests::table::<[u32; 4096]>", 8),
    ];
    let error = check(&frames, &VALUES, &EXCEPTION, &mut [false]).expect_err("one is missing");
    assert!(error.contains("`[u32; 4096]`"), "{error}");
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
