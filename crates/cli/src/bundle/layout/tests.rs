//! A format's layout places the module in the bundle and finds the install
//! folders, and a format with no layout is refused by name.

use std::ffi::OsString;
use std::path::Path;

use super::{Arch, ELF, Folder, Format, Layout, PE};

#[test]
fn the_bundle_holds_the_module_under_its_architecture() {
    let root = Path::new("target/bundle");
    let contents = Path::new("target/bundle/Gain.vst3/Contents");
    for (layout, arch, module) in [
        (&PE, Arch::X86_64, "x86_64-win/Gain.vst3"),
        (&PE, Arch::Aarch64, "arm64-win/Gain.vst3"),
        (&ELF, Arch::X86_64, "x86_64-linux/Gain.so"),
        (&ELF, Arch::Aarch64, "aarch64-linux/Gain.so"),
    ] {
        let (bundle, path) = layout.paths(root, "Gain", arch);
        assert_eq!(bundle, Path::new("target/bundle/Gain.vst3"));
        assert_eq!(path, contents.join(module), "{module}");
    }
}

#[test]
fn every_format_but_mach_o_has_a_bundle_layout() {
    for (format, layout) in [(Format::Pe, &PE), (Format::Elf, &ELF)] {
        let found = Layout::of(format).expect("a layout");
        assert!(std::ptr::eq(found, layout), "{format}");
    }
    let refused = Layout::of(Format::MachO)
        .expect_err("no layout")
        .to_string();
    assert!(refused.contains(&Format::MachO.to_string()), "{refused}");
}

#[test]
fn each_install_folder_is_under_its_variable_or_at_its_path() {
    let var = |name: &str| Some(OsString::from(format!("/{name}")));
    assert_eq!(
        PE.install_folder(Folder::User, var).unwrap(),
        Path::new("/LOCALAPPDATA/Programs/Common/VST3")
    );
    assert_eq!(
        PE.install_folder(Folder::System, var).unwrap(),
        Path::new("/CommonProgramFiles/VST3")
    );
    let unset = PE.install_folder(Folder::System, |_| None);
    let unset = unset.expect_err("unset").to_string();
    assert!(unset.contains("CommonProgramFiles"), "{unset}");
    assert_eq!(
        ELF.install_folder(Folder::User, var).unwrap(),
        Path::new("/HOME/.vst3")
    );
    // It reads no variable.
    assert_eq!(
        ELF.install_folder(Folder::System, |_| None).unwrap(),
        Path::new("/usr/local/lib/vst3")
    );
}

#[test]
fn each_folder_names_the_other() {
    assert_eq!(Folder::User.other(), Folder::System);
    assert_eq!(Folder::System.other(), Folder::User);
}
