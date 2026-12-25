//! `--arch` picks the processors that a Windows bundle holds modules for,
//! and an Arm PC gets a module for each kind of host there without it.

use std::path::Path;

use clap::ValueEnum as _;

use super::{Processor, chosen, missing_arm_targets};

const X64_PC: &str = "x86_64-pc-windows-msvc";
const ARM_PC: &str = "aarch64-pc-windows-msvc";

#[test]
fn the_named_processors_are_built_once_each_in_their_order() {
    use Processor::{Arm64, Arm64Ec, X64};
    for host in [X64_PC, ARM_PC] {
        assert_eq!(chosen(&[Arm64Ec, X64], host), [Arm64Ec, X64]);
        assert_eq!(chosen(&[X64, Arm64, X64], host), [X64, Arm64]);
    }
}

#[test]
fn a_run_that_names_none_builds_for_both_kinds_of_host_on_an_arm_pc_alone() {
    assert_eq!(chosen(&[], X64_PC), []);
    assert_eq!(chosen(&[], ARM_PC), Processor::ARM);
}

#[test]
fn each_processor_has_the_name_that_windows_gives_it_and_rust_s_target() {
    for (processor, name, rust) in [
        (Processor::X64, "x64", "x86_64"),
        (Processor::Arm64Ec, "arm64ec", "arm64ec"),
        (Processor::Arm64, "arm64", "aarch64"),
    ] {
        let value = processor.to_possible_value().expect("not hidden");
        assert_eq!(value.get_name(), name);
        assert_eq!(processor.rust_name(), rust);
        assert_eq!(processor.target(), format!("{rust}-pc-windows-msvc"));
    }
    assert_eq!(Processor::value_variants().len(), 3);
}

#[test]
fn the_arm_targets_are_missing_until_their_libraries_are_there() {
    let rustlib = Path::new("/rust/lib/rustlib");
    let missing = |held: &[&str]| {
        missing_arm_targets(Path::new("/rust"), |folder| {
            held.iter().any(|target| rustlib.join(target) == folder)
        })
    };
    let both = ["aarch64-pc-windows-msvc", "arm64ec-pc-windows-msvc"];
    assert_eq!(missing(&[]), both);
    assert_eq!(missing(&both[..1]), &both[1..]);
    assert!(missing(&both).is_empty());
}
