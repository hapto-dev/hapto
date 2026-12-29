//! A format's layout, and the Audio Units component's, places the module in
//! the bundle and finds the install folders.

use std::ffi::OsString;
use std::path::Path;

use super::{Arch, COMPONENT, ELF, Folder, Format, Layout, MACH_O, PE};

#[test]
fn the_bundle_holds_the_module_under_its_architecture() {
    let root = Path::new("target/bundle");
    let contents = Path::new("target/bundle/Gain.vst3/Contents");
    for (layout, arch, module) in [
        (&PE, Arch::X86_64, "x86_64-win/Gain.vst3"),
        (&PE, Arch::Aarch64, "arm64-win/Gain.vst3"),
        (&PE, Arch::Arm64Ec, "arm64ec-win/Gain.vst3"),
        (&ELF, Arch::X86_64, "x86_64-linux/Gain.so"),
        (&ELF, Arch::Aarch64, "aarch64-linux/Gain.so"),
        (&MACH_O, Arch::X86_64, "MacOS/Gain"),
        (&MACH_O, Arch::Aarch64, "MacOS/Gain"),
    ] {
        let (bundle, path) = layout.paths(root, "Gain", arch);
        assert_eq!(bundle, Path::new("target/bundle/Gain.vst3"));
        assert_eq!(path, contents.join(module), "{module}");
    }
    for arch in [Arch::X86_64, Arch::Aarch64] {
        let (bundle, module) = COMPONENT.paths(root, "Gain", arch);
        assert_eq!(bundle, Path::new("target/bundle/Gain.component"));
        assert_eq!(
            module,
            Path::new("target/bundle/Gain.component/Contents/MacOS/Gain")
        );
        assert_eq!(COMPONENT.bundle(root, "Gain"), bundle);
    }
}

#[test]
fn each_format_has_its_own_bundle_layout() {
    for (format, layout) in [
        (Format::Pe, &PE),
        (Format::Elf, &ELF),
        (Format::MachO, &MACH_O),
    ] {
        assert!(std::ptr::eq(Layout::of(format), layout), "{format}");
    }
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
    assert_eq!(
        MACH_O.install_folder(Folder::User, var).unwrap(),
        Path::new("/HOME/Library/Audio/Plug-Ins/VST3")
    );
    assert_eq!(
        MACH_O.install_folder(Folder::System, |_| None).unwrap(),
        Path::new("/Library/Audio/Plug-Ins/VST3")
    );
    assert_eq!(
        COMPONENT.install_folder(Folder::User, var).unwrap(),
        Path::new("/HOME/Library/Audio/Plug-Ins/Components")
    );
    assert_eq!(
        COMPONENT.install_folder(Folder::System, |_| None).unwrap(),
        Path::new("/Library/Audio/Plug-Ins/Components")
    );
}

#[test]
fn each_folder_names_the_other() {
    assert_eq!(Folder::User.other(), Folder::System);
    assert_eq!(Folder::System.other(), Folder::User);
}
