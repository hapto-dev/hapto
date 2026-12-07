//! A page's parameter map counts as current only when its file holds the map
//! that the app writes, with CRLF line endings read as LF. A stale map is
//! written over, or in CI fails and stays as it was. An app that writes no
//! map is an error that names it.

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use super::{HEADER, Stale, Writer, matches, update};
use crate::tests::temp;

const MAP: &str = "export const PARAMS = {\n} as const;\n";

#[test]
fn a_map_is_current_only_when_its_file_holds_it() {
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
fn a_stale_map_is_written_over_unless_ci_is_set() {
    assert_eq!(Stale::of_ci(None), Stale::Write);
    assert_eq!(
        Stale::of_ci(Some(OsStr::new(""))),
        Stale::Write,
        "an empty CI is not set"
    );
    assert_eq!(Stale::of_ci(Some(OsStr::new("true"))), Stale::Fail);
}

#[test]
fn a_missing_map_is_written_with_its_folder() {
    let dir = temp("param-map-missing");
    let file = dir.join("src").join("generated").join("params.ts");
    update(MAP, &file, Stale::Write).expect("written");
    assert_eq!(fs::read_to_string(&file).expect("read"), MAP);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_current_map_passes_and_is_not_written_again() {
    let dir = temp("param-map-current");
    fs::create_dir_all(&dir).expect("made");
    let file = dir.join("params.ts");
    let crlf = MAP.replace('\n', "\r\n");
    fs::write(&file, &crlf).expect("written");
    update(MAP, &file, Stale::Fail).expect("current");
    update(MAP, &file, Stale::Write).expect("current");
    assert_eq!(fs::read_to_string(&file).expect("read"), crlf);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_stale_map_fails_and_stays_or_is_written_over() {
    let dir = temp("param-map-stale");
    fs::create_dir_all(&dir).expect("made");
    let file = dir.join("params.ts");
    let stale = "export const PARAMS = {} as const;\n";
    fs::write(&file, stale).expect("written");
    let refused = update(MAP, &file, Stale::Fail).expect_err("stale");
    assert!(
        refused.to_string().contains("`cargo hapto dev`"),
        "names the command that writes it again: {refused}"
    );
    assert_eq!(fs::read_to_string(&file).expect("read"), stale, "unwritten");
    update(MAP, &file, Stale::Write).expect("written");
    assert_eq!(fs::read_to_string(&file).expect("read"), MAP);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_app_that_fails_or_is_missing_is_named_and_leaves_no_file() {
    let target = temp("param-map-writer");
    let cargo = PathBuf::from(env!("CARGO"));
    let writer = Writer::new(cargo.clone(), &target, "gain");
    let failed = writer.map().expect_err("cargo takes no --param-map");
    assert!(
        format!("{failed:#}").contains("wrote no parameter map"),
        "{failed:#}"
    );
    assert!(!writer.scratch.exists(), "the file is removed");
    let missing = Writer::new(target.join("no-such-app"), &target, "gain");
    let refused = missing.map().expect_err("no such program");
    assert!(
        format!("{refused:#}").contains("no-such-app"),
        "{refused:#}"
    );
    let _ = fs::remove_dir_all(&target);
}

#[test]
fn each_kind_s_map_starts_with_the_header() {
    use clap::ValueEnum as _;

    use crate::init::{Kind, Template};

    for &kind in Kind::value_variants() {
        let (_, map) = Template { kind, page: true }
            .files()
            .into_iter()
            .find(|(path, _)| *path == "page/src/generated/params.ts")
            .expect("each kind with a page has a map");
        assert!(map.starts_with(HEADER), "{kind:?}: {map}");
    }
}
