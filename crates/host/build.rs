//! Sets the crate's cfgs, so each set of exporters that the code gates on is
//! named once:
//!
//! - `hapto_au` where the Audio Units exporter builds, which is with the `au`
//!   feature on macOS, the only system that loads Audio Units.
//! - `hapto_exporter` where any exporter builds (VST3, the C interface, the
//!   standalone app or Audio Units).
//! - `hapto_editor` where an exporter that shows the plugin's editor builds
//!   (VST3, the standalone app or Audio Units).
//! - `hapto_hosted` where an exporter that a host loads builds (VST3, the C
//!   interface or Audio Units), so every exporter but the standalone app.
//! - `hapto_native_format` where a plugin format that Hapto implements in Rust
//!   builds (VST3 or Audio Units). The C interface is left out, because JUCE
//!   implements the format that its host loads.
//! - `hapto_main_thread` where an exporter can run a host's call on the
//!   process's main thread (Audio Units, or the C interface on macOS).

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let feature = |name: &str| std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some();
    let macos = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos");
    let au = macos && feature("AU");
    let (vst3, cabi, standalone) = (feature("VST3"), feature("CABI"), feature("STANDALONE"));
    let cfgs = [
        ("hapto_au", au),
        ("hapto_exporter", vst3 || cabi || standalone || au),
        ("hapto_editor", vst3 || standalone || au),
        ("hapto_hosted", vst3 || cabi || au),
        ("hapto_native_format", vst3 || au),
        ("hapto_main_thread", au || (macos && cabi)),
    ];
    for (cfg, set) in cfgs {
        println!("cargo::rustc-check-cfg=cfg({cfg})");
        if set {
            println!("cargo::rustc-cfg={cfg}");
        }
    }
}
