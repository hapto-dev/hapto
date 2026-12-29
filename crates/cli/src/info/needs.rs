//! What each of `cargo hapto info`'s lines checks for, and what it says to
//! do when that is missing, too old or unusable.

use super::{Need, OLDEST_MACOS, OLDEST_NODE, OLDEST_PIPEWIRE, OLDEST_RUST, OLDEST_WEBVIEW2};
use crate::validate::FIND_PLUGINVAL;

/// The sentence on the line of each library that only `hapto-standalone`'s
/// `pipewire` feature needs.
const PIPEWIRE_ONLY: &str = "Only hapto-standalone's pipewire feature needs it.";

/// A library that a build on Linux finds through pkg-config, and that Hapto
/// needs.
#[derive(Clone, Copy, Debug)]
pub(super) struct Library {
    /// The line's name.
    name: &'static str,
    /// Its pkg-config module.
    pub(super) module: &'static str,
    /// What to do when it is missing or unusable.
    fix: &'static str,
    /// Its package on Debian and Ubuntu.
    debian: &'static str,
}

/// The libraries that the app, the page's helper and the dev host build
/// with on Linux.
pub(super) const LIBRARIES: [Library; 3] = [
    Library {
        name: "alsa",
        module: "alsa",
        fix: "Install alsa-lib's headers, which the app builds with.",
        debian: "libasound2-dev",
    },
    Library {
        name: "gtk",
        module: "gtk+-3.0",
        fix: "Install GTK 3's headers, which the page's helper and the dev host build with.",
        debian: "libgtk-3-dev",
    },
    Library {
        name: "webkitgtk",
        module: "webkit2gtk-4.1",
        fix: "Install WebKitGTK 4.1's headers, which the page's helper and the dev host build \
              with.",
        debian: "libwebkit2gtk-4.1-dev",
    },
];

impl Library {
    /// Returns what its line checks for.
    pub(super) fn need(self) -> Need {
        Need {
            name: self.name,
            fix: self.fix.to_owned(),
            oldest: &[],
            only: None,
            debian: Some(self.debian),
        }
    }
}

/// Returns Rust's need: Hapto's `rust-version` or later.
pub(super) fn rust() -> Need {
    Need {
        name: "rust",
        fix: format!(
            "Install Rust {OLDEST_RUST} or later with rustup, from https://rustup.rs, or run \
             rustup update."
        ),
        oldest: &[OLDEST_RUST],
        only: None,
        debian: None,
    }
}

/// Returns the need for Rust's MSVC toolchain on Windows, which a GNU
/// toolchain doesn't meet.
pub(super) fn msvc_toolchain() -> Need {
    Need {
        name: "msvc",
        fix: "Run rustup default stable-msvc, because Hapto builds with Rust's MSVC toolchain."
            .to_owned(),
        oldest: &[],
        only: None,
        debian: None,
    }
}

/// Returns the need for Visual Studio's C++ build tools, which Rust links
/// with on Windows. On an Arm PC, `on_arm`, it links with the tools for Arm,
/// which the workload leaves out.
pub(super) fn msvc(on_arm: bool) -> Need {
    let arm = if on_arm {
        " and the latest C++ ARM64/ARM64EC build tools"
    } else {
        ""
    };
    Need {
        name: "msvc",
        fix: format!(
            "Install Visual Studio's Build Tools, with the Desktop development with C++ \
             workload{arm}, from https://visualstudio.microsoft.com/visual-cpp-build-tools/. Rust \
             links with its C++ tools."
        ),
        oldest: &[],
        only: None,
        debian: None,
    }
}

/// What to do without Visual Studio's C++ build tools for Arm, which hold
/// those for Arm64 and for Arm64EC.
pub(super) const ARM_TOOLS: &str = "In Visual Studio's installer, add the latest C++ \
                                    ARM64/ARM64EC build tools, which Rust links a module for \
                                    Windows on Arm with.";

/// Returns the need for what builds a module for Windows on Arm. `missing`
/// lists the Rust targets that aren't installed, and `tools` says whether
/// Visual Studio's build tools are. A build needs it on an Arm PC, `on_arm`,
/// and elsewhere only when it names an Arm processor.
pub(super) fn windows_arm(missing: &[&str], tools: bool, on_arm: bool) -> Need {
    let mut fixes = Vec::new();
    if !missing.is_empty() {
        fixes.push(format!("Run rustup target add {}.", missing.join(" ")));
    }
    if !tools {
        fixes.push(ARM_TOOLS.to_owned());
    }
    Need {
        name: "windows-arm",
        fix: fixes.join(" "),
        oldest: &[],
        only: (!on_arm).then_some(
            "Only cargo hapto build with --arch arm64ec or --arch arm64 needs it, for Windows on \
             Arm.",
        ),
        debian: None,
    }
}

/// Returns the need for a Windows SDK, whose libraries Rust links with on
/// Windows.
pub(super) fn windows_sdk() -> Need {
    Need {
        name: "windows-sdk",
        fix: "Install a Windows SDK, which the Desktop development with C++ workload of Visual \
              Studio's Build Tools holds. Rust links with its libraries."
            .to_owned(),
        oldest: &[],
        only: None,
        debian: None,
    }
}

/// Returns the need for a C compiler, which Rust links with on Linux.
pub(super) fn cc() -> Need {
    Need {
        name: "cc",
        fix: "Install a C compiler, which Rust links with.".to_owned(),
        oldest: &[],
        only: None,
        debian: Some("build-essential"),
    }
}

/// Returns the need for Xcode's command line tools, which Rust compiles and
/// links with, and a build joins a macOS module's code with.
pub(super) fn xcode_tools() -> Need {
    Need {
        name: "xcode-tools",
        fix: "Run xcode-select --install for Xcode's command line tools, which Rust compiles and \
              links with. If they are installed, run sudo xcode-select --reset, and accept \
              Xcode's licence with sudo xcodebuild -license accept."
            .to_owned(),
        oldest: &[],
        only: None,
        debian: None,
    }
}

/// Returns the need for the Rust targets that a macOS module is built for,
/// of which `missing` aren't installed.
pub(super) fn rust_targets(missing: &[&str]) -> Need {
    Need {
        name: "rust-targets",
        fix: format!(
            "Run rustup target add {}, because cargo hapto build makes a macOS module for Apple \
             silicon and Intel Macs.",
            missing.join(" ")
        ),
        oldest: &[],
        only: None,
        debian: None,
    }
}

/// Returns Node's need: as new as Vite 8 needs.
pub(super) fn node() -> Need {
    Need {
        name: "node",
        fix: format!(
            "Install Node {} or later from https://nodejs.org, because Vite 8, which builds a \
             plugin's page, needs it.",
            OLDEST_NODE[OLDEST_NODE.len() - 1]
        ),
        oldest: &OLDEST_NODE,
        only: None,
        debian: None,
    }
}

/// Returns the need for npm, which installs a page's packages and runs its
/// scripts.
pub(super) fn npm() -> Need {
    Need {
        name: "npm",
        fix: "Install npm, which installs a page's packages and runs its scripts. Node's \
              installer holds it."
            .to_owned(),
        oldest: &[],
        only: None,
        debian: Some("npm"),
    }
}

/// Returns the need for the WebView2 Runtime, which shows a page on Windows.
pub(super) fn webview2() -> Need {
    Need {
        name: "webview2",
        fix: format!(
            "Install the WebView2 Runtime {OLDEST_WEBVIEW2} or later from \
             https://developer.microsoft.com/microsoft-edge/webview2/. It shows a plugin's page \
             and the dev host's windows."
        ),
        oldest: &[OLDEST_WEBVIEW2],
        only: None,
        debian: None,
    }
}

/// Returns macOS's need: a version that a plugin's module loads on.
pub(super) fn macos() -> Need {
    Need {
        name: "macos",
        fix: format!(
            "Update macOS to {OLDEST_MACOS} or later, the oldest that a plugin's module loads on."
        ),
        oldest: &[OLDEST_MACOS],
        only: None,
        debian: None,
    }
}

/// Returns the need for pkg-config, which a build on Linux finds libraries
/// with.
pub(super) fn pkg_config() -> Need {
    Need {
        name: "pkg-config",
        fix: "Install pkg-config, which a build finds libraries with.".to_owned(),
        oldest: &[],
        only: None,
        debian: Some("pkg-config"),
    }
}

/// Returns the need for libxkbcommon-x11, which the app's windows load on
/// Linux.
pub(super) fn xkbcommon_x11() -> Need {
    Need {
        name: "xkbcommon-x11",
        fix: "Install libxkbcommon-x11, which the app's windows load.".to_owned(),
        oldest: &[],
        only: None,
        debian: Some("libxkbcommon-x11-0"),
    }
}

/// Returns the need for PipeWire's headers, which `hapto-standalone`'s
/// `pipewire` feature builds with.
pub(super) fn pipewire() -> Need {
    Need {
        name: "pipewire",
        fix: format!("Install the headers of PipeWire {OLDEST_PIPEWIRE} or later."),
        oldest: &[OLDEST_PIPEWIRE],
        only: Some(PIPEWIRE_ONLY),
        debian: Some("libpipewire-0.3-dev"),
    }
}

/// Returns the need for libclang and clang's headers, with which bindgen
/// reads PipeWire's headers for `hapto-standalone`'s `pipewire` feature.
pub(super) fn libclang() -> Need {
    Need {
        name: "libclang",
        fix: "Install libclang and clang's headers, which bindgen reads PipeWire's headers with."
            .to_owned(),
        oldest: &[],
        only: Some(PIPEWIRE_ONLY),
        debian: Some("libclang-dev"),
    }
}

/// Returns the need for pluginval, which only `cargo hapto validate` runs.
pub(super) fn pluginval() -> Need {
    Need {
        name: "pluginval",
        fix: FIND_PLUGINVAL.to_owned(),
        oldest: &[],
        only: Some("Only cargo hapto validate needs it."),
        debian: None,
    }
}
