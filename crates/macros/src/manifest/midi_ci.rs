//! `midi_ci!`, which reads a plugin's MIDI-CI identity from the `midi-ci` key
//! of `[package.metadata.hapto]`, with its software revision from the
//! package's version, as `manifest_info!` reads the rest of the plugin's
//! identity.
//!
//! A manifest without the key names no identity, so the plugin takes no part
//! in MIDI-CI. A key that is there is checked as `manifest_info!` checks its
//! own, each mistake refused while compiling with its line.

use std::path::Path;

use proc_macro2::{Span, TokenStream as Tokens};
use quote::quote;
use syn::Error;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use super::{Mistake, Reader, Table, entry, kind, refusal};

/// The key of `[package.metadata.hapto]` that `midi_ci!` reads.
pub(super) const KEY: &str = "midi-ci";

/// The keys of `midi-ci`.
const FIELDS: &[&str] = &["manufacturer", "family", "model"];

/// How the key is written, for the messages.
const EXAMPLE: &str = "{ manufacturer = [0x7D], family = 1, model = 1 }";

/// A plugin's MIDI-CI identity, as its manifest gives it.
#[derive(Debug, Default, PartialEq)]
struct Identity {
    manufacturer: [u8; 3],
    family: u16,
    model: u16,
    revision: [u8; 4],
}

/// The `Option<hapto_host::ci::Identity>` that the manifest names.
pub(crate) fn expand(input: Tokens) -> syn::Result<Tokens> {
    if !input.is_empty() {
        return Err(Error::new_spanned(
            input,
            "midi_ci! takes nothing: it reads the `midi-ci` key of the manifest",
        ));
    }
    let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        return Err(Error::new(
            Span::call_site(),
            "midi_ci! reads the manifest that cargo names in CARGO_MANIFEST_DIR: build with cargo",
        ));
    };
    let path = Path::new(&dir).join("Cargo.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|error| Error::new(Span::call_site(), format!("{}: {error}", path.display())))?;
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    match read(&text, &version) {
        Ok(identity) => Ok(tokens(identity.as_ref(), &path)),
        Err(mistakes) => Err(refusal(&path, mistakes)),
    }
}

/// The expression for `identity`.
fn tokens(identity: Option<&Identity>, manifest: &Path) -> Tokens {
    let manifest = proc_macro2::Literal::string(&manifest.to_string_lossy());
    let value = match identity {
        None => quote! { ::core::option::Option::None },
        Some(Identity {
            manufacturer,
            family,
            model,
            revision,
        }) => quote! {
            ::core::option::Option::Some(::hapto_host::ci::Identity {
                manufacturer: [#(#manufacturer),*],
                family: #family,
                model: #model,
                revision: [#(#revision),*],
            })
        },
    };
    quote! {
        {
            // Cargo builds the crate again when a file it includes changes.
            const _: &str = ::core::include_str!(#manifest);
            #value
        }
    }
}

/// Reads the identity from `manifest`, the text of a whole `Cargo.toml`,
/// with the revision from `version`; or returns every mistake in either.
fn read(manifest: &str, version: &str) -> Result<Option<Identity>, Vec<Mistake>> {
    let document = DeTable::parse(manifest).map_err(|error| {
        vec![Mistake {
            line: None,
            message: error.to_string(),
        }]
    })?;
    let mut reader = Reader {
        text: manifest,
        mistakes: Vec::new(),
    };
    let mut table = document.get_ref();
    for key in ["package", "metadata", "hapto"] {
        match entry(table, key).map(|(_, value)| value.get_ref()) {
            Some(DeValue::Table(inner)) => table = inner,
            _ => return Ok(None),
        }
    }
    let Some((name, value)) = entry(table, KEY) else {
        return Ok(None);
    };
    let line = reader.line(name.span());
    let DeValue::Table(fields) = value.get_ref() else {
        let message = format!(
            "`{KEY}` is a table, {EXAMPLE}, not {}",
            kind(value.get_ref())
        );
        reader.refuse(line, message);
        return Err(reader.mistakes);
    };
    let fields = Table {
        table: fields,
        line,
        name: "`midi-ci`",
    };
    reader.unknown(fields, FIELDS, "a key of `midi-ci`");
    let identity = Identity {
        manufacturer: manufacturer(&mut reader, fields),
        family: field14(&mut reader, fields, "family"),
        model: field14(&mut reader, fields, "model"),
        revision: revision(&mut reader, version, line),
    };
    if reader.mistakes.is_empty() {
        Ok(Some(identity))
    } else {
        Err(reader.mistakes)
    }
}

/// Reads `manufacturer`, a SysEx manufacturer ID of one byte or three. A
/// one-byte ID is 0x01 to 0x7D, because 0x00 starts a three-byte ID and 0x7E
/// and 0x7F are universal SysEx, and goes on the wire with two zero bytes
/// after it. A three-byte ID is 0x00 and two bytes that aren't both 0x00.
fn manufacturer(reader: &mut Reader<'_>, fields: Table<'_, '_>) -> [u8; 3] {
    let what = "the SysEx manufacturer ID, one byte or three, such as [0x7D] or [0x00, 0x21, 0x09]";
    let Some((name, value)) = entry(fields.table, "manufacturer") else {
        let message = format!("`midi-ci` has no `manufacturer`: {what}");
        reader.refuse(fields.line, message);
        return [0; 3];
    };
    let line = reader.line(name.span());
    let DeValue::Array(bytes) = value.get_ref() else {
        let message = format!(
            "`manufacturer` is an array, {what}, not {}",
            kind(value.get_ref())
        );
        reader.refuse(line, message);
        return [0; 3];
    };
    let bytes: Vec<Option<u64>> = bytes.iter().map(integer).collect();
    match bytes.as_slice() {
        [Some(id @ 0x01..=0x7D)] => [*id as u8, 0, 0],
        [Some(0), Some(b @ 0..=0x7F), Some(c @ 0..=0x7F)] if (*b, *c) != (0, 0) => {
            [0, *b as u8, *c as u8]
        }
        [_] => {
            let message = "`manufacturer`'s one byte is a number from 0x01 to 0x7D, because 0x00 \
                           starts a three-byte ID and 0x7E and 0x7F are universal SysEx"
                .to_owned();
            reader.refuse(line, message);
            [0; 3]
        }
        [_, _, _] => {
            let message = "`manufacturer`'s three bytes are 0x00 and two numbers from 0 to 0x7F \
                           that aren't both 0"
                .to_owned();
            reader.refuse(line, message);
            [0; 3]
        }
        _ => {
            let message = format!(
                "`manufacturer` has {} bytes, where a SysEx manufacturer ID has one or three",
                bytes.len()
            );
            reader.refuse(line, message);
            [0; 3]
        }
    }
}

/// Reads `key`, a number of 14 bits.
fn field14(reader: &mut Reader<'_>, fields: Table<'_, '_>, key: &str) -> u16 {
    let Some((name, value)) = entry(fields.table, key) else {
        let message = format!("`midi-ci` has no `{key}`: a number from 0 to 0x3FFF");
        reader.refuse(fields.line, message);
        return 0;
    };
    let line = reader.line(name.span());
    match integer(value) {
        Some(number @ 0..=0x3FFF) => number as u16,
        _ => {
            let message =
                format!("`{key}` is a number from 0 to 0x3FFF, which MIDI-CI sends in 14 bits");
            reader.refuse(line, message);
            0
        }
    }
}

/// Returns the software revision for `version`, each part a byte of 7
/// bits: major, minor and patch, and then the number at the end of a
/// pre-release, such as 3 for `1.0.0-beta.3` and 1 for `1.0.0-rc1`, or 0.
///
/// So each pre-release with a number reports a revision of its own. A
/// release and a pre-release without a number, such as `1.0.0-alpha`, both
/// report 0 there. Build metadata after a `+` changes nothing.
fn revision(reader: &mut Reader<'_>, version: &str, line: Option<usize>) -> [u8; 4] {
    let byte = |part: &str| part.parse::<u8>().ok().filter(|part| *part <= 0x7F);
    let release = version.split('+').next().unwrap_or_default();
    let (numbers, pre) = release.split_once('-').unwrap_or((release, ""));
    let digits = pre.len() - pre.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let pre = match &pre[pre.len() - digits..] {
        "" => Some(0),
        number => byte(number),
    };
    let parts: Vec<Option<u8>> = numbers.split('.').map(byte).collect();
    match (parts.as_slice(), pre) {
        ([Some(major), Some(minor), Some(patch)], Some(pre)) => [*major, *minor, *patch, pre],
        _ => {
            let message = format!(
                "the package's version `{version}` becomes MIDI-CI's software revision, so its \
                 major, minor and patch are each 0 to 127, and so is a number at the end of a \
                 pre-release"
            );
            reader.refuse(line, message);
            [0; 4]
        }
    }
}

/// Returns a TOML integer that isn't negative, or `None` for another value.
fn integer(value: &Spanned<DeValue<'_>>) -> Option<u64> {
    let DeValue::Integer(number) = value.get_ref() else {
        return None;
    };
    let digits = number.as_str().replace('_', "");
    u64::from_str_radix(&digits, number.radix()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A manifest whose `[package.metadata.hapto]` has `midi-ci = key`.
    fn with(key: &str) -> String {
        format!(
            "[package]\nname = \"probe\"\nversion = \"0.1.0\"\n\n[package.metadata.hapto]\n\
             name = \"Probe\"\nmidi-ci = {key}\n"
        )
    }

    /// The messages of the mistakes in `manifest`, each after its line
    /// number and a colon.
    fn mistakes(manifest: &str, version: &str) -> Vec<String> {
        read(manifest, version)
            .expect_err("the manifest is refused")
            .into_iter()
            .map(|mistake| match mistake.line {
                Some(line) => format!("{line}: {}", mistake.message),
                None => mistake.message,
            })
            .collect()
    }

    #[test]
    fn the_key_reads_as_the_identity_with_the_version_as_its_revision() {
        let one = read(
            &with("{ manufacturer = [0x7D], family = 1, model = 0x3FFF }"),
            "1.2.3",
        );
        assert_eq!(
            one,
            Ok(Some(Identity {
                manufacturer: [0x7D, 0, 0],
                family: 1,
                model: 0x3FFF,
                revision: [1, 2, 3, 0],
            }))
        );
        let three = read(
            &with("{ manufacturer = [0, 0x21, 0x09], family = 2, model = 3 }"),
            "0.1.0",
        );
        assert_eq!(
            three.map(|found| found.map(|id| id.manufacturer)),
            Ok(Some([0, 0x21, 0x09]))
        );
    }

    #[test]
    fn a_pre_release_reports_its_number_in_the_fourth_byte() {
        let key = with("{ manufacturer = [0x7D], family = 1, model = 1 }");
        let revision = |version| read(&key, version).map(|found| found.map(|id| id.revision));
        for (version, expected) in [
            ("1.0.0-beta.3", [1, 0, 0, 3]),
            ("0.2.0-rc12", [0, 2, 0, 12]),
            ("1.0.0-alpha", [1, 0, 0, 0]),
            ("1.2.3+build.5", [1, 2, 3, 0]),
            ("1.2.3-beta.4+build.5", [1, 2, 3, 4]),
        ] {
            assert_eq!(revision(version), Ok(Some(expected)), "{version}");
        }
        assert_eq!(
            mistakes(&key, "1.0.0-beta.200"),
            [
                "7: the package's version `1.0.0-beta.200` becomes MIDI-CI's software revision, so \
                 its major, minor and patch are each 0 to 127, and so is a number at the end of a \
                 pre-release"
            ]
        );
    }

    #[test]
    fn a_manifest_without_the_key_or_the_table_names_no_identity() {
        let without = "[package]\nname = \"gain\"\nversion = \"0.1.0\"\n\n[package.metadata.hapto]\nname = \"Gain\"\n";
        assert_eq!(read(without, "0.1.0"), Ok(None));
        assert_eq!(read("[package]\nname = \"bare\"\n", "0.1.0"), Ok(None));
    }

    #[test]
    fn every_mistake_is_refused_on_its_line() {
        assert_eq!(
            mistakes(&with("\"0x7D\""), "0.1.0"),
            [
                "7: `midi-ci` is a table, { manufacturer = [0x7D], family = 1, model = 1 }, not a string"
            ]
        );
        assert_eq!(
            mistakes(
                &with("{ manufacturer = [0x7D, 1], family = 0x4000, model = 1, serial = 2 }"),
                "0.1.0"
            ),
            [
                "7: `serial` is not a key of `midi-ci`: they are manufacturer, family and model",
                "7: `manufacturer` has 2 bytes, where a SysEx manufacturer ID has one or three",
                "7: `family` is a number from 0 to 0x3FFF, which MIDI-CI sends in 14 bits",
            ]
        );
        assert_eq!(
            mistakes(&with("{ manufacturer = [0x80], model = 1 }"), "0.1.0"),
            [
                "7: `manufacturer`'s one byte is a number from 0x01 to 0x7D, because 0x00 starts a \
                 three-byte ID and 0x7E and 0x7F are universal SysEx",
                "7: `midi-ci` has no `family`: a number from 0 to 0x3FFF",
            ]
        );
        for one in ["[0]", "[0x7E]", "[0x7F]"] {
            let key = format!("{{ manufacturer = {one}, family = 1, model = 1 }}");
            assert_eq!(mistakes(&with(&key), "0.1.0").len(), 1, "{one}");
        }
        for three in ["[0x41, 0x10, 0x42]", "[0, 0, 0]", "[0, 0x80, 1]"] {
            let key = format!("{{ manufacturer = {three}, family = 1, model = 1 }}");
            assert_eq!(
                mistakes(&with(&key), "0.1.0"),
                [
                    "7: `manufacturer`'s three bytes are 0x00 and two numbers from 0 to 0x7F that \
                     aren't both 0"
                ],
                "{three}"
            );
        }
        // A table of its own reports each field on its own line.
        let table = "[package]\nname = \"probe\"\nversion = \"0.1.0\"\n\n\
                     [package.metadata.hapto.midi-ci]\nmanufacturer = [0x7D]\nmodel = 1\n\
                     family = 0x4000\n";
        assert_eq!(
            mistakes(table, "0.1.0"),
            ["8: `family` is a number from 0 to 0x3FFF, which MIDI-CI sends in 14 bits"]
        );
        assert_eq!(
            mistakes(
                &with("{ manufacturer = [0x7D], family = 1, model = 1 }"),
                "1.200.0"
            ),
            [
                "7: the package's version `1.200.0` becomes MIDI-CI's software revision, so its \
                 major, minor and patch are each 0 to 127, and so is a number at the end of a \
                 pre-release"
            ]
        );
    }
}
