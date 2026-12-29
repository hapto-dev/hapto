//! The manifest's `[package.metadata.hapto.sign]`, which says how a release
//! is signed on each system:
//!
//! ```toml
//! [package.metadata.hapto.sign.macos]
//! identity = "env:MACOS_IDENTITY"
//! notary-profile = "example"
//!
//! [package.metadata.hapto.sign.windows]
//! command = ["sign-with-token", "{file}"]
//! ```
//!
//! A value that starts with `env:` names an environment variable that holds
//! the setting, so that a manifest in a public repository needs to hold no
//! account's name and no secret.

#[cfg(test)]
mod tests;

use std::ffi::OsString;

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Map, Value as Json};

/// What a value starts with when it names an environment variable.
const VARIABLE: &str = "env:";

/// The word in a signing command's arguments that stands for the file.
pub(super) const FILE: &str = "{file}";

/// How a release is signed on each system that the manifest has settings
/// for.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Settings {
    pub(super) macos: Option<Macos>,
    pub(super) windows: Option<Windows>,
}

/// `[package.metadata.hapto.sign.macos]`.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Macos {
    /// The certificate: its name, a part of the name that no other
    /// certificate has, or its SHA-1 hash.
    pub(super) identity: Setting,
    pub(super) notary: Notary,
}

/// What signs the author in to Apple's notary service.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Notary {
    /// `notary-profile`: a name under which `xcrun notarytool
    /// store-credentials` keeps an account in the keychain.
    Profile(Setting),
    /// `notary-key`: an API key from App Store Connect.
    Key {
        /// The key's file, a path from the crate's folder.
        file: Setting,
        id: Setting,
        /// The issuer of a team's key. A person's own key has none.
        issuer: Option<Setting>,
    },
}

/// `[package.metadata.hapto.sign.windows]`.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Windows {
    /// `artifact-signing`: Microsoft's signing service.
    ArtifactSigning {
        /// The address of the account's region.
        endpoint: Setting,
        account: Setting,
        certificate_profile: Setting,
    },
    /// `command`: a program and its arguments, run once for each file, of
    /// which at least one holds [`FILE`].
    Command {
        program: Setting,
        arguments: Vec<Setting>,
    },
}

/// One value of the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Setting {
    /// The key that holds it, for messages.
    key: String,
    /// The value as the manifest writes it.
    text: String,
}

impl Setting {
    /// Returns the value as the manifest writes it, which for a variable is
    /// its name and never what it holds.
    pub(super) fn as_written(&self) -> &str {
        &self.text
    }

    /// Returns the environment variable that the setting names, if it names
    /// one.
    pub(super) fn variable(&self) -> Option<&str> {
        self.text.strip_prefix(VARIABLE)
    }
}

/// Reads settings, with the environment variables that they name, and keeps
/// the variables that are not set, so that one message names them all.
pub(super) struct Variables<'a> {
    read: &'a dyn Fn(&str) -> Option<OsString>,
    missing: Vec<String>,
}

impl<'a> Variables<'a> {
    /// Returns a reader of the environment that `read` looks a variable up
    /// in.
    pub(super) fn new(read: &'a dyn Fn(&str) -> Option<OsString>) -> Variables<'a> {
        Variables {
            read,
            missing: Vec::new(),
        }
    }

    /// Returns the environment variable `name`, whether or not a setting
    /// names it.
    pub(super) fn get(&self, name: &str) -> Option<OsString> {
        (self.read)(name)
    }

    /// Returns the value of `setting`. A variable that isn't set or is empty,
    /// as a CI's secret that nobody set is, gives an empty value, and
    /// [`all_set`](Variables::all_set) reports it.
    pub(super) fn value(&mut self, setting: &Setting) -> String {
        let Some(name) = setting.variable() else {
            return setting.text.clone();
        };
        match self.get(name).map(OsString::into_string) {
            Some(Ok(value)) if !value.is_empty() => value,
            _ => {
                self.missing
                    .push(format!("{name}, which `{}` names", setting.key));
                String::new()
            }
        }
    }

    /// Checks that each variable that was read is set.
    ///
    /// # Errors
    ///
    /// Returns every one that is not, with the setting that names it.
    pub(super) fn all_set(&self) -> Result<()> {
        ensure!(
            self.missing.is_empty(),
            "--sign needs environment variables that are not set, or are empty: {}",
            self.missing.join(", ")
        );
        Ok(())
    }
}

impl Settings {
    /// Reads `sign`, the manifest's table as `cargo metadata` gives it, for
    /// every system, so that a mistake shows on whichever one the author
    /// uses.
    ///
    /// # Errors
    ///
    /// Returns that the manifest has no such table, or the first mistake in
    /// it.
    pub(super) fn read(sign: &Json) -> Result<Settings> {
        ensure!(
            !sign.is_null(),
            "it has no [package.metadata.hapto.sign], which says how --sign signs a release \
             (docs/first-plugin.md, section 10)"
        );
        let sign = Table::new("package.metadata.hapto.sign".to_owned(), sign)?;
        sign.takes_only(&["macos", "windows"])?;
        Ok(Settings {
            macos: sign.table("macos")?.map(Macos::read).transpose()?,
            windows: sign.table("windows")?.map(Windows::read).transpose()?,
        })
    }
}

impl Macos {
    fn read(table: Table<'_>) -> Result<Macos> {
        table.takes_only(&["identity", "notary-profile", "notary-key"])?;
        let notary = match (table.setting("notary-profile")?, table.table("notary-key")?) {
            (Some(profile), None) => Notary::Profile(profile),
            (None, Some(key)) => {
                key.takes_only(&["file", "id", "issuer"])?;
                Notary::Key {
                    file: key.required("file")?,
                    id: key.required("id")?,
                    issuer: key.setting("issuer")?,
                }
            }
            _ => bail!(
                "[{}] takes either `notary-profile` or `notary-key`, which signs in to Apple's \
                 notary service",
                table.name
            ),
        };
        Ok(Macos {
            identity: table.required("identity")?,
            notary,
        })
    }
}

impl Windows {
    fn read(table: Table<'_>) -> Result<Windows> {
        table.takes_only(&["artifact-signing", "command"])?;
        match (
            table.table("artifact-signing")?,
            table.values.get("command"),
        ) {
            (Some(service), None) => {
                service.takes_only(&["endpoint", "account", "certificate-profile"])?;
                Ok(Windows::ArtifactSigning {
                    endpoint: service.required("endpoint")?,
                    account: service.required("account")?,
                    certificate_profile: service.required("certificate-profile")?,
                })
            }
            (None, Some(command)) => {
                let mut words = command
                    .as_array()
                    .with_context(|| {
                        format!(
                            "`command` in [{}] is an array: a program and its arguments, each a \
                             string",
                            table.name
                        )
                    })?
                    .iter()
                    .map(|word| table.setting_of("command", word));
                let program = words
                    .next()
                    .with_context(|| format!("`command` in [{}] is empty", table.name))??;
                let arguments = words.collect::<Result<Vec<_>>>()?;
                ensure!(
                    arguments.iter().any(|word| word.text.contains(FILE)),
                    "`command` in [{}] has no argument with {FILE}, which stands for the file \
                     to sign",
                    table.name
                );
                Ok(Windows::Command { program, arguments })
            }
            _ => bail!(
                "[{}] takes either `artifact-signing` or `command`",
                table.name
            ),
        }
    }
}

/// A table of the manifest, with the name that messages give it.
struct Table<'a> {
    name: String,
    values: &'a Map<String, Json>,
}

impl<'a> Table<'a> {
    fn new(name: String, value: &'a Json) -> Result<Table<'a>> {
        let Json::Object(values) = value else {
            bail!("`{name}` is a table");
        };
        Ok(Table { name, values })
    }

    /// Refuses a key that is none of `keys`, such as a misspelled one.
    fn takes_only(&self, keys: &[&str]) -> Result<()> {
        for key in self.values.keys() {
            ensure!(
                keys.contains(&key.as_str()),
                "`{key}` is not a key of [{}], which takes {}",
                self.name,
                keys.join(", ")
            );
        }
        Ok(())
    }

    /// Returns the table under `key`, if there is one.
    fn table(&self, key: &str) -> Result<Option<Table<'a>>> {
        self.values
            .get(key)
            .map(|value| Table::new(format!("{}.{key}", self.name), value))
            .transpose()
    }

    /// Returns the setting under `key`, if there is one.
    fn setting(&self, key: &str) -> Result<Option<Setting>> {
        self.values
            .get(key)
            .map(|value| self.setting_of(key, value))
            .transpose()
    }

    /// Returns the setting under `key`, which the table can't do without.
    fn required(&self, key: &str) -> Result<Setting> {
        self.setting(key)?
            .with_context(|| format!("[{}] has no `{key}`", self.name))
    }

    /// Returns `value`, which `key` holds, as a setting: a string that holds
    /// something, and that names a variable when it starts with `env:`.
    fn setting_of(&self, key: &str, value: &Json) -> Result<Setting> {
        // The value may be a password, so the message holds only its kind.
        let text = value.as_str().with_context(|| {
            let kind = match value {
                Json::Bool(_) => "true or false",
                Json::Number(_) => "a number",
                Json::Object(_) => "a table",
                _ => "an array",
            };
            format!(
                "`{key}` in [{}] holds {kind} in place of a string",
                self.name
            )
        })?;
        ensure!(
            !text.is_empty() && text != VARIABLE,
            "`{key}` in [{}] holds {text:?}, which says nothing",
            self.name
        );
        Ok(Setting {
            key: key.to_owned(),
            text: text.to_owned(),
        })
    }
}
