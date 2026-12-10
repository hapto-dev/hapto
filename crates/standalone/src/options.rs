//! The app's command line.

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};

use crate::signal::Signal;

/// What the app prints when its arguments are wrong.
pub(crate) const USAGE: &str =
    "usage: <app> [--signal sine|noise|silence] [--audio <system>] [--dev <folder>]
             [--host]
       <app> --page-bindings <folder>

  --signal   what plays into the plugin's inputs: silence (the default), a 440 Hz
             sine at -24 dBFS, or white noise at -24 dBFS
  --audio    the audio system to play through, such as ALSA or PipeWire on
             Linux. Without it, the app uses the one that its code names, or
             else PipeWire if the app was built with it and PipeWire is running
             with an audio output, or else the system's default
  --dev      run under `cargo hapto dev`: keep the saved block in <folder>, save it
             each second it changed, and quit, saving, when stdin closes
  --host     run the plugin through the dev host: the VST3 exporter, or the C
             interface, in process, with a settings window; needs the dev-host
             feature
  --page-bindings
             write the page's bindings, hapto.ts, from the plugin's code into
             <folder> and exit, for `cargo hapto`, which writes it into the
             page";

/// What the app's command line tells it to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Run the plugin, with these options.
    Run(Options),
    /// Write the page's bindings into the folder, and exit.
    WriteBindings(PathBuf),
}

impl Command {
    /// Reads the app's arguments, its own name excluded.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with them, and the usage.
    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Command> {
        let args: Vec<String> = args.into_iter().collect();
        if !args.iter().any(|arg| arg == "--page-bindings") {
            return Options::parse(args).map(Command::Run);
        }
        match args.as_slice() {
            [flag, folder] if flag == "--page-bindings" => {
                Ok(Command::WriteBindings(folder.into()))
            }
            _ => bail!("--page-bindings takes one folder and no other argument\n\n{USAGE}"),
        }
    }
}

/// How the app runs the plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    /// What plays into the plugin's inputs.
    pub(crate) signal: Signal,
    /// The audio system's name from `--audio`. The app's `run` fills it in
    /// from `App::with_audio` when `--audio` is absent.
    pub(crate) audio: Option<String>,
    /// The dev session's folder, under `cargo hapto dev`.
    pub(crate) dev: Option<PathBuf>,
    /// Whether to run the plugin through the dev host.
    pub(crate) host: bool,
}

impl Options {
    /// Reads the app's arguments, its own name excluded.
    ///
    /// # Errors
    ///
    /// Returns what is wrong with them, and the usage.
    pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Options> {
        let mut options = Options {
            signal: Signal::Silence,
            audio: None,
            dev: None,
            host: false,
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .with_context(|| format!("{arg} wants a value\n\n{USAGE}"))
            };
            match arg.as_str() {
                "--signal" => {
                    let name = value()?;
                    options.signal = Signal::named(&name)
                        .with_context(|| format!("no signal is named {name:?}\n\n{USAGE}"))?;
                }
                "--audio" => options.audio = Some(value()?),
                "--dev" => options.dev = Some(value()?.into()),
                "--host" => options.host = true,
                _ => bail!("the app does not take {arg:?}\n\n{USAGE}"),
            }
        }
        Ok(options)
    }
}
