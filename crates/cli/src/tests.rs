//! The command line: clap accepts the declarations, and each command's help
//! and errors come from them.

use std::path::{Path, PathBuf};

use clap::{CommandFactory, Parser};

use super::{Cli, Command};

/// Returns a folder of the tests' own named by `name`, which doesn't exist
/// yet, under the system's temporary folder.
pub(crate) fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("cargo-hapto-tests")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Returns a file of this checkout's crates, by its path below `crates/`.
pub(crate) fn source(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_declarations_are_sound() {
    Cli::command().debug_assert();
}

#[test]
fn the_version_names_the_commit_that_a_checkout_is_at() {
    let version = Cli::command().render_version();
    let named = concat!("cargo hapto ", env!("CARGO_PKG_VERSION"));
    let commit = version
        .trim()
        .strip_prefix(named)
        .expect("the crate's version");
    // An export of the repository has no commit to name, and neither has a
    // checkout that git is missing for or refuses to read. CI's is a checkout
    // that git reads.
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git");
    if commit.is_empty() {
        let expected = std::env::var_os("CI").is_some() && checkout.exists();
        assert!(!expected, "CI's checkout names its commit: {version}");
        return;
    }
    let commit = commit
        .strip_prefix(" (")
        .and_then(|rest| rest.strip_suffix(')'));
    let (hash, date) = commit
        .and_then(|commit| commit.split_once(' '))
        .unwrap_or_else(|| panic!("a hash and a date in brackets: {version}"));
    assert!(
        hash.len() >= 7 && hash.chars().all(|c| c.is_ascii_hexdigit()),
        "{hash}"
    );
    let digits: Vec<&str> = date.split('-').collect();
    assert_eq!(
        digits.iter().map(|part| part.len()).collect::<Vec<_>>(),
        [4, 2, 2],
        "{date}"
    );
}

#[test]
fn each_command_is_read_by_its_name_and_says_its_help() {
    let parse = |args: &[&str]| Cli::try_parse_from(args);
    assert!(matches!(
        parse(&["cargo hapto", "dev", "--host"]).map(|cli| cli.command),
        Ok(Command::Dev(_))
    ));
    assert!(matches!(
        parse(&["cargo hapto", "info"]).map(|cli| cli.command),
        Ok(Command::Info)
    ));
    assert!(
        parse(&["cargo hapto", "info", "-p", "gain"]).is_err(),
        "info takes no crate"
    );
    assert!(matches!(
        parse(&["cargo hapto", "check", "-p", "gain"]).map(|cli| cli.command),
        Ok(Command::Check(options)) if options.package.as_deref() == Some("gain")
    ));
    let help = parse(&["cargo hapto", "serve", "--help"]).expect_err("help, not a run");
    assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
    assert!(help.to_string().contains("--port"), "{help}");
    let unknown = parse(&["cargo hapto", "bundle"]).expect_err("no such command");
    assert!(
        unknown.to_string().contains("build"),
        "names what there is: {unknown}"
    );
}
