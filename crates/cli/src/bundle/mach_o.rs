//! A macOS bundle's own parts. The module is one universal file that holds
//! the code for Apple silicon and for Intel Macs, so one bundle loads in a
//! host on either kind of Mac and in a host that runs under Rosetta. The
//! bundle holds an `Info.plist` and a `PkgInfo`, as every macOS bundle does,
//! and is signed ad hoc, because macOS on Apple silicon loads no code without
//! a valid signature.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, ensure};

use super::format::Arch;
use super::{Built, Profile, cargo_build, module_of};
use crate::tool;
use crate::workspace::{Plugin, Workspace};

/// The oldest macOS that the module loads on: the first whose WebKit gives
/// each page a data store of its own.
const MINIMUM_MACOS: &str = "14.0";

/// The targets that the universal module holds code for, each with its
/// processor.
const TARGETS: [(&str, Arch); 2] = [
    ("aarch64-apple-darwin", Arch::Aarch64),
    ("x86_64-apple-darwin", Arch::X86_64),
];

/// The bundle's package type and creator, which the `Info.plist` and the
/// `PkgInfo` both name.
const PACKAGE_TYPE: &str = "BNDL";
const CREATOR: &str = "????";

/// A plugin's macOS bundle: what its `Info.plist` names, and the builds that
/// make its universal module.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Universal {
    /// The bundle's identifier: the plugin's id.
    id: String,
    /// The bundle's file name, which names its executable too.
    file: String,
    /// The package's version without its pre-release and build parts, such
    /// as `1.2.3`.
    version: String,
}

impl Universal {
    /// Returns the bundle of `plugin`, whose file name is `file`, once Rust's
    /// standard library is installed for each of [`TARGETS`].
    ///
    /// # Errors
    ///
    /// Returns which targets lack the library, or that the manifest names no
    /// id.
    pub(super) fn new(workspace: &Workspace, plugin: &Plugin, file: &str) -> Result<Universal> {
        check_targets(workspace)?;
        Universal::of(plugin, file)
    }

    /// Returns what the `Info.plist` of `plugin`'s bundle, whose file name is
    /// `file`, names.
    ///
    /// # Errors
    ///
    /// Returns an error if the manifest names no id.
    fn of(plugin: &Plugin, file: &str) -> Result<Universal> {
        let id = plugin.id.clone().with_context(|| {
            format!(
                "{} names no id in [package.metadata.hapto], which a macOS bundle takes as \
                 its identifier",
                plugin.package
            )
        })?;
        // A macOS bundle's version is numbers alone, so the pre-release and
        // build parts, after `-` and `+`, are dropped. `manifest_info!`
        // refuses such a version, but a plugin may write its `PluginInfo` by
        // hand.
        let version = plugin
            .version
            .split(['-', '+'])
            .next()
            .unwrap_or_default()
            .to_owned();
        Ok(Universal {
            id,
            file: file.to_owned(),
            version,
        })
    }

    /// Builds `plugin`'s module in `profile` for each of [`TARGETS`], for
    /// [`MINIMUM_MACOS`], and joins the builds into one universal file with
    /// `lipo`. The macOS layout puts the module in `Contents/MacOS` whatever
    /// the processor, so the returned processor is the first target's.
    ///
    /// Cargo doesn't build a crate again when `MACOSX_DEPLOYMENT_TARGET`
    /// changes, so the variable is set only here, for builds with `--target`,
    /// whose folders under Cargo's target folder no plain `cargo build`
    /// writes.
    ///
    /// # Errors
    ///
    /// Returns the build or the join that failed.
    pub(super) fn build(
        &self,
        workspace: &Workspace,
        plugin: &Plugin,
        profile: Profile,
    ) -> Result<Built> {
        let mut slices = Vec::new();
        for (target, _) in TARGETS {
            let artifacts = tool::build(
                cargo_build(workspace, plugin, profile)
                    .args(["--target", target])
                    .env("MACOSX_DEPLOYMENT_TARGET", MINIMUM_MACOS),
            )
            .with_context(|| format!("the module for {target}"))?;
            slices.push(module_of(&artifacts, plugin)?);
        }
        let folder = workspace.target.join("hapto").join("universal");
        fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
        let universal = folder.join(&self.file);
        tool::run(
            Command::new("lipo")
                .arg("-create")
                .args(&slices)
                .arg("-output")
                .arg(&universal),
            "lipo",
        )?;
        let [(_, arch), _] = TARGETS;
        Ok(Built {
            module: universal,
            arch,
            webview: None,
        })
    }

    /// Writes the `Info.plist` and the `PkgInfo` into `bundle`'s `Contents`,
    /// clears the bundle's extended attributes, because `codesign` refuses a
    /// file with Finder information or a resource fork, and signs the bundle
    /// ad hoc. The signature covers the module and the `Info.plist`.
    ///
    /// # Errors
    ///
    /// Returns the write or the command that failed.
    pub(super) fn write_info_and_sign(&self, bundle: &Path) -> Result<()> {
        let contents = bundle.join("Contents");
        for (name, text) in [
            ("Info.plist", self.plist()),
            ("PkgInfo", format!("{PACKAGE_TYPE}{CREATOR}")),
        ] {
            let path = contents.join(name);
            fs::write(&path, text).with_context(|| path.display().to_string())?;
        }
        tool::run(Command::new("xattr").arg("-cr").arg(bundle), "xattr")?;
        tool::run(
            Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(bundle),
            "codesign",
        )
    }

    /// Returns the bundle's `Info.plist`.
    fn plist(&self) -> String {
        let entries = [
            ("CFBundleDevelopmentRegion", "en"),
            ("CFBundleExecutable", &self.file),
            ("CFBundleIdentifier", &self.id),
            ("CFBundleInfoDictionaryVersion", "6.0"),
            ("CFBundleName", &self.file),
            ("CFBundlePackageType", PACKAGE_TYPE),
            ("CFBundleShortVersionString", &self.version),
            ("CFBundleSignature", CREATOR),
            ("CFBundleVersion", &self.version),
            ("LSMinimumSystemVersion", MINIMUM_MACOS),
        ];
        let body: String = entries
            .iter()
            .map(|(key, value)| {
                format!(
                    "\t<key>{key}</key>\n\t<string>{}</string>\n",
                    escape_xml(value)
                )
            })
            .collect();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n{body}</dict>\n</plist>\n"
        )
    }
}

/// Checks that Rust's standard library is installed for each of
/// [`TARGETS`], in the sysroot of the `rustc` that builds in `workspace`.
///
/// # Errors
///
/// Returns the targets that are missing and the command that installs them.
fn check_targets(workspace: &Workspace) -> Result<()> {
    let sysroot = tool::output(
        tool::rustc()
            .args(["--print", "sysroot"])
            .current_dir(&workspace.root),
        "rustc --print sysroot",
    )?;
    let rustlib = Path::new(sysroot.trim()).join("lib").join("rustlib");
    let missing: Vec<&str> = TARGETS
        .iter()
        .map(|(target, _)| *target)
        .filter(|target| !rustlib.join(target).is_dir())
        .collect();
    ensure!(
        missing.is_empty(),
        "a macOS bundle's module holds code for Apple silicon and Intel Macs, but Rust's \
         standard library for {} isn't installed. With rustup, `rustup target add {}` \
         installs it",
        missing.join(" and "),
        missing.join(" ")
    );
    Ok(())
}

/// Returns `text` with the characters that XML gives a meaning written as
/// entities.
fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
