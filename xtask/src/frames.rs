//! The frame check: `cargo xtask frames` builds the guard tests of large page
//! values without optimisation and fails if a function that Hapto
//! instantiates for one of their values has a stack frame with room for more
//! copies of the value than it may hold.
//!
//! A build without optimisation keeps every copy of a value in the frame of
//! the function that makes it. So a function that copies a value of 1 MiB has
//! a frame of 1 MiB or more, and one that only passes references has a frame
//! of a few hundred bytes. The guard tests run each path with such a value on
//! a small stack, and fail once the copies along a path add up past it. This
//! check reads each function's frame instead, so it also finds a single copy
//! that fits the tests' stack, and a copy on a path that the tests don't run.
//!
//! The compiler writes each function's frame size into a `.stack_sizes`
//! section when it is given `-Z emit-stack-sizes`, which needs a nightly
//! compiler and an ELF target. So the check builds each test for `x86_64`
//! Linux on any system, with symbols that name their generic arguments, and
//! reads the object before it would be linked. The copies come from the
//! compiler's own code for Rust, which is the same for every target, so the
//! other targets' frames should hold the same copies.

mod elf;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The target that each test is built for, whose objects are ELF.
pub const TARGET: &str = "x86_64-unknown-linux-gnu";

/// Room in a frame for its own locals, beside the copies of a value that it
/// may hold. Hapto's functions for the guard tests' values take less than
/// 2 KiB.
pub const LOCALS: u64 = 4 << 10;

/// One function's stack frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The function's name, demangled without the crates' hashes.
    pub function: String,
    /// The frame's size in bytes.
    pub size: u64,
}

/// A guard test, whose binary the check builds, and the values that it
/// makes Hapto's code run with.
#[derive(Debug)]
pub struct Guard {
    /// The package that holds the test.
    pub package: &'static str,
    /// The test's name, as `cargo test --test` takes it.
    pub test: &'static str,
    /// The types of the values.
    pub values: &'static [Watched],
}

/// The type of a value in a guard test, and the copies of it that a frame
/// may hold.
#[derive(Debug)]
pub struct Watched {
    /// The type as a demangled name writes it, such as `large_values::Large`
    /// or `[f32; 4096]`.
    pub name: &'static str,
    /// The type's size in bytes.
    pub size: u64,
    /// The copies that a frame instantiated for it may hold.
    pub copies: u64,
}

/// Functions whose frames hold copies of a value by design.
#[derive(Debug)]
pub struct Exception {
    /// The demangled names of the functions, where `*` stands for any text.
    pub functions: &'static str,
    /// The copies that each frame may hold.
    pub copies: u64,
    /// Why they hold them.
    pub why: &'static str,
}

/// A frame that the check compared with its budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// The function's name, demangled.
    pub function: String,
    /// Its frame's size in bytes.
    pub size: u64,
    /// The most that its frame may take.
    pub budget: u64,
    /// The watched type that it is instantiated for.
    pub value: &'static str,
}

impl Checked {
    /// Whether the frame is larger than its budget.
    pub fn is_over(&self) -> bool {
        self.size > self.budget
    }
}

/// The guard tests that the check builds. A guard test of a new kind of
/// value, or a new type in one of these, joins the list.
pub const GUARDS: &[Guard] = &[
    Guard {
        package: "hapto-params",
        test: "large_values",
        values: &[
            // A live value and a plain value of 1 MiB, which the calls by
            // reference take.
            Watched {
                name: "large_values::Large",
                size: 1 << 20,
                copies: 0,
            },
            Watched {
                name: "[u8; 1048576]",
                size: 1 << 20,
                copies: 0,
            },
            // A live value at the limit of the calls by value, which copy it
            // straight to the heap.
            Watched {
                name: "[f32; 4096]",
                size: 16 << 10,
                copies: 0,
            },
            // A plain value at the same limit. Each call by value moves the
            // value into an `Arc` or clones it out, through one copy in its
            // own frame.
            Watched {
                name: "[u32; 4096]",
                size: 16 << 10,
                copies: 1,
            },
        ],
    },
    Guard {
        package: "hapto-undo",
        test: "large_value",
        values: &[Watched {
            name: "[u8; 1048576]",
            size: 1 << 20,
            copies: 0,
        }],
    },
    Guard {
        package: "hapto-bridge",
        test: "large_value",
        values: &[
            Watched {
                name: "large_value::View",
                size: 1 << 20,
                copies: 0,
            },
            Watched {
                name: "large_value::Panel",
                size: 64 << 10,
                copies: 0,
            },
        ],
    },
    Guard {
        package: "hapto-host",
        test: "values",
        values: &[
            Watched {
                name: "values::KeyView",
                size: 32 << 10,
                copies: 0,
            },
            Watched {
                name: "values::Table",
                size: 32 << 10,
                copies: 0,
            },
        ],
    },
    Guard {
        package: "hapto-host",
        test: "large_saved_value",
        values: &[Watched {
            name: "large_saved_value::Table",
            size: 1 << 20,
            copies: 0,
        }],
    },
];

/// The functions that hold copies of a value by design. Each must match a
/// function in some guard test, so one that no longer does fails the check.
pub const EXCEPTIONS: &[Exception] = &[
    Exception {
        functions: "<hapto_params::live::LiveWriter<*>>::merge::<*>",
        copies: 4,
        why: "`merge` passes the value and the last one written to its closure by \
              value, and has no form in place yet",
    },
    Exception {
        functions: "hapto_bridge::dispatcher::decoded::<*>",
        copies: 3,
        why: "serde builds a value on the stack as it decodes it, so the page's \
              write decodes in a function of its own",
    },
    Exception {
        functions: "hapto_host::parts::saved::decoded::<*>",
        copies: 3,
        why: "serde builds a value on the stack as it decodes it, so a saved \
              value's load decodes in a function of its own",
    },
    Exception {
        functions: "<hapto_params::*<*> as hapto_host::values::private::MakeField<*>>::make",
        copies: 1,
        why: "the derive builds each field's default on the stack",
    },
    Exception {
        functions: "<hapto_host::parts::Parts>::saved_value::<*>",
        copies: 1,
        why: "`Parts::saved_value` takes its default by value",
    },
];

/// Returns the frame of each function in `object`, an ELF object built with
/// `-Z emit-stack-sizes` and not linked.
///
/// # Errors
///
/// Returns why the object can't be read, such as a missing `.stack_sizes`
/// section.
pub fn frames(object: &[u8]) -> Result<Vec<Frame>, String> {
    let sizes = elf::stack_sizes(object)?;
    Ok(sizes
        .into_iter()
        .map(|(symbol, size)| Frame {
            function: demangled(&symbol),
            size,
        })
        .collect())
}

/// Returns `symbol` demangled without the crates' hashes, or as it is when it
/// isn't a Rust symbol.
pub fn demangled(symbol: &str) -> String {
    match rustc_demangle::try_demangle(symbol) {
        Ok(name) => format!("{name:#}"),
        Err(_) => symbol.to_owned(),
    }
}

/// Returns each of `frames` that is checked, with its budget.
///
/// A frame is checked for each of `values` whose type its function's name
/// holds, when the name also holds a Hapto crate's path. Those are Hapto's own
/// generic functions, and those of the standard library and its other
/// dependencies that Hapto instantiates with one of its own types around the
/// value. The guard test's own functions, and those that it calls to build a
/// value, aren't checked. A frame may hold its type's
/// [`copies`](Watched::copies), or those of an exception whose pattern
/// matches its function, whichever is more, and [`LOCALS`] beside them. Each
/// exception that matches a checked function is marked in `used`, which has
/// one flag for each of `exceptions`.
///
/// # Errors
///
/// Returns which of `values` no checked function is instantiated for, so
/// that a renamed type or test can't pass by checking nothing.
pub fn check(
    frames: &[Frame],
    values: &'static [Watched],
    exceptions: &[Exception],
    used: &mut [bool],
) -> Result<Vec<Checked>, String> {
    let mut checked = Vec::new();
    for value in values {
        let before = checked.len();
        for frame in frames {
            let name = frame.function.as_str();
            if !holds(name, value.name) || !holds_crate(name, "hapto_") {
                continue;
            }
            let mut copies = value.copies;
            for (exception, used) in exceptions.iter().zip(used.iter_mut()) {
                if matches(exception.functions, name) {
                    *used = true;
                    copies = copies.max(exception.copies);
                }
            }
            checked.push(Checked {
                function: frame.function.clone(),
                size: frame.size,
                budget: copies * value.size + LOCALS,
                value: value.name,
            });
        }
        if checked.len() == before {
            return Err(format!(
                "no function of Hapto's is instantiated for `{}`, so its test or the \
                 frame check's table changed",
                value.name
            ));
        }
    }
    Ok(checked)
}

/// Builds each of [`GUARDS`] with `toolchain`, a nightly toolchain, checks
/// their frames and prints what it found. Returns how many frames are larger
/// than their budget.
///
/// # Errors
///
/// Returns why a test didn't build or its object can't be read, which of a
/// test's values no function is instantiated for, or which exception matched
/// no function.
pub fn run(root: &Path, toolchain: &str) -> Result<usize, String> {
    let objects = target_dir(root).join("frames");
    std::fs::create_dir_all(&objects).map_err(|e| format!("{}: {e}", objects.display()))?;
    let mut used = vec![false; EXCEPTIONS.len()];
    let mut found = 0;
    let mut report = String::new();
    for guard in GUARDS {
        let object = objects.join(format!("{}-{}.o", guard.package, guard.test));
        build(root, toolchain, guard, &object)?;
        let bytes = std::fs::read(&object).map_err(|e| format!("{}: {e}", object.display()))?;
        let frames = frames(&bytes).map_err(|e| format!("{}: {e}", object.display()))?;
        let checked = check(&frames, guard.values, EXCEPTIONS, &mut used)
            .map_err(|e| format!("{} --test {}: {e}", guard.package, guard.test))?;
        let _ = writeln!(report, "{} --test {}", guard.package, guard.test);
        for value in guard.values {
            let of_value = || checked.iter().filter(|frame| frame.value == value.name);
            let Some(largest) = of_value().max_by_key(|frame| frame.size) else {
                continue;
            };
            let _ = writeln!(
                report,
                "  {}: {} functions, the largest frame {} bytes of the {} that it may \
                 take, in {}",
                value.name,
                of_value().count(),
                largest.size,
                largest.budget,
                largest.function
            );
        }
        for frame in checked.iter().filter(|frame| frame.is_over()) {
            let _ = writeln!(
                report,
                "  OVER: {} has a frame of {} bytes, and may take {} for `{}`",
                frame.function, frame.size, frame.budget, frame.value
            );
            found += 1;
        }
    }
    print!("{report}");
    if let Some((exception, _)) = EXCEPTIONS.iter().zip(&used).find(|(_, used)| !**used) {
        return Err(format!(
            "the exception `{}` matched no function of any guard test, so remove it \
             or correct its pattern",
            exception.functions
        ));
    }
    Ok(found)
}

/// Builds `guard`'s test for [`TARGET`] without optimisation, and writes its
/// object to `object` with each function's frame size in it.
fn build(root: &Path, toolchain: &str, guard: &Guard, object: &Path) -> Result<(), String> {
    // A stale object would pass for a build that wrote none.
    match std::fs::remove_file(object) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", object.display())),
    }
    // `-Z no-link` stops after the object, so no linker for the target is
    // needed. One codegen unit makes one object. Cargo builds the test every
    // time, because the program that it expects is never linked. Full debug
    // info, a debug build's default, keeps a few more locals in slots of
    // their own than the line tables that CI's builds keep, so it is set here
    // and the frames are the same in CI and on a developer's machine.
    let status = Command::new("cargo")
        .arg(format!("+{toolchain}"))
        .args([
            "rustc",
            "--locked",
            "-p",
            guard.package,
            "--test",
            guard.test,
        ])
        .args(["--target", TARGET, "--"])
        .args(["-Z", "emit-stack-sizes", "-Z", "no-link"])
        .args(["-C", "codegen-units=1", "-C", "debuginfo=2"])
        .args(["-C", "symbol-mangling-version=v0"])
        .arg(format!("--emit=obj={}", object.display()))
        .env("CARGO_INCREMENTAL", "0")
        .current_dir(root)
        .status()
        .map_err(|e| format!("cargo +{toolchain}: {e}"))?;
    if !status.success() {
        return Err(format!(
            "{} --test {} didn't build with {toolchain} for {TARGET}. The check needs the \
             nightly toolchain that NIGHTLY names, with the target's standard library, \
             which `rustup target add {TARGET} --toolchain {toolchain}` adds",
            guard.package, guard.test
        ));
    }
    if !object.exists() {
        return Err(format!("the build wrote no object at {}", object.display()));
    }
    Ok(())
}

/// Returns the folder that Cargo builds into.
fn target_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from)
}

/// Whether `name` holds the type `value` whole, not as the start of a longer
/// name.
fn holds(name: &str, value: &str) -> bool {
    name.match_indices(value).any(|(at, _)| {
        let before = name[..at].chars().next_back();
        let after = name[at + value.len()..].chars().next();
        !before.is_some_and(|c| is_ident(c) || c == ':') && !after.is_some_and(is_ident)
    })
}

/// Whether `name` holds a path whose crate's name starts with `prefix`.
fn holds_crate(name: &str, prefix: &str) -> bool {
    name.match_indices(prefix).any(|(at, _)| {
        let before = name[..at].chars().next_back();
        !before.is_some_and(|c| is_ident(c) || c == ':')
    })
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `name` matches `pattern` whole, where each `*` in the pattern
/// stands for any text, none included.
pub fn matches(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        // No `*`, so the pattern is the whole name.
        return rest.is_empty();
    };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}
