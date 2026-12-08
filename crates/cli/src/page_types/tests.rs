//! A page's generated file counts as current only when it holds what the app
//! writes, with CRLF line endings read as LF. A stale file is written over,
//! or in CI fails and stays as it was. An app that writes no types is an
//! error that names it.

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use super::{GENERATED, Generated, Stale, Writer, matches, update};
use crate::tests::temp;

const MAP: &str = "export const PARAMS = {\n} as const;\n";

/// The parameter map's file.
const PARAMS: Generated = GENERATED[0];

#[test]
fn a_file_is_current_only_when_it_holds_what_the_app_writes() {
    assert!(matches(Some(MAP), MAP));
    assert!(
        matches(Some(&MAP.replace('\n', "\r\n")), MAP),
        "a checkout on Windows may give the file CRLF line endings"
    );
    assert!(!matches(None, MAP), "a page with no map file");
    let more = "export const PARAMS = {\n  \"gain\": {},\n} as const;\n";
    assert!(!matches(Some(more), MAP));
}

#[test]
fn a_stale_file_is_written_over_unless_ci_is_set() {
    assert_eq!(Stale::of_ci(None), Stale::Write);
    assert_eq!(
        Stale::of_ci(Some(OsStr::new(""))),
        Stale::Write,
        "an empty CI is not set"
    );
    assert_eq!(Stale::of_ci(Some(OsStr::new("true"))), Stale::Fail);
}

#[test]
fn a_missing_file_is_written_with_its_folder() {
    let dir = temp("page-types-missing");
    let file = dir.join("src").join("generated").join("params.ts");
    update(PARAMS, MAP, &file, Stale::Write).expect("written");
    assert_eq!(fs::read_to_string(&file).expect("read"), MAP);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_current_file_passes_and_is_not_written_again() {
    let dir = temp("page-types-current");
    fs::create_dir_all(&dir).expect("made");
    let file = dir.join("params.ts");
    let crlf = MAP.replace('\n', "\r\n");
    fs::write(&file, &crlf).expect("written");
    update(PARAMS, MAP, &file, Stale::Fail).expect("current");
    update(PARAMS, MAP, &file, Stale::Write).expect("current");
    assert_eq!(fs::read_to_string(&file).expect("read"), crlf);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_stale_file_fails_and_stays_or_is_written_over() {
    let dir = temp("page-types-stale");
    fs::create_dir_all(&dir).expect("made");
    let file = dir.join("params.ts");
    let stale = "export const PARAMS = {} as const;\n";
    fs::write(&file, stale).expect("written");
    let refused = update(PARAMS, MAP, &file, Stale::Fail).expect_err("stale");
    assert!(
        refused.to_string().contains("`cargo hapto dev`"),
        "names the command that writes it again: {refused}"
    );
    assert!(
        refused
            .to_string()
            .contains("the plugin's parameter declarations"),
        "names what it comes from: {refused}"
    );
    assert_eq!(fs::read_to_string(&file).expect("read"), stale, "unwritten");
    update(PARAMS, MAP, &file, Stale::Write).expect("written");
    assert_eq!(fs::read_to_string(&file).expect("read"), MAP);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_app_that_fails_or_is_missing_is_named_and_leaves_no_file() {
    let target = temp("page-types-writer");
    let cargo = PathBuf::from(env!("CARGO"));
    let writer = Writer::new(cargo.clone(), &target, "gain");
    let failed = writer.types().expect_err("cargo takes no --page-types");
    assert!(
        format!("{failed:#}").contains("wrote no page types"),
        "{failed:#}"
    );
    assert!(!writer.scratch.exists(), "the folder is removed");
    let missing = Writer::new(target.join("no-such-app"), &target, "gain");
    let refused = missing.types().expect_err("no such program");
    assert!(
        format!("{refused:#}").contains("no-such-app"),
        "{refused:#}"
    );
    let _ = fs::remove_dir_all(&target);
}

#[test]
fn each_kind_s_generated_files_start_with_their_headers() {
    use clap::ValueEnum as _;

    use crate::init::{Kind, Template};

    for &kind in Kind::value_variants() {
        let files = Template { kind, page: true }.files();
        for generated in GENERATED {
            let path = format!("page/src/generated/{}", generated.name);
            let (_, text) = files
                .iter()
                .find(|(file, _)| *file == path)
                .unwrap_or_else(|| panic!("{kind:?} with a page has {path}"));
            assert!(text.starts_with(&generated.header()), "{kind:?}: {text}");
        }
    }
}

#[test]
fn the_files_that_this_command_reads_are_the_ones_the_app_writes() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../standalone/src/page_types.rs");
    let source = fs::read_to_string(&path).expect("the app's writer");
    for file in GENERATED {
        let name = format!("{:?}", file.name);
        assert!(source.contains(&name), "the app writes {name}");
    }
}
