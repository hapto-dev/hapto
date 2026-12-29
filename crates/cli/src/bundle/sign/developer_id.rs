//! The signature of a macOS release: a Developer ID with the hardened
//! runtime and a timestamp, and Apple's notarization, without which macOS
//! refuses to open what somebody downloads.
//!
//! One submission holds all that a run laid out, because Apple's answer
//! takes minutes. The ticket for it is stapled to each bundle, so that a Mac
//! without a network accepts it too.

#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::Value as Json;

use super::files_below;
use super::settings::{Macos, Notary, Variables};
use crate::bundle::{format, quoted, remove_dir};
use crate::tool;

/// What the name of a certificate starts with that signs for use outside
/// Apple's store. Notarization takes no other.
const DEVELOPER_ID: &str = "Developer ID Application:";

/// The status that the notary service gives software that it accepts.
const ACCEPTED: &str = "Accepted";

/// How often a ticket is asked for, and how long to wait in between. It can
/// take a moment after the answer until the ticket is there.
const STAPLE_TRIES: usize = 3;
const STAPLE_WAIT: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });

/// Signs with a Developer ID and has Apple notarize the result.
#[derive(Debug)]
pub(crate) struct DeveloperId {
    /// The certificate's SHA-1 hash, which names that certificate alone.
    certificate: String,
    /// The arguments that sign `notarytool` in.
    credentials: Vec<OsString>,
    tools: Tools,
}

/// Starts Apple's programs, which a test replaces with scripts.
#[derive(Debug, Default)]
pub(super) struct Tools {
    /// The folder of the shell scripts that stand in for the programs.
    #[cfg(test)]
    pub(super) scripts: Option<PathBuf>,
}

impl Tools {
    fn command(&self, name: &str) -> Command {
        #[cfg(test)]
        if let Some(scripts) = &self.scripts {
            let mut command = Command::new("sh");
            command.arg(scripts.join(name));
            return command;
        }
        Command::new(name)
    }

    /// Returns `xcrun notarytool` with `subcommand`.
    fn notarytool(&self, subcommand: &str) -> Command {
        let mut command = self.command("xcrun");
        command.args(["notarytool", subcommand]);
        command
    }
}

impl DeveloperId {
    /// Finds the certificate that `settings` names in the keychains, and
    /// signs in to the notary service once, so that a wrong password or an
    /// agreement that nobody accepted shows before the build. `dir` is the
    /// crate's folder, which a key's file is found from.
    ///
    /// # Errors
    ///
    /// Returns which variable, certificate or file is missing, or what the
    /// notary service said.
    pub(super) fn new(
        settings: &Macos,
        dir: &Path,
        variables: &mut Variables<'_>,
        tools: Tools,
    ) -> Result<DeveloperId> {
        let identity = variables.value(&settings.identity);
        let credentials = credentials(&settings.notary, dir, variables);
        variables.all_set()?;
        let credentials = credentials?;
        let listed = tool::output(
            tools
                .command("security")
                .args(["find-identity", "-v", "-p", "codesigning"]),
            "security find-identity",
        )?;
        let certificate = certificate(&listed, &identity)?;
        tool::output(
            tools.notarytool("history").args(&credentials),
            "couldn't sign in to Apple's notary service (xcrun notarytool history)",
        )?;
        Ok(DeveloperId {
            certificate,
            credentials,
            tools,
        })
    }

    /// Signs `bundle`, and before it the programs and libraries among its
    /// resources, because the bundle's signature covers those as they are
    /// and the notary service refuses one that isn't signed.
    ///
    /// # Errors
    ///
    /// Returns the file that couldn't be read or signed.
    pub(super) fn sign(&self, bundle: &Path) -> Result<()> {
        for file in self.code_in_resources(bundle)? {
            // A helper program may already hold the entitlements that it
            // needs.
            self.codesign(&file, &["--preserve-metadata=entitlements"])?;
        }
        self.codesign(bundle, &[])
    }

    fn codesign(&self, path: &Path, more: &[&str]) -> Result<()> {
        tool::run(
            self.tools
                .command("codesign")
                .args(["--force", "--options", "runtime", "--timestamp"])
                .args(more)
                .args(["--sign", &self.certificate])
                .arg(path),
            &format!("codesign on {}", path.display()),
        )
    }

    /// Returns the programs and libraries among `bundle`'s resources, in the
    /// order to sign them. The program that a nested bundle is named for
    /// comes last, because `codesign` signs that whole bundle with it.
    ///
    /// # Errors
    ///
    /// Returns the path that couldn't be read.
    fn code_in_resources(&self, bundle: &Path) -> Result<Vec<PathBuf>> {
        let mut code = Vec::new();
        for file in files_below(&bundle.join("Contents").join("Resources"))? {
            if format::is_mach_o(&file)? {
                code.push((self.is_main_program(&file), file));
            }
        }
        code.sort_by_key(|(main, file)| (*main, Reverse(file.components().count())));
        Ok(code.into_iter().map(|(_, file)| file).collect())
    }

    /// Whether `file` is the program that the `Info.plist` of the bundle
    /// around it names.
    fn is_main_program(&self, file: &Path) -> bool {
        let Some(folder) = file
            .parent()
            .filter(|folder| folder.ends_with("Contents/MacOS"))
        else {
            return false;
        };
        let named = tool::output(
            self.tools
                .command("plutil")
                .args(["-extract", "CFBundleExecutable", "raw"])
                .arg(folder.with_file_name("Info.plist")),
            "plutil",
        );
        named.is_ok_and(|named| {
            file.file_name()
                .is_some_and(|name| name == named.trim_end())
        })
    }

    /// Sends `bundles` to the notary service in one archive, which is put
    /// together in `folder`, and returns once the service accepted them.
    ///
    /// # Errors
    ///
    /// Returns the step that failed, or what the service found wrong.
    pub(in crate::bundle) fn notarize(&self, bundles: &[PathBuf], folder: &Path) -> Result<()> {
        remove_dir(folder)?;
        let upload = folder.join("upload");
        fs::create_dir_all(&upload).with_context(|| upload.display().to_string())?;
        for bundle in bundles {
            let name = bundle.file_name().context("a bundle's path has no name")?;
            tool::output(
                self.tools
                    .command("ditto")
                    .arg(bundle)
                    .arg(upload.join(name)),
                "ditto",
            )?;
        }
        let archive = folder.join("upload.zip");
        tool::output(
            self.tools
                .command("ditto")
                .args(["-c", "-k"])
                .arg(&upload)
                .arg(&archive),
            "ditto",
        )?;
        println!("sending the bundles to Apple's notary service, which takes a few minutes");
        let output = self
            .tools
            .notarytool("submit")
            .arg(&archive)
            .args(["--wait", "--output-format", "json"])
            .args(&self.credentials)
            .output()
            .context("xcrun notarytool submit")?;
        // The exit status is 0 even when the service refuses the software, so
        // the status is read from the answer.
        let answer: Json = serde_json::from_slice(&output.stdout).unwrap_or_default();
        let id = answer["id"].as_str();
        match (answer["status"].as_str(), id) {
            (Some(ACCEPTED), _) => {
                println!("Apple's notary service accepted the bundles");
                remove_dir(folder)
            }
            (Some(status), Some(id)) => bail!(
                "Apple's notary service answered {status} for the submission {id}{}",
                self.issues(id)
            ),
            _ => bail!(
                "xcrun notarytool submit failed: {}\n{}{}",
                output.status,
                String::from_utf8_lossy(&output.stderr),
                String::from_utf8_lossy(&output.stdout).trim_end()
            ),
        }
    }

    /// Returns what the log of the submission `id` lists as wrong, each on a
    /// line of its own after a line break, or how to read the log when it
    /// can't be fetched.
    fn issues(&self, id: &str) -> String {
        let log = tool::output(
            self.tools.notarytool("log").arg(id).args(&self.credentials),
            "xcrun notarytool log",
        );
        let log: Json = log
            .ok()
            .and_then(|log| serde_json::from_str(&log).ok())
            .unwrap_or_default();
        let issues: Vec<String> = log["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|issue| {
                format!(
                    "\n  {}: {}",
                    issue["path"].as_str().unwrap_or("the archive"),
                    issue["message"].as_str().unwrap_or("no message")
                )
            })
            .collect();
        if issues.is_empty() {
            format!("\n  `xcrun notarytool log {id}` with your account's options says why")
        } else {
            issues.concat()
        }
    }

    /// Staples the ticket for each of `bundles`, which the notary service
    /// accepted, to that bundle.
    ///
    /// # Errors
    ///
    /// Returns the bundles that have no ticket, and how to add it.
    pub(in crate::bundle) fn staple(&self, bundles: &[PathBuf]) -> Result<()> {
        let without: String = bundles
            .iter()
            .filter(|bundle| !self.stapled(bundle))
            .map(|bundle| format!("\n  xcrun stapler staple {}", quoted(bundle)))
            .collect();
        ensure!(
            without.is_empty(),
            "Apple accepted the bundles, and they are in target/bundle, but the ticket couldn't \
             be stapled to every one. A Mac without a network refuses a bundle that has none. \
             There is no need to build again, because this finishes the release:{without}"
        );
        Ok(())
    }

    /// Staples the ticket for `bundle` to it, and returns whether it did.
    fn stapled(&self, bundle: &Path) -> bool {
        (0..STAPLE_TRIES).any(|turn| {
            if turn > 0 {
                thread::sleep(STAPLE_WAIT);
            }
            tool::run(
                self.tools
                    .command("xcrun")
                    .args(["stapler", "staple"])
                    .arg(bundle),
                "xcrun stapler staple",
            )
            .is_ok()
        })
    }
}

/// Returns the arguments that sign `notarytool` in as `notary` says. A key's
/// file is a path from `dir`.
///
/// # Errors
///
/// Returns that the key's file is not there.
fn credentials(
    notary: &Notary,
    dir: &Path,
    variables: &mut Variables<'_>,
) -> Result<Vec<OsString>> {
    match notary {
        Notary::Profile(profile) => Ok(vec![
            "--keychain-profile".into(),
            variables.value(profile).into(),
        ]),
        Notary::Key { file, id, issuer } => {
            let path = dir.join(variables.value(file));
            let mut arguments = vec![
                "--key".into(),
                path.clone().into(),
                "--key-id".into(),
                variables.value(id).into(),
            ];
            if let Some(issuer) = issuer {
                arguments.extend(["--issuer".into(), variables.value(issuer).into()]);
            }
            ensure!(
                path.is_file(),
                "the notary service's key is not at {}",
                path.display()
            );
            Ok(arguments)
        }
    }
}

/// One line of `security find-identity -v`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Certificate<'a> {
    /// The SHA-1 hash.
    hash: &'a str,
    name: &'a str,
    /// Why it can't sign, such as `(CSSMERR_TP_CERT_REVOKED)`, or nothing.
    /// The list calls such a certificate valid all the same.
    fault: &'a str,
}

impl<'a> Certificate<'a> {
    /// Reads a line such as this one, or returns `None` for another kind:
    ///
    /// ```text
    ///   1) 0F1E…C3D4 "Developer ID Application: Example (ABCDE12345)"
    /// ```
    fn read(line: &'a str) -> Option<Certificate<'a>> {
        let (_, line) = line.split_once(") ")?;
        let (hash, line) = line.split_once(" \"")?;
        // A company's name may hold quotes of its own.
        let (name, fault) = line.rsplit_once('"')?;
        Some(Certificate {
            hash,
            name,
            fault: fault.trim(),
        })
    }

    /// Whether `identity` is its hash or a part of its name.
    fn is_named_by(&self, identity: &str) -> bool {
        self.hash.eq_ignore_ascii_case(identity) || self.name.contains(identity)
    }
}

impl fmt::Display for Certificate<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\n  {} {} {}", self.hash, self.name, self.fault)
    }
}

/// Returns the SHA-1 hash of the certificate that `identity` names, by its
/// hash or by a part of its name, in `listed`, the output of `security
/// find-identity -v`.
///
/// # Errors
///
/// Returns that no such certificate is there, that it is revoked or of
/// another kind than a Developer ID, or that several match.
fn certificate(listed: &str, identity: &str) -> Result<String> {
    ensure!(
        identity != "-",
        "the `identity` - is the ad hoc signature, which a build without --sign has"
    );
    let list = |certificates: &[Certificate<'_>]| -> String {
        certificates.iter().map(ToString::to_string).collect()
    };
    let mut every: Vec<Certificate<'_>> = listed.lines().filter_map(Certificate::read).collect();
    // A certificate that is in two keychains is listed twice.
    every.sort_unstable();
    every.dedup();
    let named: Vec<Certificate<'_>> = every
        .iter()
        .filter(|certificate| certificate.is_named_by(identity))
        .cloned()
        .collect();
    let usable: Vec<Certificate<'_>> = named
        .iter()
        .filter(|certificate| {
            certificate.fault.is_empty() && certificate.name.starts_with(DEVELOPER_ID)
        })
        .cloned()
        .collect();
    match (usable.as_slice(), named.as_slice()) {
        ([one], _) => Ok(one.hash.to_owned()),
        ([], []) => bail!(
            "no certificate in this Mac's keychains is named by the `identity` {identity:?}. The \
             ones that can sign code are{}",
            if every.is_empty() {
                " none".to_owned()
            } else {
                list(&every)
            }
        ),
        ([], named) => bail!(
            "the `identity` {identity:?} names no valid \"{DEVELOPER_ID}\" certificate, the kind \
             that Apple notarizes, but{}",
            list(named)
        ),
        (several, _) => bail!(
            "the `identity` {identity:?} names more than one certificate, so write the hash of \
             one of them instead:{}",
            list(several)
        ),
    }
}
