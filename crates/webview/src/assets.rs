//! The page's files, which are built into the plugin, and how the WebView is
//! served them. It also holds the URL that the WebView loads.

use percent_encoding::percent_decode_str;

/// The scheme that serves the page built into the plugin. The origin that the
/// page then has differs between engines, and `wry_page`'s `ORIGIN` names it.
pub(crate) const SCHEME: &str = "hapto";

/// The URL of the page built into the plugin, at [`SCHEME`].
const EMBEDDED: &str = "hapto://localhost/index.html";

/// One file of a page built into the plugin: its path below the page's root, as
/// the page's HTML names it, and its bytes, as `include_bytes!` gives them.
/// [`include_page!`](crate::include_page!) lists a plugin's built page as
/// these.
///
/// # Examples
///
/// A page written by hand, as a test might use one:
///
/// ```
/// use hapto_webview::Asset;
///
/// // A page of one file; a built page lists its script and styles too.
/// const PAGE: &[Asset] = &[Asset {
///     path: "index.html",
///     bytes: b"<!doctype html><title>Gain</title><p>Gain</p>",
/// }];
/// assert_eq!(PAGE[0].path, "index.html");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    /// Its path below the page's root, with `/` separators and no leading
    /// one: `index.html`, `assets/index-4f2a.js`.
    pub path: &'static str,
    /// Its bytes.
    pub bytes: &'static [u8],
}

/// Includes the plugin's built page for [`Page::new`](crate::Page::new), the
/// files that the crate's build script lists with `hapto_build::embed_page()`.
///
/// It gives `&'static [Asset]`. The list is empty while the page isn't
/// built, and [`Page::into_editor`](crate::Page::into_editor) then gives an
/// editor only in a debug build that loads the page from a dev server.
///
/// # Examples
///
/// This crate's own build script lists a page of two files, for this
/// example:
///
/// ```
/// use hapto_webview::Asset;
///
/// let page: &[Asset] = hapto_webview::include_page!();
/// let paths: Vec<&str> = page.iter().map(|asset| asset.path).collect();
/// assert_eq!(paths, ["assets/page.css", "index.html"]);
/// ```
///
/// A plugin hands the files to its page through [`page!`](crate::page!).
#[macro_export]
macro_rules! include_page {
    () => {{
        // The list names `Asset` alone, so that the macro works through a
        // renamed dependency too.
        use $crate::Asset;
        const FILES: &[Asset] = &include!(env!(
            "HAPTO_PAGE_LIST",
            "hapto_webview::include_page!() needs the crate's build script to call hapto_build::embed_page()"
        ));
        FILES
    }};
}

/// Returns the plugin's [`Page`](crate::Page), made from its editor's parts
/// and the files that the crate's build script embeds. It is
/// `Page::new(parts, include_page!())`.
///
/// # Examples
///
/// A plugin's editor, in its [`Plugin::editor`](hapto_host::Plugin::editor):
///
/// ```
/// # use hapto_host::{Editor, EditorParts, Size};
/// fn editor(parts: &EditorParts) -> Option<Box<dyn Editor>> {
///     hapto_webview::page!(parts)
///         .with_size(Size {
///             width: 420,
///             height: 160,
///         })
///         .into_editor()
/// }
/// ```
#[macro_export]
macro_rules! page {
    ($parts:expr) => {
        $crate::Page::new($parts, $crate::include_page!())
    };
}

/// What the scheme answers a request for one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Served {
    pub(crate) status: u16,
    pub(crate) content_type: &'static str,
    pub(crate) body: &'static [u8],
}

/// Answers a request for `path` from `assets`: the file, with its content
/// type, or 404 for a path no asset has. The root is `index.html`.
pub(crate) fn serve(assets: &'static [Asset], path: &str) -> Served {
    // The engines leave a name's escapes in the URL's path, such as `%20` for
    // a space, and the files are listed by their names.
    let path = percent_decode_str(path).decode_utf8_lossy();
    let path = match path.trim_start_matches('/') {
        "" => "index.html",
        path => path,
    };
    match assets.iter().find(|asset| asset.path == path) {
        Some(asset) => Served {
            status: 200,
            content_type: content_type(path),
            body: asset.bytes,
        },
        None => Served {
            status: 404,
            content_type: "text/plain; charset=utf-8",
            body: b"not found",
        },
    }
}

/// The content type of a file, by its extension.
fn content_type(path: &str) -> &'static str {
    let extension = path.rsplit_once('.').map(|(_, extension)| extension);
    match extension {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// The URL the page loads: `dev`, a dev server's, when there is one, and
/// the page built into the plugin otherwise.
pub(crate) fn page_url(dev: Option<&str>) -> String {
    dev.unwrap_or(EMBEDDED).to_owned()
}

/// Whether a document at `url` is the page. That is either the page built
/// into the plugin, which the engine loads from the origin `embedded`, or,
/// when `dev` names a dev server, a page from that server's origin. The
/// WebView goes nowhere else, and takes no message from anywhere else.
pub(crate) fn is_page(url: &str, embedded: &str, dev: Option<&str>) -> bool {
    let Some(origin) = origin(url) else {
        return false;
    };
    origin == embedded || dev.and_then(self::origin) == Some(origin)
}

/// The scheme, host and port of `url`, the part before its path; `None`
/// for a URL with no `://`.
fn origin(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    url.get(..scheme.len() + "://".len() + authority)
}

/// The dev server a debug build loads the page from: `HAPTO_PAGE_DEV_URL`,
/// when it is set and not empty.
#[cfg(debug_assertions)]
pub(crate) fn dev_url() -> Option<String> {
    std::env::var("HAPTO_PAGE_DEV_URL")
        .ok()
        .filter(|url| !url.is_empty())
}

/// A release build never reads `HAPTO_PAGE_DEV_URL`: it always loads the page
/// built into the plugin.
#[cfg(not(debug_assertions))]
pub(crate) fn dev_url() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The origin that WebView2 loads the page built into the plugin from.
    const EMBEDDED_ORIGIN: &str = "http://hapto.localhost";

    const PAGE: &[Asset] = &[
        Asset {
            path: "index.html",
            bytes: b"<!doctype html>",
        },
        Asset {
            path: "assets/index.js",
            bytes: b"export {};",
        },
        Asset {
            path: "assets/index.css",
            bytes: b"body {}",
        },
    ];

    #[test]
    fn the_root_and_each_file_are_served_with_their_content_type() {
        for path in ["/", "", "/index.html"] {
            let served = serve(PAGE, path);
            assert_eq!(
                (served.status, served.content_type, served.body),
                (200, "text/html; charset=utf-8", &b"<!doctype html>"[..]),
                "{path:?}"
            );
        }
        let script = serve(PAGE, "/assets/index.js");
        assert_eq!(script.content_type, "text/javascript; charset=utf-8");
        assert_eq!(script.body, b"export {};");
        let styles = serve(PAGE, "/assets/index.css");
        assert_eq!(styles.content_type, "text/css; charset=utf-8");
    }

    #[test]
    fn anything_else_is_not_found() {
        for path in [
            "/missing.js",
            "/assets/",
            "/../index.html",
            "/ASSETS/INDEX.JS",
            "/index.html/",
        ] {
            let served = serve(PAGE, path);
            assert_eq!(served.status, 404, "{path:?}");
            assert_eq!(served.body, b"not found");
        }
    }

    #[test]
    fn a_name_with_a_space_or_a_letter_outside_ascii_is_served_from_its_escaped_path() {
        const NAMED: &[Asset] = &[Asset {
            path: "assets/my logo \u{e9}.png",
            bytes: b"png",
        }];
        let served = serve(NAMED, "/assets/my%20logo%20%C3%A9.png");
        assert_eq!(
            (served.status, served.content_type, served.body),
            (200, "image/png", &b"png"[..])
        );
    }

    #[test]
    fn the_kinds_of_file_a_page_build_writes_have_their_content_types() {
        for (path, kind) in [
            ("photo.jpg", "image/jpeg"),
            ("photo.webp", "image/webp"),
            ("font.woff", "font/woff"),
            ("font.ttf", "font/ttf"),
            ("module.wasm", "application/wasm"),
        ] {
            assert_eq!(content_type(path), kind, "{path}");
        }
    }

    #[test]
    fn a_file_of_an_unknown_kind_is_bytes() {
        assert_eq!(content_type("data.bin"), "application/octet-stream");
        assert_eq!(content_type("README"), "application/octet-stream");
        assert_eq!(content_type("font.woff2"), "font/woff2");
    }

    #[test]
    fn the_embedded_page_at_the_scheme_unless_a_dev_server_is_given() {
        assert_eq!(page_url(None), format!("{SCHEME}://localhost/index.html"));
        assert_eq!(
            page_url(Some("http://localhost:5173/")),
            "http://localhost:5173/"
        );
    }

    #[test]
    fn only_the_page_is_the_page() {
        for url in [
            "http://hapto.localhost/index.html",
            "http://hapto.localhost/",
            "http://hapto.localhost",
            "http://hapto.localhost/assets/index.js?v=1",
        ] {
            assert!(is_page(url, EMBEDDED_ORIGIN, None), "{url}");
        }
        for url in [
            "file:///C:/Users/me/kick.wav",
            "https://example.com/",
            "http://hapto.localhost.example.com/",
            "http://hapto.localhost@example.com/",
            "http://hapto.localhost:8080/",
            "https://hapto.localhost/",
            "about:blank",
            "",
        ] {
            assert!(!is_page(url, EMBEDDED_ORIGIN, None), "{url}");
        }
    }

    #[test]
    fn a_dev_servers_page_is_the_page_only_when_it_is_given() {
        let dev = Some("http://localhost:5173/");
        assert!(!is_page("http://localhost:5173/", EMBEDDED_ORIGIN, None));
        assert!(is_page("http://localhost:5173/", EMBEDDED_ORIGIN, dev));
        assert!(is_page(
            "http://localhost:5173/src/main.tsx",
            EMBEDDED_ORIGIN,
            dev
        ));
        assert!(is_page(
            "http://localhost:5173",
            EMBEDDED_ORIGIN,
            Some("http://localhost:5173")
        ));
        assert!(!is_page("http://localhost:51730/", EMBEDDED_ORIGIN, dev));
        assert!(!is_page("http://localhost:5174/", EMBEDDED_ORIGIN, dev));
        assert!(is_page(
            "http://hapto.localhost/index.html",
            EMBEDDED_ORIGIN,
            dev
        ));
        assert!(!is_page(
            "https://example.com/",
            EMBEDDED_ORIGIN,
            Some("not a url")
        ));
    }

    #[test]
    #[cfg(not(debug_assertions))]
    fn a_release_build_never_has_a_dev_server() {
        assert_eq!(dev_url(), None);
    }
}
