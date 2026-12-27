//! The generated files: what `cargo xtask gen` writes and the drift gate
//! compares.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use hapto_params::{Kind, ParamDecl, ParamSet, ParamSetBuilder};

/// One generated file.
#[derive(Debug)]
pub struct Generated {
    /// Where it lives, from the repository root, with `/` separators.
    pub path: &'static str,
    /// What it holds.
    pub contents: String,
}

/// Returns every file the repository commits that Rust generates.
pub fn generated() -> Vec<Generated> {
    vec![
        Generated {
            path: "page/src/generated/protocol.ts",
            contents: hapto_bridge::typescript::protocol(),
        },
        Generated {
            path: "page/test/generated/params.ts",
            contents: format!(
                "{TEST_PARAMS_HEADER}{}",
                hapto_bridge::param_map(&page_test_params())
            ),
        },
        Generated {
            path: "crates/host/include/hapto.h",
            contents: hapto_host::cabi::header(),
        },
        Generated {
            path: "examples/eq/hapto-juce.cmake",
            contents: hapto_host::cabi::juce_settings::<hapto_example_eq::ExampleEq>(
                "examples/eq/Cargo.toml and src/lib.rs (ExampleEq::INFO)",
            ),
        },
        Generated {
            path: "crates/midi-devices/src/midi_services/bindings.rs",
            contents: midi_services_bindings(),
        },
    ]
}

/// The metadata of Windows MIDI Services' API, from Microsoft's
/// `Windows.Devices.Midi2` package, until the Windows SDK has it.
const MIDI_SERVICES_METADATA: &str = "crates/midi-devices/metadata/Windows.Devices.Midi2.winmd";

/// The types of Windows MIDI Services' API that the MIDI device layer calls.
const MIDI_SERVICES_TYPES: &[&str] = &[
    "Windows.Devices.Midi2.MidiApi",
    "Windows.Devices.Midi2.MidiGroup",
    "Windows.Devices.Midi2.MidiSession",
    "Windows.Devices.Midi2.MidiEndpointConnection",
    "Windows.Devices.Midi2.MidiEndpointConnectionSettings",
    "Windows.Devices.Midi2.MidiMessageReceivedEventArgs",
    "Windows.Devices.Midi2.MidiClock",
    "Windows.Devices.Midi2.Enumeration.MidiEndpointDeviceWatcher",
    "Windows.Devices.Midi2.Enumeration.MidiEndpointDeviceInformation",
    "Windows.Devices.Midi2.Enumeration.MidiEndpointDeviceInformationAddedEventArgs",
    "Windows.Devices.Midi2.Enumeration.MidiEndpointDeviceInformationRemovedEventArgs",
    "Windows.Devices.Midi2.Enumeration.MidiEndpointDeviceInformationUpdatedEventArgs",
    "Windows.Devices.Midi2.Enumeration.MidiEndpointTransportSuppliedInfo",
    "Windows.Devices.Midi2.Enumeration.MidiDeclaredEndpointInfo",
    "Windows.Devices.Midi2.Enumeration.MidiDeclaredStreamConfiguration",
    "Windows.Devices.Midi2.Enumeration.MidiProtocol",
    "Windows.Devices.Midi2.Enumeration.MidiFunctionBlock",
    "Windows.Devices.Midi2.Enumeration.MidiGroupTerminalBlock",
    "Windows.Devices.Midi2.Enumeration.Legacy.MidiLegacyPortDeviceWatcher",
    "Windows.Devices.Midi2.Enumeration.Legacy.MidiLegacyPortDeviceInformation",
    "Windows.Devices.Midi2.Enumeration.Legacy.MidiLegacyPortDeviceInformationAddedEventArgs",
    "Windows.Devices.Midi2.Enumeration.Legacy.MidiLegacyPortDeviceInformationRemovedEventArgs",
    "Windows.Devices.Midi2.Enumeration.Legacy.MidiLegacyPortDeviceInformationUpdatedEventArgs",
    "Windows.Devices.Midi2.Enumeration.MidiDeclaredDeviceIdentity",
    "Windows.Devices.Midi2.Transports.Virtual.MidiVirtualDeviceManager",
    "Windows.Devices.Midi2.Transports.Virtual.MidiVirtualDeviceCreationConfig",
    "Windows.Devices.Midi2.Transports.Virtual.MidiVirtualDevice",
];

/// The types that only the backend's tests call, to make MIDI 2.0 loopback
/// pairs. They are in the same bindings, because a second output of
/// windows-bindgen can't refer to the first's types, which these use.
const MIDI_SERVICES_TEST_TYPES: &[&str] = &[
    "Windows.Devices.Midi2.Transports.Loopback.MidiLoopbackManager",
    "Windows.Devices.Midi2.Transports.Loopback.MidiLoopbackCreationConfig",
    "Windows.Devices.Midi2.Transports.Loopback.MidiLoopbackCreationResponse",
    "Windows.Devices.Midi2.Transports.Loopback.MidiLoopbackEndpointDefinition",
    "Windows.Devices.Midi2.Transports.Loopback.MidiLoopbackRemovalConfig",
    "Windows.Devices.Midi2.Transports.Loopback.MidiLoopbackRemovalResponse",
];

/// Returns the MIDI device layer's bindings to Windows MIDI Services.
///
/// windows-bindgen writes only to a file, so this writes the bindings to a
/// temporary file of each call's own and reads them back.
fn midi_services_bindings() -> String {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let out = std::env::temp_dir().join(format!(
        "hapto-midi-services-bindings-{}-{call}.rs",
        std::process::id()
    ));
    windows_bindgen::builder()
        .input_default()
        .input(crate::root().join(MIDI_SERVICES_METADATA))
        .filters(MIDI_SERVICES_TYPES)
        .filters(MIDI_SERVICES_TEST_TYPES)
        .output(&out)
        .write();
    let text = std::fs::read_to_string(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    let _ = std::fs::remove_file(&out);
    format!("{MIDI_SERVICES_HEADER}{text}")
}

/// The first lines of the bindings, which windows-bindgen doesn't write.
const MIDI_SERVICES_HEADER: &str = "// Generated by `cargo xtask gen` from
// crates/midi-devices/metadata/Windows.Devices.Midi2.winmd. Do not edit.

";

/// The first lines of the page tests' parameter map.
const TEST_PARAMS_HEADER: &str =
    "// Generated by `cargo xtask gen` from the parameter declarations in
// xtask/src/generate.rs (page_test_params). Do not edit.

";

/// Returns the parameters the page's own tests bind.
///
/// They are declared here so the page is typed by a generated map, as a
/// plugin's page is.
#[expect(
    clippy::missing_panics_doc,
    reason = "the four declarations below are fixed and valid, and the drift test builds them"
)]
pub fn page_test_params() -> Arc<ParamSet> {
    let continuous = |start, end, skew_centre| Kind::continuous(start, end, 0.0, skew_centre);
    let param = |key, name, unit, kind, default, bypass: bool| {
        let decl = ParamDecl::new(key, name, kind, default).with_unit(unit);
        if bypass { decl.as_bypass() } else { decl }
    };
    let mut builder = ParamSetBuilder::new();
    for decl in [
        param(
            "gain",
            "Gain",
            "dB",
            continuous(-60.0, 12.0, Some(-12.0)),
            0.0,
            false,
        ),
        param("pan", "Pan", "", continuous(-1.0, 1.0, None), 0.0, false),
        param(
            "mode",
            "Mode",
            "",
            Kind::Choice(&["Clean", "Warm"]),
            0.0,
            false,
        ),
        param("bypass", "Bypass", "", Kind::Bool, 0.0, true),
    ] {
        builder
            .add(decl)
            .expect("the page test parameters are valid");
    }
    builder.build()
}
