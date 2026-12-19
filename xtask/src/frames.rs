//! The frame check: `cargo xtask frames` builds the guard tests of large page
//! values without optimisation and fails if a function that they instantiate
//! for one of their values has a stack frame with room for more copies of the
//! value than it may hold, or if a function of Hapto's that holds none of
//! their values has a frame larger than a function's own locals need.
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

/// The flags that the check gives the compiler for every crate that a test
/// builds, in place of those that the profile, `RUSTFLAGS` or Cargo's
/// configuration would give. A generic function of Hapto's is compiled into
/// the test, but from code that its own crate prepared, so its crate's flags
/// matter too.
pub const CODE_FLAGS: &[&str] = &[
    // A debug build's code, whatever the dev profile says.
    "-Copt-level=0",
    "-Cdebug-assertions=on",
    "-Coverflow-checks=on",
    // No inlining, so a copy in a function marked `#[inline(always)]` stays
    // in that function's own frame and isn't moved into its caller's, which
    // may be the test's.
    "-Zinline-llvm=no",
    "-Zinline-mir=no",
    // Full debug info, a debug build's default. The line tables that CI's
    // builds keep leave a few locals out of slots of their own, so it is set
    // here and the frames are the same in CI and on a developer's machine.
    "-Cdebuginfo=2",
];

/// The flags that the check gives the compiler for the test itself.
pub const OBJECT_FLAGS: &[&str] = &[
    // Each function's frame size, in a `.stack_sizes` section.
    "-Zemit-stack-sizes",
    // The object alone, so no linker for the target is needed. Cargo builds
    // the test every time, because the program that it expects is never
    // linked.
    "-Zno-link",
    // One object.
    "-Ccodegen-units=1",
    // Symbols that name their generic arguments, so that a function's name
    // holds the value's type.
    "-Csymbol-mangling-version=v0",
];

/// Room in a frame for its own locals, beside the copies of a value that it
/// may hold. Hapto's functions in the guard tests take less than 3 KiB when
/// they hold no copy.
pub const LOCALS: u64 = 4 << 10;

/// One function's stack frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The function's name, demangled without the crates' hashes.
    pub function: String,
    /// The frame's size in bytes.
    pub size: u64,
    /// The crate that defines the function, when the function isn't generic,
    /// as [`owner`] returns it.
    pub owner: Option<String>,
}

/// A guard test, whose binary the check builds, and the values that it
/// makes Hapto's code run with.
#[derive(Debug)]
pub struct Guard {
    /// The package that holds the test.
    pub package: &'static str,
    /// The test's name, as `cargo test --test` takes it, which is also its
    /// crate's name.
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
    /// The watched type that it is instantiated for, or `None` for a
    /// function of Hapto's that holds none, whose budget is [`LOCALS`].
    pub value: Option<&'static str>,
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
    Exception {
        functions: "<alloc::rcs::arc::Arc<*>>::new",
        copies: 1,
        why: "`Arc::new` moves the value into its allocation through a copy in its own \
              frame. Its caller builds the value that it passes, so a copy that Hapto \
              makes for the call is in Hapto's frame",
    },
    Exception {
        functions: "<* as serde_core::de::Deserialize>::deserialize::<*",
        copies: 1,
        why: "a type's own `Deserialize`, which the two decodes call, builds the value \
              on the stack, as serde does. The saved value's test builds its table in \
              a closure",
    },
    Exception {
        functions: "<core::result::Result<*>>::map::<*, <* as \
                    serde_core::de::Deserialize>::deserialize<*>::{closure#*}>",
        copies: 1,
        why: "a `Deserialize` that maps what it decodes to the value, as the saved \
              value's test does, returns the value through the frame of `map`",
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
            owner: owner(&symbol),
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

/// Returns the name of the crate that defines the function that `symbol`
/// names, when the function isn't generic. Such a function is a free function,
/// a closure in one, or a method of an impl whose type and trait take no
/// generic arguments.
///
/// Returns `None` for an instance of generic code, such as a function with
/// generic arguments or a trait's provided method, which belongs to the crate
/// of the trait and not of the type that it is instantiated for. Returns
/// `None` for a symbol that isn't mangled as Rust's v0 too.
pub fn owner(symbol: &str) -> Option<String> {
    // The demangled name shows a generic argument in angle brackets, apart
    // from those around the type of a method's impl at its start.
    let name = demangled(symbol);
    if name.strip_prefix('<').unwrap_or(&name).contains('<') {
        return None;
    }
    // A v0 path nests a name in a namespace with `N`, and starts an impl's
    // path with `M`, or `X` for a trait's impl, followed by the path of the
    // module that holds the impl. `C` is a crate's root. A trait's provided
    // method starts with `Y`, and generic arguments with `I`.
    let mut rest = symbol
        .strip_prefix("_R")?
        .trim_start_matches(|c: char| c.is_ascii_digit());
    loop {
        let (tag, after) = rest.split_at_checked(1)?;
        rest = match tag {
            "N" => after.get(1..)?,
            "M" | "X" => skip_disambiguator(after)?,
            "C" => return crate_name(skip_disambiguator(after)?),
            _ => return None,
        };
    }
}

/// Returns `rest` after the disambiguator at its start, `s` and a base-62
/// number that ends with `_`, if it has one.
fn skip_disambiguator(rest: &str) -> Option<&str> {
    match rest.strip_prefix('s') {
        Some(number) => number.split_once('_').map(|(_, rest)| rest),
        None => Some(rest),
    }
}

/// Returns the identifier at the start of `rest`, which is its length in
/// decimal and then its bytes, when it is ASCII.
fn crate_name(rest: &str) -> Option<String> {
    let digits = rest.find(|c: char| !c.is_ascii_digit())?;
    let length: usize = rest[..digits].parse().ok()?;
    let rest = &rest[digits..];
    let rest = rest.strip_prefix('_').unwrap_or(rest);
    rest.get(..length).map(str::to_owned)
}

/// Returns each of `frames`, those of `guard`'s test, that is checked, with
/// its budget.
///
/// A frame is checked against each of the guard's values whose type its
/// function's name holds. Those are Hapto's generic functions, and those of
/// the standard library and its other dependencies that are instantiated with
/// the value, alone or inside one of Hapto's types. The test's own functions
/// that aren't generic, which build a value on purpose, aren't checked. A
/// frame may hold its type's [`copies`](Watched::copies), or those of an
/// exception whose pattern matches its function, whichever is more, and
/// [`LOCALS`] beside them.
///
/// A function of Hapto's whose name holds none of the values, but starts with
/// a Hapto crate's path, may take [`LOCALS`], unless an exception names it.
/// So a helper of Hapto's that is generic over an array's length, and not
/// over its type, can't hold a copy unseen.
///
/// Each exception that matches a checked function is marked in `used`, which
/// has one flag for each of `exceptions`.
pub fn check(
    frames: &[Frame],
    guard: &Guard,
    exceptions: &[Exception],
    used: &mut [bool],
) -> Vec<Checked> {
    let own = |frame: &Frame| frame.owner.as_deref() == Some(guard.test);
    let mut checked = Vec::new();
    for value in guard.values {
        for frame in frames {
            let name = frame.function.as_str();
            if !holds(name, value.name) || own(frame) {
                continue;
            }
            let copies = named(exceptions, name, used)
                .into_iter()
                .fold(value.copies, u64::max);
            checked.push(Checked {
                function: frame.function.clone(),
                size: frame.size,
                budget: copies * value.size + LOCALS,
                value: Some(value.name),
            });
        }
    }
    for frame in frames {
        let name = frame.function.as_str();
        let hapto = name.trim_start_matches('<').starts_with("hapto_");
        if !hapto || own(frame) || guard.values.iter().any(|value| holds(name, value.name)) {
            continue;
        }
        if named(exceptions, name, used).is_some() {
            continue;
        }
        checked.push(Checked {
            function: frame.function.clone(),
            size: frame.size,
            budget: LOCALS,
            value: None,
        });
    }
    checked
}

/// Returns the most copies that an exception which matches `name` allows, or
/// `None` when none matches, and marks each that matches in `used`.
fn named(exceptions: &[Exception], name: &str, used: &mut [bool]) -> Option<u64> {
    let mut copies = None;
    for (exception, used) in exceptions.iter().zip(used.iter_mut()) {
        if matches(exception.functions, name) {
            *used = true;
            copies = copies.max(Some(exception.copies));
        }
    }
    copies
}

/// Writes to `report` what `checked`, the frames of `guard`'s test that
/// [`check`] returned, show: the largest frame for each value and for the
/// functions that hold none, and each frame that is larger than its budget.
/// Returns how many frames are larger than their budget.
///
/// # Errors
///
/// Returns which of the guard's values no checked function of Hapto's is
/// instantiated for, after it writes the report, so that a renamed type or
/// test can't pass by checking nothing.
pub fn tally(guard: &Guard, checked: &[Checked], report: &mut String) -> Result<usize, String> {
    let _ = writeln!(report, "{} --test {}", guard.package, guard.test);
    let values = guard.values.iter().map(|value| Some(value.name));
    for value in values.chain([None]) {
        let of_value = || checked.iter().filter(|frame| frame.value == value);
        let Some(largest) = of_value().max_by_key(|frame| frame.size) else {
            continue;
        };
        let _ = writeln!(
            report,
            "  {}: {} functions, the largest frame {} bytes of the {} that it may take, in {}",
            value.unwrap_or("Hapto's for none of these"),
            of_value().count(),
            largest.size,
            largest.budget,
            largest.function
        );
    }
    let mut over = 0;
    for frame in checked.iter().filter(|frame| frame.is_over()) {
        let _ = match frame.value {
            Some(value) => writeln!(
                report,
                "  OVER: {} has a frame of {} bytes, and may take {} for `{value}`",
                frame.function, frame.size, frame.budget
            ),
            None => writeln!(
                report,
                "  OVER: {} has a frame of {} bytes, and may take {} as a function of \
                 Hapto's for none of the test's values",
                frame.function, frame.size, frame.budget
            ),
        };
        over += 1;
    }
    let found = |value: &Watched| {
        checked
            .iter()
            .any(|frame| frame.value == Some(value.name) && holds_crate(&frame.function, "hapto_"))
    };
    let missing: Vec<&str> = guard
        .values
        .iter()
        .filter(|value| !found(value))
        .map(|value| value.name)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "no function of Hapto's is instantiated for `{}`, so its test or the frame \
             check's table changed",
            missing.join("`, `")
        ));
    }
    Ok(over)
}

/// Returns `Ok` when each of `exceptions` matched a function, as `used`
/// marks them.
///
/// # Errors
///
/// Returns which exception matched no function.
pub fn unused(exceptions: &[Exception], used: &[bool]) -> Result<(), String> {
    match exceptions.iter().zip(used).find(|(_, used)| !**used) {
        Some((exception, _)) => Err(format!(
            "the exception `{}` matched no function of any guard test, so remove it or \
             correct its pattern",
            exception.functions
        )),
        None => Ok(()),
    }
}

/// Builds each of [`GUARDS`] with `toolchain`, a nightly toolchain, checks
/// their frames and prints what it found for each test as the test is done.
/// Returns how many frames are larger than their budget.
///
/// # Errors
///
/// Returns why `toolchain` isn't a nightly, why a test didn't build or its
/// object can't be read, which of a test's values no function is instantiated
/// for, or which exception matched no function.
pub fn run(root: &Path, toolchain: &str) -> Result<usize, String> {
    nightly(toolchain)?;
    let objects = target_dir(root).join("frames");
    std::fs::create_dir_all(&objects).map_err(|e| format!("{}: {e}", objects.display()))?;
    let mut used = vec![false; EXCEPTIONS.len()];
    let mut found = 0;
    for guard in GUARDS {
        let object = objects.join(format!("{}-{}.o", guard.package, guard.test));
        build(root, toolchain, guard, &object)?;
        let bytes = std::fs::read(&object).map_err(|e| format!("{}: {e}", object.display()))?;
        let frames = frames(&bytes).map_err(|e| format!("{}: {e}", object.display()))?;
        let checked = check(&frames, guard, EXCEPTIONS, &mut used);
        let mut report = String::new();
        let over = tally(guard, &checked, &mut report);
        print!("{report}");
        found += over.map_err(|e| format!("{} --test {}: {e}", guard.package, guard.test))?;
    }
    unused(EXCEPTIONS, &used)?;
    Ok(found)
}

/// Returns `Ok` when `toolchain` is a nightly compiler, which takes the `-Z`
/// flags that the check needs.
fn nightly(toolchain: &str) -> Result<(), String> {
    let output = Command::new("rustc")
        .arg(format!("+{toolchain}"))
        .arg("--version")
        .output()
        .map_err(|e| format!("rustc +{toolchain}: {e}"))?;
    let version = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        return Err(format!(
            "rustc +{toolchain} didn't run, so the toolchain that NIGHTLY names isn't \
             installed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if !is_nightly(&version) {
        return Err(format!(
            "NIGHTLY names {toolchain}, which is {}, and the check needs a nightly \
             compiler for its -Z flags. Set NIGHTLY to one, such as the nightly that \
             .github/workflows/nightly.yml pins",
            version.trim()
        ));
    }
    Ok(())
}

/// Whether `version`, what `rustc --version` prints, is a nightly's or a
/// compiler built from source, which take `-Z` flags.
pub fn is_nightly(version: &str) -> bool {
    version
        .split_whitespace()
        .nth(1)
        .is_some_and(|number| number.ends_with("-nightly") || number.ends_with("-dev"))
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
        .args(OBJECT_FLAGS)
        .arg(format!("--emit=obj={}", object.display()))
        .env("CARGO_ENCODED_RUSTFLAGS", CODE_FLAGS.join("\x1f"))
        .env("CARGO_INCREMENTAL", "0")
        .current_dir(root)
        .status()
        .map_err(|e| format!("cargo +{toolchain}: {e}"))?;
    if !status.success() {
        return Err(format!(
            "{} --test {} didn't build with {toolchain} for {TARGET}. The check needs the \
             target's standard library, which `rustup target add {TARGET} --toolchain \
             {toolchain}` adds",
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

/// Whether `name` holds the type `value` whole, not as the start or the end
/// of a longer name.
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
