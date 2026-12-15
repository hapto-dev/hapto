//! Sets the crate's cfgs, so each condition is named once:
//!
//! - `hapto_app` on each system that the app runs on. The app, its device
//!   and MIDI code are built where it is set, and elsewhere `main` says that
//!   the app doesn't run there.
//! - `hapto_dev_host` where the app runs and the `dev-host` feature is on.
//!   Without the feature, `--host` fails with an error that names it.
//! - `hapto_keyboard` where the app runs and the `keyboard` feature is on,
//!   which the `dev-host` feature turns on too.
//! - `hapto_pipewire` on Linux when the `pipewire` feature is on.
//!
//! The app's dependency tables in Cargo.toml must name, between them, the
//! systems in `SYSTEMS`. The script passes the list to the crate as
//! `HAPTO_APP_SYSTEMS`, and a test checks the tables against it.

/// The systems that the app runs on, as `CARGO_CFG_TARGET_OS` names them.
const SYSTEMS: &[&str] = &["windows", "linux", "macos"];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!(
        "cargo::rustc-check-cfg=cfg(hapto_app, hapto_dev_host, hapto_keyboard, hapto_pipewire)"
    );
    println!("cargo::rustc-env=HAPTO_APP_SYSTEMS={}", SYSTEMS.join(","));
    let os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets CARGO_CFG_TARGET_OS");
    let app = SYSTEMS.contains(&os.as_str());
    if app {
        println!("cargo::rustc-cfg=hapto_app");
    }
    if app && std::env::var_os("CARGO_FEATURE_DEV_HOST").is_some() {
        println!("cargo::rustc-cfg=hapto_dev_host");
    }
    if app && std::env::var_os("CARGO_FEATURE_KEYBOARD").is_some() {
        println!("cargo::rustc-cfg=hapto_keyboard");
    }
    if os == "linux" && std::env::var_os("CARGO_FEATURE_PIPEWIRE").is_some() {
        println!("cargo::rustc-cfg=hapto_pipewire");
    }
}
