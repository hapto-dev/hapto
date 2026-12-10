//! The app reads its signal, its dev session and the dev host from its
//! command line, or writes the page's parameter map, and refuses what it does
//! not take.

use std::path::PathBuf;

use anyhow::Result;

use super::{Command, Options};
use crate::signal::Signal;

fn parse(args: &[&str]) -> Result<Options> {
    Options::parse(args.iter().map(|a| (*a).to_owned()))
}

#[test]
fn with_no_arguments_the_inputs_hear_silence_with_no_session() {
    let options = parse(&[]).expect("valid");
    assert_eq!(
        options,
        Options {
            signal: Signal::Silence,
            audio: None,
            dev: None,
            host: false,
        }
    );
}

#[test]
fn the_signal_the_audio_system_the_session_and_the_host_are_read() {
    let options = parse(&[
        "--signal",
        "noise",
        "--audio",
        "pipewire",
        "--dev",
        "target/hapto/dev",
        "--host",
    ])
    .expect("valid");
    assert_eq!(options.signal, Signal::Noise);
    assert_eq!(options.audio.as_deref(), Some("pipewire"));
    assert_eq!(options.dev, Some(PathBuf::from("target/hapto/dev")));
    assert!(options.host);
    assert_eq!(
        parse(&["--signal", "sine"]).expect("valid").signal,
        Signal::Sine
    );
}

#[test]
fn what_it_does_not_take_is_refused_with_the_usage() {
    for args in [
        &["--signal"][..],
        &["--signal", "pink"],
        &["--dev"],
        &["--audio"],
        &["--loud"],
    ] {
        let refused = parse(args).expect_err("refused");
        assert!(
            refused.to_string().contains("usage:"),
            "{args:?}: {refused}"
        );
    }
}

fn command(args: &[&str]) -> Result<Command> {
    Command::parse(args.iter().map(|a| (*a).to_owned()))
}

#[test]
fn the_page_bindings_are_written_when_their_flag_comes_alone_with_its_folder() {
    assert_eq!(
        command(&["--page-bindings", "page/src/generated"]).expect("valid"),
        Command::WriteBindings(PathBuf::from("page/src/generated"))
    );
    assert_eq!(
        command(&["--host"]).expect("valid"),
        Command::Run(parse(&["--host"]).expect("valid"))
    );
    for args in [
        &["--page-bindings"][..],
        &["--page-bindings", "a", "b"],
        &["--page-bindings", "a", "--host"],
        &["--host", "--page-bindings", "a"],
        &["--signal", "sine", "--page-bindings", "a"],
    ] {
        let refused = command(args).expect_err("refused");
        assert!(
            refused
                .to_string()
                .starts_with("--page-bindings takes one folder and no other argument"),
            "{args:?}: {refused}"
        );
    }
}
