//! The workspace a command runs in, as `cargo metadata` describes it, and the
//! plugin crates in it.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::tool::{cargo, output};

/// The workspace around the folder a command started in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Workspace {
    /// The folder of the workspace's root manifest.
    pub(crate) root: PathBuf,
    /// The folder Cargo builds into.
    pub(crate) target: PathBuf,
    /// Its members, in the order Cargo lists them.
    pub(crate) packages: Vec<Package>,
}

/// One member of the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    /// The package's name, as `-p` takes it.
    pub(crate) name: String,
    /// The package's version.
    pub(crate) version: String,
    /// The folder of its manifest.
    pub(crate) dir: PathBuf,
    /// Its build targets.
    pub(crate) targets: Vec<Target>,
    /// The name every host shows, from `[package.metadata.hapto]`.
    pub(crate) hapto_name: Option<String>,
    /// The plugin's id, from `[package.metadata.hapto]`.
    pub(crate) hapto_id: Option<String>,
    /// The files and folders that ship in the plugin's bundles, from
    /// `[package.metadata.hapto]`, each as the manifest writes it.
    pub(crate) hapto_resources: Vec<PathBuf>,
    /// Whether the plugin's standalone app ships, from
    /// `[package.metadata.hapto]`.
    pub(crate) hapto_standalone: bool,
    /// How a release is signed: `sign` in `[package.metadata.hapto]`, or
    /// null.
    pub(crate) hapto_sign: serde_json::Value,
}

/// A build target of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    /// Its name, which names the file the build writes.
    pub(crate) name: String,
    /// Its kinds: `lib`, `cdylib`, `bin`, `test` and so on.
    pub(crate) kinds: Vec<String>,
    /// The features a build of it needs.
    pub(crate) required_features: Vec<String>,
    /// Its root source file, as `cargo metadata` gives it.
    pub(crate) src_path: Option<PathBuf>,
}

impl Target {
    fn is(&self, kind: &str) -> bool {
        self.kinds.iter().any(|k| k == kind)
    }
}

/// A plugin crate: a member that builds a `cdylib` and names the plugin in
/// `[package.metadata.hapto]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plugin {
    /// The package's name.
    pub(crate) package: String,
    /// The name every host shows; the bundle's name too.
    pub(crate) name: String,
    /// The plugin's id, such as `dev.hapto.example-gain`, when the manifest
    /// names one. A macOS bundle takes it as its identifier.
    pub(crate) id: Option<String>,
    /// The package's version.
    pub(crate) version: String,
    /// The `cdylib`'s name, with Cargo's `_` for `-`, as the file it writes.
    pub(crate) lib: String,
    /// The crate's folder.
    pub(crate) dir: PathBuf,
    /// The files and folders that ship with the plugin, each a path from
    /// the crate's folder.
    pub(crate) resources: Vec<PathBuf>,
    /// The library's root source file, which exports the plugin.
    pub(crate) lib_source: PathBuf,
    /// The binary that runs the plugin standalone, when the crate has one:
    /// a `bin` target that needs the crate's `standalone` feature.
    pub(crate) standalone: Option<String>,
    /// Whether the standalone app ships, so that `cargo hapto build` lays it
    /// out with the plugin's bundles: the manifest's `standalone = true`.
    pub(crate) ships_standalone: bool,
    /// The manifest's `sign`, which only `cargo hapto build --sign` reads
    /// further, or null.
    pub(crate) sign: serde_json::Value,
    /// Whether the crate has the `juce_settings` test, which rewrites its
    /// JUCE adapter settings when run with `HAPTO_BLESS=1`.
    pub(crate) has_juce_settings_test: bool,
}

impl Plugin {
    /// Returns the binary that runs the plugin standalone, which `cargo hapto
    /// dev` runs and which writes the page's bindings.
    ///
    /// # Errors
    ///
    /// Says how to give the crate one, when it has none.
    pub(crate) fn standalone_bin(&self) -> Result<&str> {
        self.standalone.as_deref().with_context(|| {
            format!(
                "{} has no standalone binary, which `cargo hapto dev` runs and which writes \
                 the page's bindings. Add a [[bin]] whose required-features are \
                 [\"standalone\"] and which calls hapto_standalone::main \
                 (docs/first-plugin.md, section 11)",
                self.package
            )
        })
    }

    /// The npm package of the plugin's page, when it has one.
    pub(crate) fn page(&self) -> Option<PathBuf> {
        let page = self.dir.join("page");
        page.join("package.json").is_file().then_some(page)
    }
}

#[cfg(test)]
impl Plugin {
    /// The plugin of the package `package`, named `name`, in `dir`, with its
    /// library's source at `src/lib.rs`, version 0.1.0, no id, no resources,
    /// no standalone binary, no app that ships, no signing and none of the
    /// generating tests. A test sets any other field with struct update syntax.
    pub(crate) fn for_tests(package: &str, name: &str, dir: impl Into<PathBuf>) -> Plugin {
        let dir = dir.into();
        Plugin {
            package: package.to_owned(),
            name: name.to_owned(),
            id: None,
            version: "0.1.0".to_owned(),
            lib: package.replace('-', "_"),
            lib_source: dir.join("src").join("lib.rs"),
            dir,
            resources: Vec::new(),
            standalone: None,
            ships_standalone: false,
            sign: serde_json::Value::Null,
            has_juce_settings_test: false,
        }
    }
}

impl Workspace {
    /// Reads the workspace around `dir` through `cargo metadata`.
    ///
    /// # Errors
    ///
    /// Returns what Cargo said when it read none, such as no manifest above
    /// `dir`.
    pub(crate) fn read(dir: &Path) -> Result<Workspace> {
        let stdout = output(
            cargo()
                .args(["metadata", "--format-version", "1", "--no-deps"])
                .current_dir(dir),
            "cargo metadata",
        )?;
        let metadata = serde_json::from_str(&stdout).context("cargo metadata")?;
        let workspace = Workspace::from_metadata(&metadata)?;
        workspace.warn_of_another_version();
        Ok(workspace)
    }

    /// Warns when the workspace's lockfile pins a `hapto-host` of another
    /// version than this command's: a bundle's layout, the page's dev server
    /// and the standalone app are each this command's idea of them, and
    /// another version's may differ.
    fn warn_of_another_version(&self) {
        let Ok(lockfile) = std::fs::read_to_string(self.root.join("Cargo.lock")) else {
            return;
        };
        let ours = env!("CARGO_PKG_VERSION");
        if let Some(locked) = locked_version(&lockfile, "hapto-host")
            && locked != ours
        {
            eprintln!(
                "warning: this workspace builds hapto-host {locked}, and this cargo-hapto is \
                 {ours}; install the cargo-hapto of the same version"
            );
        }
    }

    /// Reads the output of `cargo metadata --format-version 1 --no-deps`.
    ///
    /// # Errors
    ///
    /// Returns which field the output lacks.
    pub(crate) fn from_metadata(metadata: &serde_json::Value) -> Result<Workspace> {
        let text = |key: &str| {
            metadata[key]
                .as_str()
                .map(PathBuf::from)
                .with_context(|| format!("cargo metadata gave no {key}"))
        };
        let packages = metadata["packages"]
            .as_array()
            .context("cargo metadata gave no packages")?
            .iter()
            .map(package)
            .collect::<Result<_, _>>()?;
        Ok(Workspace {
            root: text("workspace_root")?,
            target: text("target_directory")?,
            packages,
        })
    }

    /// Returns the folder of every member, which `dev` watches.
    pub(crate) fn member_dirs(&self) -> impl Iterator<Item = &Path> {
        self.packages.iter().map(|p| p.dir.as_path())
    }

    /// Reads the workspace around the current folder, and the plugin a
    /// command works on there, as [`plugin`](Self::plugin) finds it.
    ///
    /// # Errors
    ///
    /// Returns why there is no workspace, or no plugin to work on.
    pub(crate) fn find(package: Option<&str>) -> Result<(Workspace, Plugin)> {
        let dir = std::env::current_dir().context("the current folder")?;
        let workspace = Workspace::read(&dir)?;
        let plugin = workspace.plugin(package, &dir)?;
        Ok((workspace, plugin))
    }

    /// Returns the plugin a command works on: the one `package` names, else
    /// the plugin crate `dir` is inside, else the workspace's only one.
    ///
    /// # Errors
    ///
    /// Returns why there is no plugin to work on, or which ones there are to
    /// choose from with `-p`.
    pub(crate) fn plugin(&self, package: Option<&str>, dir: &Path) -> Result<Plugin> {
        if let Some(name) = package {
            let found = self
                .packages
                .iter()
                .find(|p| p.name == name)
                .with_context(|| format!("{name} is not a crate of this workspace"))?;
            return found.plugin();
        }
        let plugins: Vec<Plugin> = self
            .packages
            .iter()
            .filter_map(|p| p.plugin().ok())
            .collect();
        // The deepest plugin folder `dir` is in, so a plugin nested in
        // another crate's folder is found from its own.
        let around = plugins
            .iter()
            .filter(|p| dir.starts_with(&p.dir))
            .max_by_key(|p| p.dir.components().count());
        if let Some(plugin) = around {
            return Ok(plugin.clone());
        }
        match plugins.as_slice() {
            [only] => Ok(only.clone()),
            [] => bail!(
                "this workspace has no plugin crate: a crate that builds a cdylib \
                 and names the plugin in [package.metadata.hapto]"
            ),
            many => {
                let names: Vec<&str> = many.iter().map(|p| p.package.as_str()).collect();
                bail!(
                    "this workspace has {} plugin crates; pick one with -p: {}",
                    many.len(),
                    names.join(", ")
                )
            }
        }
    }
}

impl Package {
    /// Returns the package as a plugin.
    ///
    /// # Errors
    ///
    /// Returns why it is none: no `cdylib`, or no name in
    /// `[package.metadata.hapto]`.
    pub(crate) fn plugin(&self) -> Result<Plugin> {
        let lib = self
            .targets
            .iter()
            .find(|t| t.is("cdylib"))
            .with_context(|| format!("{} builds no cdylib, so it has no module", self.name))?;
        let name = self
            .hapto_name
            .clone()
            .with_context(|| format!("{} has no name in [package.metadata.hapto]", self.name))?;
        let standalone = self
            .targets
            .iter()
            .find(|t| t.is("bin") && t.required_features.iter().any(|f| f == "standalone"))
            .map(|t| t.name.clone());
        let has_test = |name: &str| self.targets.iter().any(|t| t.is("test") && t.name == name);
        let has_juce_settings_test = has_test("juce_settings");
        Ok(Plugin {
            package: self.name.clone(),
            name,
            id: self.hapto_id.clone(),
            version: self.version.clone(),
            lib: lib.name.replace('-', "_"),
            dir: self.dir.clone(),
            resources: self.hapto_resources.clone(),
            lib_source: lib
                .src_path
                .clone()
                .unwrap_or_else(|| self.dir.join("src").join("lib.rs")),
            standalone,
            ships_standalone: self.hapto_standalone,
            sign: self.hapto_sign.clone(),
            has_juce_settings_test,
        })
    }
}

/// Returns the version `lockfile`, a `Cargo.lock`, pins `package` at: the
/// `version` line after its `name` line, which Cargo writes next to each
/// other. `None` when it pins none, or more than one.
pub(crate) fn locked_version<'a>(lockfile: &'a str, package: &str) -> Option<&'a str> {
    let name = format!("name = \"{package}\"");
    let mut lines = lockfile.lines().map(str::trim);
    let mut found = None;
    while lines.any(|line| line == name) {
        let version = lines
            .next()?
            .strip_prefix("version = \"")?
            .strip_suffix('"')?;
        if found.replace(version).is_some() {
            return None;
        }
    }
    found
}

fn package(value: &serde_json::Value) -> Result<Package> {
    let name = value["name"]
        .as_str()
        .context("cargo metadata gave a package no name")?;
    let version = value["version"]
        .as_str()
        .with_context(|| format!("cargo metadata gave {name} no version"))?;
    let manifest = value["manifest_path"]
        .as_str()
        .with_context(|| format!("cargo metadata gave {name} no manifest_path"))?;
    let dir = Path::new(manifest)
        .parent()
        .context("a manifest path has no folder")?;
    let strings = |value: &serde_json::Value| -> Vec<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect()
    };
    let targets = value["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            Some(Target {
                name: t["name"].as_str()?.to_owned(),
                kinds: strings(&t["kind"]),
                required_features: strings(&t["required-features"]),
                src_path: t["src_path"].as_str().map(PathBuf::from),
            })
        })
        .collect();
    let hapto = |key: &str| value["metadata"]["hapto"][key].as_str().map(str::to_owned);
    // `manifest_info!` refuses the same while compiling, but the bundle of a
    // crate that writes its `PluginInfo` by hand would silently lack a
    // resource that the manifest wrote as something other than a string.
    let hapto_resources = match &value["metadata"]["hapto"]["resources"] {
        serde_json::Value::Null => Vec::new(),
        serde_json::Value::Array(paths) => paths
            .iter()
            .map(|path| path.as_str().map(PathBuf::from))
            .collect::<Option<_>>()
            .with_context(|| format!("{name}: `resources` holds paths, each a string"))?,
        _ => bail!("{name}: `resources` in [package.metadata.hapto] is an array of paths"),
    };
    let hapto_standalone = match &value["metadata"]["hapto"]["standalone"] {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(ships) => *ships,
        _ => bail!("{name}: `standalone` in [package.metadata.hapto] is true or false"),
    };
    Ok(Package {
        name: name.to_owned(),
        version: version.to_owned(),
        dir: dir.to_path_buf(),
        targets,
        hapto_name: hapto("name"),
        hapto_id: hapto("id"),
        hapto_resources,
        hapto_standalone,
        hapto_sign: value["metadata"]["hapto"]["sign"].clone(),
    })
}
