//! A parameter's own text: every shell's host shows what the declaration's
//! format writes and reads typed text through its parse, and a format or a
//! parse that panics is a fault of the call that asked.

use hapto_params::{Declarer, FloatDecl, Params, text};

use super::{Adder, Probe, Shell};
use crate::{Parts, Plugin, PluginInfo, ProcessSetup};

/// The gain where the fader mutes, which its range starts at too.
const FLOOR: f32 = -60.0;

/// A gain whose bottom shows as -inf, with dB after it.
struct Fader;

impl Params for Fader {
    fn declare(p: &mut Declarer) -> Self {
        p.add(
            FloatDecl::new("gain", "Gain", FLOOR..=12.0, 0.0)
                .with_step(0.1)
                .with_unit("dB")
                .with_format(|db| text::decibels(db, FLOOR))
                .with_parse(text::parse_decibels)
                .checked(),
        );
        Fader
    }
}

/// A plugin whose gain has a text of its own.
struct Texted;

impl Plugin for Texted {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Fader;
    type Processor = Adder;

    fn new(_: Fader, _: Parts) -> Self {
        Texted
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        unreachable!("never activated")
    }
}

/// A format with a bug.
fn garbled(_: f32) -> String {
    panic!("a format's bug")
}

/// A parse with a bug.
fn misread(_: &str) -> Option<f32> {
    panic!("a parse's bug")
}

/// A gain whose format and parse panic.
struct Broken;

impl Params for Broken {
    fn declare(p: &mut Declarer) -> Self {
        p.add(
            FloatDecl::new("gain", "Gain", 0.0..=10.0, 0.0)
                .with_format(garbled)
                .with_parse(misread),
        );
        Broken
    }
}

/// A plugin whose gain's text panics.
struct Garbled;

impl Plugin for Garbled {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Broken;
    type Processor = Adder;

    fn new(_: Broken, _: Parts) -> Self {
        Garbled
    }

    fn activate(&mut self, _: &ProcessSetup) -> Adder {
        unreachable!("never activated")
    }
}

through_every_shell!(
    Texted:
    a_declaration_s_format_and_parse_are_what_the_host_shows_and_reads,
);

through_every_shell!(
    Garbled:
    a_format_or_a_parse_that_panics_is_a_fault_of_the_call_that_asked,
);

fn a_declaration_s_format_and_parse_are_what_the_host_shows_and_reads<S: Shell>() {
    let host = S::create();
    // The text without the unit, which a host shows beside it.
    assert_eq!(host.text(0.0).as_deref(), Some("-inf"));
    assert_eq!(host.text(0.75).as_deref(), Some("-6.0"));
    assert_eq!(host.text(1.0).as_deref(), Some("12.0"));
    // Between two steps: the format is given the value snapped.
    assert_eq!(host.text(0.7501).as_deref(), Some("-6.0"));

    // The parse reads text with the unit after it, and -inf as the bottom.
    assert_eq!(host.parse("-6 dB"), Some(0.75));
    assert_eq!(host.parse("-inf"), Some(0.0));
    assert_eq!(host.parse("loud"), None, "text that names no value");
    assert_eq!(host.parse("99"), Some(1.0), "past the top: the top");
    assert_eq!(host.gain(), 60.0 / 72.0, "neither call writes the gain");
}

fn a_format_or_a_parse_that_panics_is_a_fault_of_the_call_that_asked<S: Shell>() {
    let host = S::create();
    host.expect_faults(2);
    assert_eq!(host.text(0.5), None);
    assert_eq!(host.parse("5"), None);
    // The instance goes on.
    assert_eq!(host.gain(), 0.0);
}
