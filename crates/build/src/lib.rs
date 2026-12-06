//! Embeds a plugin's page in the plugin. The plugin's build script calls
//! [`embed_page`], which lists every file of the built page in the crate's
//! `page/dist`, and `hapto_webview::include_page!` includes that list, so that
//! the plugin's editor serves those files.
//!
//! - **Any names.** The page's build can name its files as it likes, such as
//!   Vite's names with a hash of each file's content, and it can add or
//!   remove files. Files and folders whose names start with a dot, such as
//!   `.DS_Store`, are left out.
//! - **The page as it is now.** Cargo runs the build script again when a file
//!   in `page/dist` changes, appears or goes, so the next build embeds what
//!   `page/dist` holds then.
//! - **No Node.** Cargo never runs Node, so `cargo hapto build`, or `npm run
//!   build` in `page/`, builds the page first. A plugin built without its
//!   page offers no editor, except in a debug build that loads the page from
//!   a dev server, and a release build warns.
//!
//! # Examples
//!
//! A plugin's whole build script:
//!
//! ```no_run
//! fn main() -> Result<(), hapto_build::Error> {
//!     hapto_build::embed_page()
//! }
//! ```

use std::ffi::{OsStr, OsString};
use std::fmt::{self, Write as _};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::{env, fs, io};

/// The file in `OUT_DIR` that [`embed_page`] writes the list to.
const LIST_FILE: &str = "hapto_page_list.rs";

/// The variable that names the list for `hapto_webview::include_page!`, which
/// reads it while the plugin compiles.
const LIST_VARIABLE: &str = "HAPTO_PAGE_LIST";

/// Lists the crate's built page for `hapto_webview::include_page!`: every file
/// in `page/dist` but those whose names start with a dot. It tells Cargo to run
/// the build script again when a file in `page/dist` changes, appears or goes.
///
/// While the page isn't built, the list is empty, and Cargo watches `page/`
/// instead, so the page's first build is still seen. A release build warns
/// then, because its plugin offers no editor. A built page with no
/// `index.html` is left out too, and every build warns.
///
/// # Examples
///
/// ```no_run
/// // build.rs
/// fn main() -> Result<(), hapto_build::Error> {
///     hapto_build::embed_page()
/// }
/// ```
///
/// # Errors
///
/// Returns an [`Error`] when a file or folder in `page/dist` can't be read,
/// when a path that the list must name isn't UTF-8, or when the list can't
/// be written.
///
/// # Panics
///
/// Panics outside a build script, where Cargo sets no `OUT_DIR`, and in a
/// crate with no `page` folder.
#[track_caller]
pub fn embed_page() -> Result<(), Error> {
    let root = PathBuf::from(cargo_var("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(cargo_var("OUT_DIR"));
    let release = env::var_os("PROFILE").is_some_and(|profile| profile == "release");
    for directive in build(&root, &out, release)? {
        println!("{directive}");
    }
    Ok(())
}

/// An error that stopped [`embed_page`]: the file or folder that couldn't be
/// read or named, and why.
///
/// Its `Debug` form is its message, so that a build script whose `main`
/// returns it prints the message and not the error's fields.
///
/// # Examples
///
/// ```no_run
/// fn main() -> Result<(), hapto_build::Error> {
///     // A folder in page/dist that can't be read stops the build with
///     // its path and the system's reason.
///     hapto_build::embed_page()
/// }
/// ```
pub struct Error {
    path: PathBuf,
    cause: Cause,
}

/// Why a path stopped [`embed_page`].
enum Cause {
    Io(io::Error),
    NotUtf8,
}

impl Error {
    fn io(path: &Path, error: io::Error) -> Error {
        Error {
            path: path.to_path_buf(),
            cause: Cause::Io(error),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match &self.cause {
            Cause::Io(error) => write!(f, "{path}: {error}"),
            Cause::NotUtf8 => write!(
                f,
                "{path}: the path isn't UTF-8, so the page's list can't name it"
            ),
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.cause {
            Cause::Io(error) => Some(error),
            Cause::NotUtf8 => None,
        }
    }
}

/// Returns a variable that Cargo sets for a build script.
#[track_caller]
fn cargo_var(name: &str) -> OsString {
    env::var_os(name).unwrap_or_else(|| {
        panic!(
            "hapto_build::embed_page() needs {name}, which Cargo sets only for a build \
             script, so call it from build.rs"
        )
    })
}

/// Writes the list of `root`'s built page to `out`, and returns the lines
/// that the build script prints for Cargo.
#[track_caller]
fn build(root: &Path, out: &Path, release: bool) -> Result<Vec<String>, Error> {
    let page = root.join("page");
    assert!(
        page.is_dir(),
        "hapto_build::embed_page() found no page folder at {}. Add the page there, \
         or remove the call from build.rs",
        page.display()
    );
    let dist = page.join("dist");
    let built = if dist.is_dir() {
        walk(&dist)?
    } else {
        Built::default()
    };
    let embedded: &[File] = if built.has_index() { &built.files } else { &[] };
    let list = out.join(LIST_FILE);
    fs::write(&list, list_text(embedded)).map_err(|error| Error::io(&list, error))?;

    let mut directives = vec![format!(
        "cargo::rustc-env={LIST_VARIABLE}={}",
        str_of(list.as_os_str(), &list)?
    )];
    // Cargo looks through a watched folder for any file newer than the last
    // run, a new one included. On Windows it can miss a file deleted in a
    // folder below the watched one, so each folder is watched by its own
    // path. A watched path that doesn't exist would rerun the script, and
    // rebuild the crate, on every build, so `page` stands in for `page/dist`
    // until the page is built.
    if dist.is_dir() {
        directives.push("cargo::rerun-if-changed=page/dist".to_owned());
        let folders = built.folders.iter();
        directives
            .extend(folders.map(|folder| format!("cargo::rerun-if-changed=page/dist/{folder}")));
    } else {
        directives.push("cargo::rerun-if-changed=page".to_owned());
    }
    directives.extend(warning(&built, release));
    Ok(directives)
}

/// The warning for a page that the plugin doesn't embed, if it should have.
fn warning(built: &Built, release: bool) -> Option<String> {
    let text = if built.files.is_empty() {
        if !release {
            return None;
        }
        "the page is not built, so the plugin has no editor. `cargo hapto build` \
         builds the page"
    } else if !built.has_index() {
        "page/dist has no index.html, so the plugin embeds none of it"
    } else {
        return None;
    };
    Some(format!("cargo::warning={text}"))
}

/// What `page/dist` holds, but for the files and folders whose names start
/// with a dot.
#[derive(Debug, Default)]
struct Built {
    /// Its files, sorted by their served paths.
    files: Vec<File>,
    /// The folders below it, by their paths below it, with `/` separators.
    folders: Vec<String>,
}

impl Built {
    /// Whether it holds the page's root, which the editor loads first.
    fn has_index(&self) -> bool {
        self.files.iter().any(|file| file.served == "index.html")
    }
}

/// One file of the built page.
#[derive(Debug)]
struct File {
    /// Its path below `page/dist`, with `/` separators, which is how the
    /// page's HTML names it.
    served: String,
    /// Its own path, as `include_bytes!` reads it.
    path: String,
}

/// Returns what `dist` holds, folder by folder.
fn walk(dist: &Path) -> Result<Built, Error> {
    let mut built = Built::default();
    let mut pending = vec![(str_of(dist.as_os_str(), dist)?.to_owned(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        let read = |error| Error::io(Path::new(&folder), error);
        for entry in fs::read_dir(&folder).map_err(read)? {
            let entry = entry.map_err(read)?;
            let name = entry.file_name();
            let name = str_of(&name, &entry.path())?;
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{folder}{MAIN_SEPARATOR}{name}");
            let served = if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if Path::new(&path).is_dir() {
                built.folders.push(served.clone());
                pending.push((path, served));
            } else {
                built.files.push(File { served, path });
            }
        }
    }
    built.files.sort_by(|a, b| a.served.cmp(&b.served));
    built.folders.sort();
    Ok(built)
}

/// Returns `text` as UTF-8, or the error for `path`, which holds it.
fn str_of<'a>(text: &'a OsStr, path: &Path) -> Result<&'a str, Error> {
    text.to_str().ok_or_else(|| Error {
        path: path.to_path_buf(),
        cause: Cause::NotUtf8,
    })
}

/// Returns the array that `hapto_webview::include_page!` includes, an `Asset`
/// for each of `files`.
fn list_text(files: &[File]) -> String {
    let mut text =
        String::from("// Written by hapto_build::embed_page(): the files of page/dist.\n[\n");
    for File { served, path } in files {
        // A string's Debug form is a Rust string literal, with its quotes
        // and backslashes escaped.
        let _ = writeln!(
            text,
            "    Asset {{ path: {served:?}, bytes: include_bytes!({path:?}) }},"
        );
    }
    text.push_str("]\n");
    text
}

#[cfg(test)]
mod tests;
