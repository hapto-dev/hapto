//! The page in a wry WebView, as every engine builds it. This module holds the
//! scheme that serves the page's files, the checks that keep the WebView on
//! the page, and what a release build turns off. WebView2 and WKWebView build
//! the WebView in the host's process, and WebKitGTK builds it in the page's
//! helper process.

use std::borrow::Cow;
use std::panic::{self, AssertUnwindSafe};

use wry::http::header::{CONTENT_TYPE, HeaderValue};
use wry::http::{Response, StatusCode};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use crate::Asset;
use crate::assets::{SCHEME, Served, is_page, page_url, serve};

/// The origin that the page built into the plugin has. WebView2 can't register
/// a scheme of its own, so wry serves the page's `hapto://localhost/` at
/// `http://hapto.localhost/` there. WebKit serves the scheme as it is.
#[cfg(windows)]
pub(crate) const ORIGIN: &str = "http://hapto.localhost";
/// The origin that the page built into the plugin has, the page's own scheme.
#[cfg(not(windows))]
pub(crate) const ORIGIN: &str = "hapto://localhost";

/// Returns a builder for a WebView that shows the page: the dev server's
/// page when `dev` names one, or else the page built into the plugin, served
/// from `assets` at the page's scheme, at [`ORIGIN`]. The WebView passes each
/// message that the page posts to `receive`. It keeps the browser's menu, its
/// shortcuts and its inspector when `devtools` is set, as a debug build of the
/// plugin does.
///
/// A context serves a scheme for every WebView in it, and wry refuses to
/// register one twice. So in a context that serves the scheme already, as
/// the helper's does after its first page, the WebView gets the files of the
/// page that registered it, which are the same plugin's.
pub(crate) fn builder<'a>(
    context: &'a mut WebContext,
    dev: Option<String>,
    assets: &'static [Asset],
    receive: impl Fn(String) + 'static,
    devtools: bool,
) -> WebViewBuilder<'a> {
    let navigable = dev.clone();
    let registered = context.is_custom_protocol_registered(SCHEME);
    let builder = WebViewBuilder::new_with_web_context(context).with_url(page_url(dev.as_deref()));
    let builder = if registered {
        builder
    } else {
        builder.with_custom_protocol(SCHEME.to_owned(), move |_, request| {
            respond(assets, request.uri().path())
        })
    };
    let builder = builder
        .with_ipc_handler(move |request| {
            // Only the page speaks for the user, so any other document's
            // message is dropped.
            if is_page(&request.uri().to_string(), ORIGIN, dev.as_deref()) {
                receive(request.into_body());
            }
        })
        // The WebView shows the page and nothing else, so a link or a script
        // can't take it elsewhere or open a new window. wry refuses a new
        // window by default too, and the handler keeps the rule if that
        // default changes.
        .with_navigation_handler(move |url| is_page(&url, ORIGIN, navigable.as_deref()))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        // The page takes the keyboard when it is clicked, not as it opens, so
        // the host keeps it until then.
        .with_focused(false);
    with_devtools(builder, devtools)
}

/// Keeps the browser's menu, its shortcuts and its inspector when `devtools`
/// is set, and turns them off otherwise. WebView2 has settings for its menu and
/// its shortcuts. WebKitGTK and WKWebView have no browser shortcuts and no
/// setting that turns their menu off, so the page cancels the right click that
/// opens the menu. Each is set, because wry's defaults follow the build that
/// wry is in, which for the page's helper isn't the plugin's.
fn with_devtools(builder: WebViewBuilder<'_>, devtools: bool) -> WebViewBuilder<'_> {
    let builder = builder.with_devtools(devtools);
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows as _;
        builder
            .with_default_context_menus(devtools)
            .with_browser_accelerator_keys(devtools)
    };
    #[cfg(not(windows))]
    let builder = if devtools {
        builder
    } else {
        builder.with_initialization_script(NO_CONTEXT_MENU)
    };
    builder
}

/// A script that cancels the default action of a right click, so the engine
/// shows no menu of its own. A listener of the page's own still runs.
#[cfg(not(windows))]
const NO_CONTEXT_MENU: &str =
    "document.addEventListener('contextmenu', (event) => event.preventDefault(), true);";

/// Returns the response to a request for `path`, which borrows the file's
/// bytes from `assets`.
fn respond(assets: &'static [Asset], path: &str) -> Response<Cow<'static, [u8]>> {
    answer(|| serve(assets, path))
}

/// The response to a request whose serving panicked.
const FAILED: Served = Served {
    status: 500,
    content_type: "text/plain; charset=utf-8",
    body: b"the file could not be served",
};

/// Returns the response for what `serve` returns, or a 500 response if it
/// panics, because it runs inside the WebView's callback, where a panic must
/// not unwind.
fn answer(serve: impl FnOnce() -> Served) -> Response<Cow<'static, [u8]>> {
    let served = panic::catch_unwind(AssertUnwindSafe(serve)).unwrap_or(FAILED);
    let mut response = Response::new(Cow::Borrowed(served.body));
    *response.status_mut() = StatusCode::from_u16(served.status).unwrap_or(StatusCode::NOT_FOUND);
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(served.content_type));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::PAGE;

    #[test]
    fn the_page_built_in_is_the_page_at_the_engine_s_origin() {
        assert!(is_page(&format!("{ORIGIN}/index.html"), ORIGIN, None));
        // WebKit serves the page's scheme as it is.
        if cfg!(not(windows)) {
            assert_eq!(page_url(None), format!("{ORIGIN}/index.html"));
        }
    }

    #[test]
    fn a_file_is_served_and_a_panic_while_serving_answers_500() {
        let served = respond(PAGE, "/index.html");
        assert_eq!(served.status(), StatusCode::OK);
        assert_eq!(served.body().as_ref(), b"<!doctype html>");
        let failed = answer(|| panic!("a bug while serving"));
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(
            failed.headers().get(CONTENT_TYPE),
            Some(&HeaderValue::from_static("text/plain; charset=utf-8"))
        );
    }
}
