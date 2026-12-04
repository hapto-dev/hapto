//! A component's record reads as the component that `export_au!` described,
//! from a module's section, and a record of another format or cut short is
//! refused. This side parses the same golden record that `hapto-host`'s
//! tests compare `export_au!`'s records with, and names the same section and
//! factory. The bundle's `AudioComponents` entry and version follow Apple's
//! keys.

use super::{Component, FACTORY, SECTION, SEGMENT, version_number};
use crate::bundle::format::section::tests::{Load, module};
use crate::bundle::plist::{Value, document};
use crate::tests::temp;

/// The golden record, which `hapto-host`'s tests check that `export_au!`
/// writes for a plugin of theirs, so the two crates' copies of the format
/// can't drift apart unseen. It lives with the crate that writes the format.
const GOLDEN: &[u8] = include_bytes!("../../../../host/tests/fixtures/au_record.bin");

/// The source of `export_au!`, which names the section and the factory.
const EXPORT_AU: &str = include_str!("../../../../host/src/au_export.rs");

/// The record that `export_au!` writes for the example gain.
const GAIN: &[u8] = b"hapto-au 1\0aumf\0SmGn\0Hapt\0Hapto\0Hapto Example Gain\0Effects\0";

#[test]
fn the_golden_record_reads_as_the_component_that_it_describes() {
    let component = Component::parse(GOLDEN).expect("a record");
    assert_eq!(
        component,
        Component {
            kind: "aumu".into(),
            subtype: "synt".into(),
            manufacturer: "Hapt".into(),
            vendor: "Hapto".into(),
            name: "Synth".into(),
            tags: vec!["Synthesizer".into(), "Sampler".into()],
        }
    );
    assert_eq!(component.codes(), ["aumu", "synt", "Hapt"]);
}

#[test]
fn the_section_and_the_factory_are_the_ones_that_export_au_names() {
    let section = format!("link_section = \"{SEGMENT},{SECTION}\"");
    assert!(EXPORT_AU.contains(&section), "{section}");
    let factory = format!("fn {FACTORY}(");
    assert!(EXPORT_AU.contains(&factory), "{factory}");
}

#[test]
fn a_record_of_another_format_or_cut_short_is_refused() {
    let refused = |record: &[u8]| format!("{:#}", Component::parse(record).expect_err("refused"));
    assert!(
        refused(b"hapto-au 2\0aumf\0SmGn\0Hapt\0Hapto\0Gain\0").contains("\"hapto-au 2\""),
        "another format"
    );
    assert!(
        refused(b"hapto-au 1\0aumf\0SmGn\0").contains("manufacturer"),
        "cut short"
    );
    assert!(
        refused(b"hapto-au 1\0aumf").contains("no end"),
        "no NUL at its end"
    );
}

#[test]
fn a_module_s_record_is_read_from_its_section_and_one_without_has_none() {
    let dir = temp("component");
    std::fs::create_dir_all(&dir).expect("made");
    let (with, without) = (dir.join("with"), dir.join("without"));
    let data = [("__data", &b"other"[..]), (SECTION, GOLDEN)];
    std::fs::write(&with, module(&[Load::Segment(SEGMENT, &data)])).expect("written");
    std::fs::write(&without, module(&[Load::Segment(SEGMENT, &data[..1])])).expect("written");
    let read = Component::read(&with);
    let none = Component::read(&without);
    let missing = Component::read(&dir.join("missing"));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        read.expect("readable"),
        Some(Component::parse(GOLDEN).unwrap())
    );
    assert_eq!(none.expect("readable"), None);
    assert!(
        format!("{:#}", missing.expect_err("no file")).contains("missing"),
        "names the file"
    );
}

#[test]
fn the_entry_holds_apple_s_keys_in_order_with_the_codes_hosts_look_up() {
    let component = Component::parse(GAIN).expect("a record");
    let entry = component.entry(0x01_02_03);
    assert_eq!(
        entry,
        Value::Dict(vec![
            ("type", Value::string("aumf")),
            ("subtype", Value::string("SmGn")),
            ("manufacturer", Value::string("Hapt")),
            ("name", Value::string("Hapto: Hapto Example Gain")),
            ("version", Value::Integer(0x01_02_03)),
            ("factoryFunction", Value::string("HaptoAudioUnitFactory")),
            ("tags", Value::Array(vec![Value::string("Effects")])),
        ])
    );
    let text = document(&entry);
    assert!(
        text.contains("\t<key>version</key>\n\t<integer>66051</integer>\n"),
        "{text}"
    );
}

#[test]
fn a_version_packs_into_the_number_that_audio_units_take() {
    assert_eq!(version_number("0.1.0"), Some(0x0100));
    assert_eq!(version_number("1.2.3"), Some(0x01_02_03));
    assert_eq!(version_number("2"), Some(0x02_00_00));
    assert_eq!(version_number("65535.255.255"), Some(0xFFFF_FFFF));
    for refused in ["1.256.0", "1.0.256", "65536.0.0", "1.x.0", ""] {
        assert_eq!(version_number(refused), None, "{refused}");
    }
}
