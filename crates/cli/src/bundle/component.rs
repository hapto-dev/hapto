//! A plugin's Audio Units component, as the record in its module describes
//! it. `export_au!` puts the record in the module, and the component's
//! `Info.plist` takes its `AudioComponents` entry from the record, so the
//! entry matches the code.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

use super::format::section::mach_o_section;
use super::plist::Value;

/// The segment that holds the record, as `export_au!` names it.
const SEGMENT: &str = "__DATA";

/// The record's section in [`SEGMENT`], as `export_au!` names it.
const SECTION: &str = "__hapto_au";

/// The record's first field, which names its format and its version.
const FORMAT: &str = "hapto-au 1";

/// The factory function that `export_au!` exports, which the entry names.
const FACTORY: &str = "HaptoAudioUnitFactory";

/// An Audio Units component, as the module's record describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Component {
    /// The type code: `aufx`, `aumf` or `aumu`.
    kind: String,
    subtype: String,
    manufacturer: String,
    /// The vendor's name, which hosts show before the plugin's.
    vendor: String,
    /// The plugin's name.
    name: String,
    /// Apple's standard tags for the component, such as `Effects`.
    tags: Vec<String>,
}

impl Component {
    /// Returns the component that the module at `path` records, or `None`
    /// when the module exports no Audio Unit. `path` is a 64-bit Mach-O file
    /// for one processor, as a build for one target writes.
    ///
    /// # Errors
    ///
    /// Returns why the file or its record could not be read.
    pub(super) fn read(path: &Path) -> Result<Option<Component>> {
        let file = fs::read(path).with_context(|| path.display().to_string())?;
        mach_o_section(&file, SEGMENT, SECTION)
            .and_then(|record| record.map(Component::parse).transpose())
            .with_context(|| format!("{}: its Audio Units record", path.display()))
    }

    /// Returns the component that `record` describes.
    ///
    /// # Errors
    ///
    /// Returns an error for a record of another format, or one cut short.
    pub(crate) fn parse(record: &[u8]) -> Result<Component> {
        let text = std::str::from_utf8(record).context("the record isn't UTF-8")?;
        let text = text
            .strip_suffix('\0')
            .context("the record's last field has no end")?;
        let mut fields = text.split('\0');
        let format = fields.next().unwrap_or_default();
        ensure!(
            format == FORMAT,
            "the record's format is {format:?}, but this cargo hapto reads {FORMAT:?}: build \
             cargo hapto from the Hapto that the plugin builds with"
        );
        let mut next = |what: &str| {
            fields
                .next()
                .map(str::to_owned)
                .with_context(|| format!("the record ends before the component's {what}"))
        };
        Ok(Component {
            kind: next("type")?,
            subtype: next("subtype")?,
            manufacturer: next("manufacturer")?,
            vendor: next("vendor")?,
            name: next("name")?,
            tags: fields.map(str::to_owned).collect(),
        })
    }

    /// Returns the component's entry in its bundle's `AudioComponents`, with
    /// `version` as [`version_number`] packs it.
    pub(super) fn entry(&self, version: u32) -> Value {
        Value::Dict(vec![
            ("type", Value::string(&self.kind)),
            ("subtype", Value::string(&self.subtype)),
            ("manufacturer", Value::string(&self.manufacturer)),
            (
                "name",
                Value::string(format!("{}: {}", self.vendor, self.name)),
            ),
            ("version", Value::Integer(version)),
            ("factoryFunction", Value::string(FACTORY)),
            (
                "tags",
                Value::Array(self.tags.iter().map(Value::string).collect()),
            ),
        ])
    }

    /// Returns the type, subtype and manufacturer codes, which name the
    /// component to `auval`.
    pub(crate) fn codes(&self) -> [&str; 3] {
        [&self.kind, &self.subtype, &self.manufacturer]
    }
}

/// Returns a version such as `1.2.3` as the number that an Audio Units entry
/// takes, with the major version in the high 16 bits, then the minor version
/// and the patch in 8 bits each. Returns `None` when a part isn't a number or
/// is too large for its bits.
pub(super) fn version_number(version: &str) -> Option<u32> {
    let mut parts = version.split('.').map(str::parse::<u32>);
    let mut next = || parts.next().unwrap_or(Ok(0)).ok();
    let (major, minor, patch) = (next()?, next()?, next()?);
    (major <= 0xFFFF && minor <= 0xFF && patch <= 0xFF)
        .then_some((major << 16) | (minor << 8) | patch)
}
