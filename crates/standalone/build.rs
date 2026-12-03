//! Sets the crate's cfgs, so each condition is named once:
//!
//! - `hapto_app` on each system that the app runs on. The app, its device
//!   and MIDI code are built where it is set, and elsewhere `main` says that
//!   the app doesn't run there.
//! - `hapto_dev_host` where the `dev-host` feature is on and the system is
//!   one that the dev host runs on. Elsewhere `--host` fails with an error
//!   that says so.
//! - `hapto_pipewire` on Linux when the `pipewire` feature is on.
//!
//! The app's dependency tables in Cargo.toml must name, between them, the
//! systems in `SYSTEMS`. The script passes the list to the crate as
//! `HAPTO_APP_SYSTEMS`, and a test checks the tables against it.

/// The systems that the app runs on, as `CARGO_CFG_TARGET_OS` names them.
const SYSTEMS: &[&str] = &["windows", "linux", "macos"];

/// The systems of `SYSTEMS` that the dev host runs on.
const DEV_HOST_SYSTEMS: &[&str] = &["windows", "linux"];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(hapto_app, hapto_dev_host, hapto_pipewire)");
    println!("cargo::rustc-env=HAPTO_APP_SYSTEMS={}", SYSTEMS.join(","));
    let os = std::env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets CARGO_CFG_TARGET_OS");
    if SYSTEMS.contains(&os.as_str()) {
        println!("cargo::rustc-cfg=hapto_app");
    }
    let dev_host = std::env::var_os("CARGO_FEATURE_DEV_HOST").is_some();
    if dev_host && DEV_HOST_SYSTEMS.contains(&os.as_str()) {
        println!("cargo::rustc-cfg=hapto_dev_host");
    }
    if os == "linux" && std::env::var_os("CARGO_FEATURE_PIPEWIRE").is_some() {
        println!("cargo::rustc-cfg=hapto_pipewire");
    }
}
