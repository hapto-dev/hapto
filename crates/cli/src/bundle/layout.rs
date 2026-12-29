//! The layout of a plugin's bundle and the folders that it installs to: a
//! VST3 bundle for each module format, and an Audio Units component on
//! macOS.

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::format::{Arch, Format};

/// A plugin folder that hosts scan, whose path [`Layout::install_folder`]
/// returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Folder {
    /// The user's folder, which needs no administrator.
    User,
    /// The folder for everyone, which needs an administrator's shell.
    System,
}

impl Folder {
    /// Returns the other folder.
    pub(crate) fn other(self) -> Folder {
        match self {
            Folder::User => Folder::System,
            Folder::System => Folder::User,
        }
    }
}

/// How a bundle holds its module, and where the bundle is installed.
#[derive(Debug)]
pub(super) struct Layout {
    /// The bundle's extension, such as `vst3`.
    extension: &'static str,
    /// The folder under `Contents` for a module built for a given processor,
    /// such as `x86_64-win`.
    folder: fn(Arch) -> &'static str,
    /// The suffix that follows the plugin's file name in the module's name,
    /// such as `.vst3`.
    suffix: &'static str,
    /// The user's folder.
    user: Place,
    /// The folder for everyone.
    system: Place,
}

/// Where a plugin folder is.
#[derive(Debug)]
enum Place {
    /// Folders under the value of an environment variable, outermost first.
    Under {
        variable: &'static str,
        folders: &'static [&'static str],
    },
    /// A path that is the same on every computer.
    At(&'static str),
}

/// The layout for a PE module, on Windows.
static PE: Layout = Layout {
    extension: "vst3",
    folder: |arch| match arch {
        Arch::X86_64 => "x86_64-win",
        Arch::Aarch64 => "arm64-win",
        Arch::Arm64Ec => "arm64ec-win",
    },
    // A Windows module is the DLL, renamed with the bundle's extension.
    suffix: ".vst3",
    user: Place::Under {
        variable: "LOCALAPPDATA",
        folders: &["Programs", "Common", "VST3"],
    },
    system: Place::Under {
        variable: "CommonProgramFiles",
        folders: &["VST3"],
    },
};

/// The layout for an ELF module, on Linux.
static ELF: Layout = Layout {
    extension: "vst3",
    folder: |arch| match arch {
        Arch::X86_64 => "x86_64-linux",
        // Arm64EC is Windows' own, and no ELF module reads as it.
        Arch::Aarch64 | Arch::Arm64Ec => "aarch64-linux",
    },
    // A Linux module keeps the shared library's suffix.
    suffix: ".so",
    user: Place::Under {
        variable: "HOME",
        folders: &[".vst3"],
    },
    // The VST3 SDK names /usr/lib/vst3 too, which the system's packages own.
    system: Place::At("/usr/local/lib/vst3"),
};

/// The layout for a Mach-O module, on macOS. The module is one universal
/// file, so it goes in `Contents/MacOS` for every processor, where every
/// macOS bundle keeps its executable.
pub(super) static MACH_O: Layout = Layout {
    extension: "vst3",
    folder: |_| "MacOS",
    // A bundle's executable has no suffix.
    suffix: "",
    user: Place::Under {
        variable: "HOME",
        folders: &["Library", "Audio", "Plug-Ins", "VST3"],
    },
    system: Place::At("/Library/Audio/Plug-Ins/VST3"),
};

/// The layout of an Audio Units component, on macOS.
pub(super) static COMPONENT: Layout = Layout {
    extension: "component",
    folder: |_| "MacOS",
    suffix: "",
    user: Place::Under {
        variable: "HOME",
        folders: &["Library", "Audio", "Plug-Ins", "Components"],
    },
    system: Place::At("/Library/Audio/Plug-Ins/Components"),
};

impl Layout {
    /// Returns the VST3 bundle's layout for modules of `format`.
    pub(super) fn of(format: Format) -> &'static Layout {
        match format {
            Format::Pe => &PE,
            Format::Elf => &ELF,
            Format::MachO => &MACH_O,
        }
    }

    /// Returns the bundle's folder under `root` and the path of its module for
    /// `arch`, both named by `file`, the plugin's
    /// [`file_name`](super::file_name).
    pub(super) fn paths(&self, root: &Path, file: &str, arch: Arch) -> (PathBuf, PathBuf) {
        let bundle = self.bundle(root, file);
        let module = self
            .module_folder(&bundle, arch)
            .join(format!("{file}{}", self.suffix));
        (bundle, module)
    }

    /// Returns the folder of `bundle` that holds its module for `arch`.
    pub(super) fn module_folder(&self, bundle: &Path, arch: Arch) -> PathBuf {
        bundle.join("Contents").join((self.folder)(arch))
    }

    /// Returns the bundle's folder under `root`, named by `file`, the
    /// plugin's [`file_name`](super::file_name).
    pub(super) fn bundle(&self, root: &Path, file: &str) -> PathBuf {
        root.join(format!("{file}.{}", self.extension))
    }

    /// Returns the path of `folder`, with `var` reading the environment.
    ///
    /// # Errors
    ///
    /// Returns which variable is not set.
    pub(super) fn install_folder(
        &self,
        folder: Folder,
        var: impl Fn(&'static str) -> Option<OsString>,
    ) -> Result<PathBuf> {
        let place = match folder {
            Folder::User => &self.user,
            Folder::System => &self.system,
        };
        match *place {
            Place::Under { variable, folders } => {
                let base = var(variable).with_context(|| format!("{variable} is not set"))?;
                Ok(folders
                    .iter()
                    .fold(PathBuf::from(base), |path, part| path.join(part)))
            }
            Place::At(path) => Ok(PathBuf::from(path)),
        }
    }
}
