//! WKWebView, the web engine on macOS. Its view lives in the host's view and
//! process, and WebKit runs the page in processes of its own. Every Mac host
//! runs AppKit's main run loop, which is all that WebKit needs from the host's
//! process, so the page needs no helper process of Hapto's.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use hapto_host::Size;
use objc2_app_kit::NSView;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Rect, WebContext, WebView, WebViewBuilderExtDarwin, WebViewExtMacOS};

use super::{Load, WebEngine};
use crate::wry_page;

/// The page in a WKWebView, a child of the host's view.
pub(crate) struct WkWebView {
    webview: WebView,
    /// Set when WebKit's process for the page ends, as when it crashes or the
    /// system ends it to free memory, until `poll` reports it.
    ended: Rc<Cell<bool>>,
}

impl WebEngine for WkWebView {
    const FOLDER: &'static str = "WebKit";

    /// Opens the page in `parent`, which must be an AppKit view in a window,
    /// because wry reads the view's window as it builds the page.
    fn open(
        load: Load,
        parent: &impl HasWindowHandle,
        size: Size,
        _scale: f64,
    ) -> Result<WkWebView, String> {
        check_parent(parent)?;
        let ended = Rc::new(Cell::new(false));
        let on_end = Rc::clone(&ended);
        // WebKit takes no folder for a page's data on macOS, so the context
        // names none.
        let mut context = WebContext::new(None);
        let webview = wry_page::builder(
            &mut context,
            load.dev,
            load.assets,
            load.receive,
            load.devtools,
        )
        .with_data_store_identifier(store_id(&load.folder))
        .with_on_web_content_process_terminate_handler(move || on_end.set(true))
        .with_bounds(bounds(size))
        .build_as_child(parent)
        .map_err(|error| format!("the WebView did not start: {error}"))?;
        Ok(WkWebView { webview, ended })
    }

    /// Returns the temporary folder, whose path then names the page's store.
    fn fallback() -> Option<PathBuf> {
        Some(std::env::temp_dir())
    }

    fn evaluate(&self, script: &str) {
        let _ = self.webview.evaluate_script(script);
    }

    /// Sizes the page in points, which AppKit draws at the display's own
    /// scale, so the host's scale goes unused. A page whose view the host took
    /// out of its window isn't placed, because wry reads the window to place
    /// it.
    fn place(&self, size: Size, _scale: f64) {
        if self.webview.webview().window().is_some() {
            let _ = self.webview.set_bounds(bounds(size));
        }
    }

    fn focus_host(&self) -> Result<(), String> {
        self.webview
            .focus_parent()
            .map_err(|error| error.to_string())
    }

    /// Passes on nothing, because the host's run loop delivers WebKit's
    /// events, and the page's messages reach the editor from there. Returns
    /// why the page has gone once WebKit's process for it has ended.
    fn poll(&self) -> Option<String> {
        self.ended
            .replace(false)
            .then(|| "WebKit's process for the page ended".to_owned())
    }
}

/// Checks that `parent` is an AppKit view in a window.
///
/// # Errors
///
/// Returns which of the two it isn't.
#[allow(
    unsafe_code,
    reason = "the host's view comes as a pointer, which only an unsafe call reads"
)]
fn check_parent(parent: &impl HasWindowHandle) -> Result<(), String> {
    let handle = parent.window_handle().map_err(|error| error.to_string())?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return Err("the host's window isn't an AppKit view".to_owned());
    };
    // SAFETY: an AppKit handle's pointer is an `NSView`. The handle is
    // borrowed from `parent` for this call, so the view lives through it, and
    // the editor opens on the main thread, where AppKit's views are used.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    match view.window() {
        Some(_) => Ok(()),
        None => Err("the host's view is in no window".to_owned()),
    }
}

/// Returns the WebView's bounds, which cover the host's view, in points.
fn bounds(size: Size) -> Rect {
    Rect {
        position: LogicalPosition::new(0, 0).into(),
        size: LogicalSize::new(size.width, size.height).into(),
    }
}

/// Returns the id of the WebKit data store that keeps the storage of the page
/// whose engine folder is `folder`, so one folder always names one store. The
/// id is a version 8 UUID, the layout for a custom hash, made by hashing the
/// folder's path with 128-bit FNV-1a.
fn store_id(folder: &Path) -> [u8; 16] {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let hash = folder
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(OFFSET_BASIS, |hash, &byte| {
            (hash ^ u128::from(byte)).wrapping_mul(PRIME)
        });
    let mut id = hash.to_be_bytes();
    // Sets the version, 8, in the high four bits of the seventh byte, and the
    // variant, binary 10, in the top two bits of the ninth.
    id[6] = (id[6] & 0x0f) | 0x80;
    id[8] = (id[8] & 0x3f) | 0x80;
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_names_its_store_by_a_version_8_uuid_of_its_path() {
        // 128-bit FNV-1a of "a" is d228cb69 6f1a8caf 78912b70 4e4a8964, which
        // has the version already and gets the variant.
        assert_eq!(
            store_id(Path::new("a")),
            0xd228_cb69_6f1a_8caf_b891_2b70_4e4a_8964_u128.to_be_bytes()
        );
        let id = store_id(Path::new("a/WebKit"));
        assert_eq!((id[6] >> 4, id[8] >> 6), (8, 0b10));
        assert_ne!(id, store_id(Path::new("b/WebKit")));
    }

    #[test]
    fn wkwebview_s_folder_keeps_its_name() {
        // A new name would name a new store, and leave every page's storage
        // behind.
        assert_eq!(WkWebView::FOLDER, "WebKit");
    }
}
