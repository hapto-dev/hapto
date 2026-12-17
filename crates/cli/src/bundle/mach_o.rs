//! A macOS bundle's own parts. The module is one universal file that holds
//! the code for Apple silicon and for Intel Macs, so one bundle loads in a
//! host on either kind of Mac and in a host that runs under Rosetta. The
//! bundle holds an `Info.plist` and a `PkgInfo`, as every macOS bundle does,
//! and is signed ad hoc, because macOS on Apple silicon loads no code without
//! a valid signature.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, ensure};

use super::component::{Component, version_number};
use super::format::Arch;
use super::layout::{COMPONENT, MACH_O};
use super::plist::{self, Value};
use super::{Bundles, ComponentBundle, Profile, Site, cargo_build, module_of};
use crate::tool;
use crate::workspace::{Plugin, Workspace};

/// The oldest macOS that the module loads on: the first whose WebKit gives
/// each page a data store of its own.
pub(crate) const MINIMUM_MACOS: &str = "14.0";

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
    /// The version as the number that an Audio Units entry takes, or `None`
    /// when it is too large for one, which fails a build only when the module
    /// records a component.
    au_version: Option<u32>,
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
            au_version: version_number(&version),
            version,
        })
    }

    /// Builds `plugin`'s module in `profile` and lays out its bundles at
    /// `site`, as [`lay_out`](Universal::lay_out) does.
    ///
    /// # Errors
    ///
    /// Returns the build, the join or the lay-out that failed, or why the
    /// component's record could not be read.
    pub(super) fn build(
        &self,
        workspace: &Workspace,
        plugin: &Plugin,
        profile: Profile,
        site: &Site,
    ) -> Result<Bundles> {
        let (module, component) = self.build_module(workspace, plugin, profile)?;
        self.lay_out(site, &module, component)
    }

    /// Builds `plugin`'s module in `profile` for each of [`TARGETS`], for
    /// [`MINIMUM_MACOS`], and joins the builds into one universal file with
    /// `lipo`. Returns the file, and the Audio Units component that the first
    /// target's build records, if it records one.
    ///
    /// Cargo doesn't build a crate again when `MACOSX_DEPLOYMENT_TARGET`
    /// changes, so the variable is set only here, for builds with `--target`,
    /// whose folders under Cargo's target folder no plain `cargo build`
    /// writes.
    ///
    /// # Errors
    ///
    /// Returns the build or the join that failed, or why the component's
    /// record could not be read.
    fn build_module(
        &self,
        workspace: &Workspace,
        plugin: &Plugin,
        profile: Profile,
    ) -> Result<(PathBuf, Option<Component>)> {
        let build = |target: &str| {
            let artifacts = tool::build(
                cargo_build(workspace, plugin, profile)
                    .args(["--target", target])
                    .env("MACOSX_DEPLOYMENT_TARGET", MINIMUM_MACOS),
            )
            .with_context(|| format!("the module for {target}"))?;
            module_of(&artifacts, plugin)
        };
        let [(first, _), (second, _)] = TARGETS;
        let slices = [build(first)?, build(second)?];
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
        let [first_slice, _] = &slices;
        Ok((universal, Component::read(first_slice)?))
    }

    /// Lays out at `site` the VST3 bundle with `module` and, when the module
    /// records `component`, the component's bundle with the same module,
    /// because the two formats' entry points have names of their own. When
    /// it records none, removes the component's bundle that an earlier build
    /// laid out.
    ///
    /// # Errors
    ///
    /// Returns an error before either bundle is laid out when the version
    /// can't number the component, or the lay-out that failed.
    fn lay_out(&self, site: &Site, module: &Path, component: Option<Component>) -> Result<Bundles> {
        let component = match component {
            Some(component) => Some((self.entry(&component)?, component)),
            None => None,
        };
        // The macOS layouts put the module in `Contents/MacOS` whatever the
        // processor.
        let [(_, arch), _] = TARGETS;
        let vst3 = site.lay_out(&MACH_O, module, arch, |bundle, _| {
            self.write_info_and_sign(bundle, None)
        })?;
        let Some((entry, component)) = component else {
            return Ok(Bundles {
                vst3,
                component: None,
                stale: Some(site.remove(&COMPONENT)?),
            });
        };
        let bundle = site.lay_out(&COMPONENT, module, arch, |bundle, _| {
            self.write_info_and_sign(bundle, Some(entry))
        })?;
        Ok(Bundles {
            vst3,
            component: Some(ComponentBundle { bundle, component }),
            stale: None,
        })
    }

    /// Returns `component`'s `AudioComponents` entry, for this bundle's
    /// version.
    ///
    /// # Errors
    ///
    /// Returns an error when the version is too large for an Audio Unit.
    fn entry(&self, component: &Component) -> Result<Value> {
        let version = self.au_version.with_context(|| {
            format!(
                "an Audio Unit's version holds a major version up to 65,535 and a minor version \
                 and patch up to 255 each, so it can't hold {}",
                self.version
            )
        })?;
        Ok(component.entry(version))
    }

    /// Writes the `Info.plist` and the `PkgInfo` into `bundle`'s `Contents`,
    /// and, for a component's bundle, its `AudioComponents` entry, `entry`.
    /// Then clears the bundle's extended attributes, because `codesign`
    /// refuses a file with Finder information or a resource fork, and signs
    /// the bundle ad hoc. The signature covers the module, the `Info.plist`
    /// and the bundle's resources.
    ///
    /// # Errors
    ///
    /// Returns the write or the command that failed.
    fn write_info_and_sign(&self, bundle: &Path, entry: Option<Value>) -> Result<()> {
        let contents = bundle.join("Contents");
        for (name, text) in [
            ("Info.plist", self.plist(entry)),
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

    /// Returns the bundle's `Info.plist`, and, for a component's bundle, its
    /// `AudioComponents` entry, `entry`.
    fn plist(&self, entry: Option<Value>) -> String {
        let mut entries = vec![
            ("CFBundleDevelopmentRegion", Value::string("en")),
            ("CFBundleExecutable", Value::string(&self.file)),
            ("CFBundleIdentifier", Value::string(&self.id)),
            ("CFBundleInfoDictionaryVersion", Value::string("6.0")),
            ("CFBundleName", Value::string(&self.file)),
            ("CFBundlePackageType", Value::string(PACKAGE_TYPE)),
            ("CFBundleShortVersionString", Value::string(&self.version)),
            ("CFBundleSignature", Value::string(CREATOR)),
            ("CFBundleVersion", Value::string(&self.version)),
            ("LSMinimumSystemVersion", Value::string(MINIMUM_MACOS)),
        ];
        if let Some(entry) = entry {
            entries.push(("AudioComponents", Value::Array(vec![entry])));
        }
        plist::document(&Value::Dict(entries))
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
    let missing = missing_targets(Path::new(sysroot.trim()), Path::is_dir);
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

/// Returns the targets of [`TARGETS`] whose standard library is missing from
/// `sysroot`, rustc's sysroot, as `is_dir` finds its folders.
pub(crate) fn missing_targets(sysroot: &Path, is_dir: impl Fn(&Path) -> bool) -> Vec<&'static str> {
    let rustlib = sysroot.join("lib").join("rustlib");
    TARGETS
        .iter()
        .map(|(target, _)| *target)
        .filter(|target| !is_dir(&rustlib.join(target)))
        .collect()
}
