//! `--arch` picks the processors that a Windows bundle holds modules for.
//! Without it an Arm PC gets an Arm64 and an Arm64X module, and `validate`
//! gets the module that pluginval loads there.

use std::path::Path;

use clap::ValueEnum as _;

use super::{Processor, Purpose, chosen, missing_arm_targets, targets_of};

#[test]
fn the_named_processors_are_built_once_each_in_their_order() {
    use Processor::{Arm64, Arm64Ec, X64};
    for on_arm in [false, true] {
        let chosen = |named: &[Processor]| chosen(Purpose::Author(named), || on_arm);
        assert_eq!(chosen(&[Arm64Ec, X64]), [Arm64Ec, X64]);
        assert_eq!(chosen(&[X64, Arm64, X64]), [X64, Arm64]);
    }
}

#[test]
fn a_run_that_names_none_builds_for_both_arm_processors_on_an_arm_pc_alone() {
    assert_eq!(chosen(Purpose::Author(&[]), || false), []);
    assert_eq!(chosen(Purpose::Author(&[]), || true), Processor::ARM);
}

#[test]
fn pluginval_gets_the_x64_module_on_an_arm_pc() {
    assert_eq!(chosen(Purpose::Validation, || false), []);
    assert_eq!(chosen(Purpose::Validation, || true), [Processor::X64]);
}

#[test]
fn a_run_that_names_processors_doesn_t_ask_what_this_pc_is() {
    let asked = || unreachable!("asked");
    let named = [Processor::Arm64];
    assert_eq!(chosen(Purpose::Author(&named), asked), named);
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
fn an_arm64ec_host_s_module_is_built_from_both_arm_targets() {
    let both = ["aarch64-pc-windows-msvc", "arm64ec-pc-windows-msvc"];
    assert_eq!(targets_of(&[Processor::Arm64Ec]), both);
    assert_eq!(targets_of(&Processor::ARM), both, "each target once");
    let x64 = [Processor::X64, Processor::Arm64];
    assert_eq!(targets_of(&x64), ["x86_64-pc-windows-msvc", both[0]]);
    for processor in [Processor::X64, Processor::Arm64Ec, Processor::Arm64] {
        let target = processor.target();
        assert!(processor.targets().contains(&target), "{target}");
    }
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
