//! The record that `export_au!` puts in the binary holds the component's
//! type, codes, vendor and name, then its tags, which are the category's tag
//! followed by Apple's standard tag for each feature that has one. A record's
//! bytes match the golden record that `cargo hapto`'s tests parse.

use super::{Effect, MidiEffect, Synth};
use crate::au::record::record_of;
use crate::au::{record, record_len};
use crate::{Feature, Plugin, PluginInfo};

/// The fields of a record, each without the NUL that ends it.
fn fields(record: &[u8]) -> Vec<&str> {
    let text = std::str::from_utf8(record).expect("UTF-8");
    let text = text.strip_suffix('\0').expect("ended by a NUL");
    text.split('\0').collect()
}

#[test]
fn the_record_names_the_component_s_type_and_codes_and_the_plugin() {
    let effect = record::<Effect, { record_len::<Effect>() }>();
    assert_eq!(
        fields(&effect),
        [
            "hapto-au 1",
            "aufx",
            "efct",
            "Hapt",
            "Hapto",
            "Effect",
            "Effects"
        ]
    );
    let midi = record::<MidiEffect, { record_len::<MidiEffect>() }>();
    assert_eq!(fields(&midi)[1..4], ["aumf", "mfct", "Hapt"]);
    let synth = record::<Synth, { record_len::<Synth>() }>();
    let synth = fields(&synth);
    assert_eq!(synth[1..4], ["aumu", "synt", "Hapt"]);
    assert_eq!(synth.last(), Some(&"Synthesizer"));
}

#[test]
fn each_feature_with_a_standard_tag_adds_it_after_the_category_s() {
    let info = PluginInfo {
        features: &[
            Feature::Equalizer,
            Feature::Mastering,
            Feature::Dynamics,
            Feature::Spatial,
            Feature::PitchShift,
        ],
        ..Effect::INFO
    };
    let record = record_of(&info, *b"aufx");
    assert_eq!(
        fields(&record)[6..],
        ["Effects", "Equalizer", "Dynamics", "Imaging", "Pitch"]
    );
}

/// The golden record, which `cargo hapto`'s tests parse too, so the two
/// crates' copies of the format can't drift apart unseen.
const GOLDEN: &[u8] = include_bytes!("../../../tests/fixtures/au_record.bin");

#[test]
fn a_record_matches_the_golden_record_that_cargo_hapto_reads() {
    let info = PluginInfo {
        features: &[Feature::Sampler, Feature::Piano],
        ..Synth::INFO
    };
    let record = record_of(&info, *b"aumu");
    assert_eq!(
        record,
        GOLDEN,
        "{:?} against {:?}",
        String::from_utf8_lossy(&record),
        String::from_utf8_lossy(GOLDEN)
    );
}
