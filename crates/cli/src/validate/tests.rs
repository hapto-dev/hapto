//! `cargo hapto validate` reads its arguments, runs pluginval on the bundle
//! and `auval` on the component as CI does, says where to look only for a
//! failure that the hint fits, and reports every validator that failed.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use anyhow::anyhow;

use super::{
    BUNDLES, Load, Options, Validator, auval_command, pluginval_command, pluginval_to_run, program,
    run_validator,
};
use crate::bundle::{Component, Output};
use crate::tool;

#[test]
fn the_build_lays_out_no_app() {
    assert!(!BUNDLES.contains(&Output::Standalone));
}

fn parse(args: &[&str]) -> Result<Options, clap::Error> {
    crate::parse_as::<Options>(args)
}

/// Returns `command`'s arguments, joined by spaces.
fn args(command: &Command) -> String {
    let args: Vec<String> = command
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    args.join(" ")
}

#[test]
fn the_crate_pluginval_and_the_logs_are_read() {
    let options = parse(&["-p", "gain", "--no-page", "--pluginval", "C:/pv.exe"]).expect("valid");
    assert_eq!(options.package.as_deref(), Some("gain"));
    assert!(!options.page);
    assert_eq!(options.pluginval, Some("C:/pv.exe".into()));
    assert_eq!(options.logs, None);
    let logged = parse(&["--logs", "pluginval-logs"]).expect("valid");
    assert_eq!(logged.logs, Some("pluginval-logs".into()));
    assert!(parse(&["--pluginval"]).is_err(), "no path");
    assert!(parse(&["--logs"]).is_err(), "no folder");
    assert!(
        parse(&["--strictness-level", "10"]).is_err(),
        "not this command's"
    );
}

#[test]
fn pluginval_runs_on_the_bundle_at_strictness_5_keeping_its_logs_when_asked() {
    let args = |logs: Option<&str>| -> String {
        let bundle = Path::new("target/bundle/Gain.vst3");
        args(&pluginval_command(
            OsStr::new("pluginval"),
            bundle,
            logs.map(OsStr::new),
        ))
    };
    let common = "--strictness-level 5 --validate-in-process --skip-gui-tests";
    assert_eq!(args(None), format!("{common} target/bundle/Gain.vst3"));
    assert_eq!(
        args(Some("logs")),
        format!("{common} --output-dir logs target/bundle/Gain.vst3")
    );
}

#[test]
fn auval_runs_strictly_on_the_component_s_codes_in_process_and_out_of_process() {
    let record = b"hapto-au 1\0aumf\0SmGn\0Hapt\0Hapto\0Hapto Example Gain\0Effects\0";
    let component = Component::parse(record).expect("a record");
    let command = auval_command(&component, Load::InProcess);
    assert_eq!(command.get_program(), "auval");
    assert_eq!(args(&command), "-strict -v aumf SmGn Hapt");
    let command = auval_command(&component, Load::OutOfProcess);
    assert_eq!(args(&command), "-strict -v aumf SmGn Hapt -oop");
}

#[test]
fn where_to_find_pluginval_is_said_only_when_it_is_not_found() {
    let missing = run_validator(
        Validator::Pluginval,
        &mut Command::new("no-such-pluginval-for-this-test"),
    )
    .expect_err("not found");
    assert!(
        format!("{missing:#}").contains("github.com/Tracktion/pluginval"),
        "{missing}"
    );
    // A program that runs and fails, as pluginval does for a bundle that
    // does not pass.
    let failed = run_validator(
        Validator::Pluginval,
        tool::cargo()
            .arg("--no-such-flag")
            .stderr(std::process::Stdio::null()),
    )
    .expect_err("it fails");
    assert!(format!("{failed:#}").contains("failed"), "{failed}");
    assert!(
        !format!("{failed:#}").contains("github.com"),
        "it was found: {failed}"
    );
}

#[test]
fn the_ssh_hint_is_added_only_when_auval_did_not_find_the_component() {
    let validator = Validator::Auval(Load::OutOfProcess);
    assert_eq!(validator.name(), "auval -oop");
    let output = "TESTING OPEN TIMES:\nFATAL ERROR: didn't find the component\n";
    assert!(
        validator
            .hint(output)
            .is_some_and(|hint| hint.contains("SSH"))
    );
    assert_eq!(validator.hint("Render Test\n* * FAIL\n"), None);
    assert_eq!(Validator::Pluginval.hint(output), None);
}

#[test]
fn the_output_of_a_validator_whose_hint_reads_it_is_kept() {
    // `cargo --version` stands in for `auval`: it writes a line and passes.
    let mut command = tool::cargo();
    command.arg("--version");
    let (status, output) = super::run_keeping_output(&mut command).expect("runs");
    assert!(status.success());
    assert!(output.starts_with("cargo "), "{output}");
}

#[test]
fn every_validator_that_failed_is_reported() {
    let joined = tool::joined([
        Err(anyhow!("pluginval failed: exit code: 1")),
        Ok(()),
        Err(anyhow!("auval -oop failed: exit code: 2")),
    ]);
    assert_eq!(
        format!("{:#}", joined.expect_err("two failed")),
        "pluginval failed: exit code: 1\nauval -oop failed: exit code: 2"
    );
    tool::joined([Ok(()), Ok(())]).expect("both passed");
}

#[test]
fn a_macos_app_runs_the_pluginval_inside_it() {
    assert_eq!(
        program(OsStr::new("tools/pluginval.app")),
        Path::new("tools/pluginval.app/Contents/MacOS/pluginval")
    );
    assert_eq!(program(OsStr::new("C:/pv.exe")), Path::new("C:/pv.exe"));
}

#[test]
fn the_flag_names_pluginval_before_the_variable_and_the_path() {
    let named = |flag: Option<&str>, env: Option<&str>| {
        pluginval_to_run(flag.map(Into::into), env.map(Into::into))
    };
    assert_eq!(named(Some("flag"), Some("env")), "flag");
    assert_eq!(named(None, Some("env")), "env");
    assert_eq!(named(None, None), "pluginval");
}
