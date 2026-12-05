//! The page's list: every file below `page/dist` by its served path, the array
//! that `include_page!` includes, what the build script tells Cargo, and the
//! errors.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::{env, fs, io, process};

use super::{Error, File, LIST_FILE, LIST_VARIABLE, build, list_text, str_of, walk};

/// A folder of a test's own under the system's temporary folder, removed
/// when it drops.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("hapto-build-{}-{n}", process::id()));
        // A run killed before its folders dropped may have left this one.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a scratch folder");
        Scratch(path)
    }

    /// Writes `text` to `path` below the folder, making its folders.
    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().expect("a parent")).expect("its folders");
        fs::write(file, text).expect("the file");
    }

    /// The list that `build` wrote here.
    fn list(&self) -> String {
        fs::read_to_string(self.0.join(LIST_FILE)).expect("the list")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The served paths of the files that `walk` finds below `dist`.
fn served(dist: &Path) -> Vec<String> {
    let built = walk(dist).expect("the files");
    built.files.into_iter().map(|file| file.served).collect()
}

/// The first directive, which names the list for `include_page!`.
fn list_variable(out: &Scratch) -> String {
    let list = out.0.join(LIST_FILE);
    format!("cargo::rustc-env={LIST_VARIABLE}={}", list.display())
}

#[test]
fn every_file_below_the_folder_is_listed_by_its_served_path_in_order() {
    let dist = Scratch::new();
    dist.write("index.html", "<!doctype html>");
    dist.write("assets/index-4f2a.js", "");
    dist.write("assets/fonts/plex.woff2", "");
    dist.write("favicon.svg", "");
    assert_eq!(
        served(&dist.0),
        [
            "assets/fonts/plex.woff2",
            "assets/index-4f2a.js",
            "favicon.svg",
            "index.html",
        ]
    );
    let built = walk(&dist.0).expect("the files");
    assert_eq!(built.folders, ["assets", "assets/fonts"]);
}

#[test]
fn files_and_folders_whose_names_start_with_a_dot_are_left_out() {
    let dist = Scratch::new();
    dist.write("index.html", "<!doctype html>");
    dist.write(".DS_Store", "");
    dist.write("assets/.DS_Store", "");
    dist.write(".vite/manifest.json", "{}");
    assert_eq!(served(&dist.0), ["index.html"]);
    let built = walk(&dist.0).expect("the files");
    assert_eq!(built.folders, ["assets"]);
}

#[test]
fn each_file_is_an_asset_that_includes_its_own_path() {
    let dist = Scratch::new();
    dist.write("assets/index.js", "");
    let built = walk(&dist.0).expect("the files");
    let path = dist.0.join("assets").join("index.js");
    let path = path.to_str().expect("a UTF-8 path");
    let asset =
        format!("    Asset {{ path: \"assets/index.js\", bytes: include_bytes!({path:?}) }},\n");
    let text = list_text(&built.files);
    assert!(text.contains(&asset), "{text}");
}

#[test]
fn a_list_of_no_files_is_an_empty_array() {
    let text = list_text(&[]);
    assert!(text.ends_with("\n[\n]\n"), "{text}");
}

#[test]
fn a_quote_or_a_backslash_in_a_path_is_escaped() {
    let file = File {
        served: String::from("a\"b\\c.js"),
        path: String::from("/page/a\"b\\c.js"),
    };
    let text = list_text(&[file]);
    assert!(
        text.contains(r#"path: "a\"b\\c.js", bytes: include_bytes!("/page/a\"b\\c.js")"#),
        "{text}"
    );
}

#[cfg(any(unix, windows))]
#[test]
fn a_path_that_is_not_utf8_is_an_error_that_names_it_in_both_forms() {
    #[cfg(unix)]
    let name = {
        use std::os::unix::ffi::OsStrExt as _;
        std::ffi::OsStr::from_bytes(b"logo-\xff.png").to_owned()
    };
    #[cfg(windows)]
    let name = {
        use std::os::windows::ffi::OsStringExt as _;
        // An unpaired surrogate, which a Windows file name may hold.
        std::ffi::OsString::from_wide(&[0x6C, 0xD800])
    };
    let path = Path::new("dist").join(&name);
    let error = str_of(&name, &path).expect_err("no UTF-8");
    let message = error.to_string();
    assert!(message.starts_with("dist"), "{message}");
    assert!(message.ends_with("the path isn't UTF-8, so the page's list can't name it"));
    assert_eq!(format!("{error:?}"), message);
}

#[test]
fn an_io_error_names_its_path() {
    let error = Error::io(Path::new("page/dist/assets"), io::Error::other("denied"));
    assert_eq!(error.to_string(), "page/dist/assets: denied");
    assert_eq!(format!("{error:?}"), "page/dist/assets: denied");
    assert!(std::error::Error::source(&error).is_some());
}

#[test]
fn a_built_page_is_listed_and_each_of_its_folders_is_watched() {
    let root = Scratch::new();
    let out = Scratch::new();
    root.write("page/dist/index.html", "<!doctype html>");
    root.write("page/dist/assets/index-4f2a.js", "");
    root.write("page/dist/assets/fonts/plex.woff2", "");
    let directives = build(&root.0, &out.0, true).expect("the build");
    assert_eq!(
        directives,
        [
            list_variable(&out),
            "cargo::rerun-if-changed=page/dist".to_owned(),
            "cargo::rerun-if-changed=page/dist/assets".to_owned(),
            "cargo::rerun-if-changed=page/dist/assets/fonts".to_owned(),
        ]
    );
    let list = out.list();
    for served in [
        "index.html",
        "assets/index-4f2a.js",
        "assets/fonts/plex.woff2",
    ] {
        assert!(list.contains(&format!("path: \"{served}\"")), "{list}");
    }
}

#[test]
fn a_page_not_built_is_an_empty_list_that_watches_the_page_folder() {
    let root = Scratch::new();
    let out = Scratch::new();
    root.write("page/package.json", "{}");
    let debug = build(&root.0, &out.0, false).expect("the build");
    assert_eq!(
        debug,
        [
            list_variable(&out),
            "cargo::rerun-if-changed=page".to_owned()
        ]
    );
    assert!(out.list().ends_with("\n[\n]\n"));

    let release = build(&root.0, &out.0, true).expect("the build");
    assert_eq!(release.len(), 3, "{release:?}");
    assert_eq!(
        release[2],
        "cargo::warning=the page is not built, so the plugin has no editor. \
         `cargo hapto build` builds the page"
    );
}

#[test]
fn a_built_page_with_no_index_is_left_out_and_every_build_warns() {
    let root = Scratch::new();
    let out = Scratch::new();
    root.write("page/dist/assets/index.js", "");
    for release in [false, true] {
        let directives = build(&root.0, &out.0, release).expect("the build");
        assert_eq!(
            directives.last().map(String::as_str),
            Some("cargo::warning=page/dist has no index.html, so the plugin embeds none of it")
        );
        assert!(out.list().ends_with("\n[\n]\n"), "{}", out.list());
    }
}

#[test]
#[should_panic(expected = "Add the page there, or remove the call from build.rs")]
fn a_crate_with_no_page_folder_is_a_mistake_in_its_build_script() {
    let root = Scratch::new();
    let out = Scratch::new();
    let _ = build(&root.0, &out.0, false);
}
