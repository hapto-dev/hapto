//! The manifest's signing table is read for both systems, each mistake in it
//! is named, and one message names every environment variable that is missing.

use std::ffi::OsString;

use serde_json::{Value as Json, json};

use super::{Macos, Notary, Setting, Settings, Variables, Windows};

fn setting(key: &str, text: &str) -> Setting {
    Setting {
        key: key.to_owned(),
        text: text.to_owned(),
    }
}

fn refusal(sign: &Json) -> String {
    let refused = Settings::read(sign).expect_err("a mistake");
    format!("{refused:#}")
}

#[test]
fn the_table_is_read_for_both_systems() {
    let read = Settings::read(&json!({
        "macos": { "identity": "Example (ABCDE12345)", "notary-profile": "env:PROFILE" },
        "windows": {
            "artifact-signing": {
                "endpoint": "https://eus.codesigning.azure.net",
                "account": "example",
                "certificate-profile": "release"
            }
        }
    }))
    .expect("both tables");
    assert_eq!(
        read,
        Settings {
            macos: Some(Macos {
                identity: setting("identity", "Example (ABCDE12345)"),
                notary: Notary::Profile(setting("notary-profile", "env:PROFILE")),
            }),
            windows: Some(Windows::ArtifactSigning {
                endpoint: setting("endpoint", "https://eus.codesigning.azure.net"),
                account: setting("account", "example"),
                certificate_profile: setting("certificate-profile", "release"),
            }),
        }
    );
}

#[test]
fn the_notary_s_key_and_a_command_are_read() {
    let read = Settings::read(&json!({
        "macos": { "identity": "Example", "notary-key": { "file": "key.p8", "id": "K1" } },
        "windows": { "command": ["sign", "--pin", "env:PIN", "{file}"] }
    }))
    .expect("both tables");
    let Some(Macos {
        notary: Notary::Key { file, id, issuer },
        ..
    }) = read.macos
    else {
        panic!("a key");
    };
    assert_eq!((file, id), (setting("file", "key.p8"), setting("id", "K1")));
    assert_eq!(issuer, None, "a person's own key has no issuer");
    let words = ["--pin", "env:PIN", "{file}"].map(|word| setting("command", word));
    assert_eq!(
        read.windows,
        Some(Windows::Command {
            program: setting("command", "sign"),
            arguments: words.to_vec(),
        })
    );
}

#[test]
fn a_mistake_names_the_table_and_the_key() {
    let macos = "[package.metadata.hapto.sign.macos]";
    let windows = "[package.metadata.hapto.sign.windows]";
    let service = "[package.metadata.hapto.sign.windows.artifact-signing]";
    for (sign, words) in [
        (Json::Null, ["no [package.metadata.hapto.sign]", ""]),
        (
            json!(true),
            ["`package.metadata.hapto.sign` is a table", ""],
        ),
        (
            json!({ "linux": {} }),
            ["`linux` is not a key", "macos, windows"],
        ),
        (
            json!({ "macos": { "notary-profile": "p" } }),
            [macos, "has no `identity`"],
        ),
        (
            json!({ "macos": { "identity": "i" } }),
            [macos, "either `notary-profile` or `notary-key`"],
        ),
        (
            json!({ "macos": { "identity": "i", "notary-profile": "p", "notary-key": {} } }),
            [macos, "either `notary-profile` or `notary-key`"],
        ),
        (
            json!({ "macos": { "identiy": "i" } }),
            [macos, "`identiy` is not a key"],
        ),
        (
            json!({ "macos": { "identity": 7, "notary-profile": "p" } }),
            [macos, "`identity`"],
        ),
        (
            json!({ "macos": { "identity": "env:", "notary-profile": "p" } }),
            [macos, "`identity`"],
        ),
        (
            json!({ "windows": {} }),
            [windows, "either `artifact-signing` or `command`"],
        ),
        (
            json!({ "windows": { "artifact-signing": { "endpoint": "e", "account": "a" } } }),
            [service, "has no `certificate-profile`"],
        ),
        (
            json!({ "windows": { "command": "sign {file}" } }),
            [windows, "`command`"],
        ),
        (
            json!({ "windows": { "command": [] } }),
            [windows, "is empty"],
        ),
        (
            json!({ "windows": { "command": ["sign", 7] } }),
            [windows, "holds a number in place of a string"],
        ),
        (
            json!({ "windows": { "command": ["{file}", "sign"] } }),
            [windows, "no argument with {file}"],
        ),
    ] {
        let message = refusal(&sign);
        for word in words {
            assert!(message.contains(word), "{word} in: {message}");
        }
    }
}

#[test]
fn one_message_names_each_variable_that_is_not_set() {
    let environment = |name: &str| match name {
        "IDENTITY" => Some(OsString::from("Example")),
        "EMPTY" => Some(OsString::new()),
        _ => None,
    };
    let mut variables = Variables::new(&environment);
    assert_eq!(
        variables.value(&setting("identity", "env:IDENTITY")),
        "Example"
    );
    assert_eq!(variables.value(&setting("identity", "Example")), "Example");
    variables.all_set().expect("each is set");
    variables.value(&setting("id", "env:EMPTY"));
    variables.value(&setting("issuer", "env:UNSET"));
    let missing = format!("{:#}", variables.all_set().expect_err("two are not"));
    for words in ["EMPTY, which `id` names", "UNSET, which `issuer` names"] {
        assert!(missing.contains(words), "{words} in: {missing}");
    }
    assert!(!missing.contains("IDENTITY"), "{missing}");
}
