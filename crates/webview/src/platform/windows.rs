//! WebView2, the web engine on Windows, in the plugin's own process.

use std::path::PathBuf;

use hapto_host::Size;
use raw_window_handle::HasWindowHandle;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{Rect, WebContext, WebView};

use super::{Load, WebEngine};
use crate::wry_page;

/// The page in a WebView2 window, a child of the host's window.
pub(crate) struct WebView2(WebView);

impl WebEngine for WebView2 {
    const FOLDER: &'static str = "WebView2";

    fn open(
        load: Load,
        parent: &impl HasWindowHandle,
        size: Size,
        scale: f64,
    ) -> Result<WebView2, String> {
        let mut context = WebContext::new(Some(load.folder));
        let webview = wry_page::builder(
            &mut context,
            load.dev,
            load.assets,
            load.receive,
            load.devtools,
        )
        // WebView2 opens a file dropped on it from outside in the page's
        // place. A drop handler turns that off, and this one takes the files
        // to nothing.
        .with_drag_drop_handler(|_| true)
        .with_bounds(bounds(size, scale))
        // The WebView starts hidden and is shown once it has started, because
        // wry leaves its window in the host's window when the WebView fails
        // to start, and a hidden window shows nothing there.
        .with_visible(false)
        .build_as_child(parent)
        .map_err(|error| format!("the WebView did not start: {error}"))?;
        set_scale(&webview, scale);
        #[cfg(target_arch = "arm64ec")]
        set_bounds_again(&webview, size, scale);
        // If showing fails, dropping `webview` destroys its window.
        webview
            .set_visible(true)
            .map_err(|error| format!("the WebView did not show: {error}"))?;
        Ok(WebView2(webview))
    }

    /// Returns the temporary folder, which is the user's own on Windows.
    fn fallback() -> Option<PathBuf> {
        Some(std::env::temp_dir())
    }

    fn evaluate(&self, script: &str) {
        let _ = self.0.evaluate_script(script);
    }

    fn place(&self, size: Size, scale: f64) {
        set_scale(&self.0, scale);
        let _ = self.0.set_bounds(bounds(size, scale));
        #[cfg(target_arch = "arm64ec")]
        set_bounds_again(&self.0, size, scale);
    }

    fn focus_host(&self) -> Result<(), String> {
        self.0.focus_parent().map_err(|error| error.to_string())
    }

    /// Passes on nothing, because the host's message loop dispatches
    /// WebView2's events, and the page's messages reach the editor from
    /// there. Returns `None`, because wry has no event for a WebView2 page
    /// that has gone.
    fn poll(&self) -> Option<String> {
        None
    }
}

/// Returns the WebView's bounds, which cover the host's window, in physical
/// pixels.
fn bounds(size: Size, scale: f64) -> Rect {
    Rect {
        position: PhysicalPosition::new(0, 0).into(),
        size: physical(size, scale).into(),
    }
}

/// Returns `size` in physical pixels.
fn physical(size: Size, scale: f64) -> PhysicalSize<u32> {
    let pixels = |logical: u32| (f64::from(logical) * scale).round() as u32;
    PhysicalSize::new(pixels(size.width), pixels(size.height))
}

/// Has WebView2 draw the page at the host's `scale`.
///
/// Without this it follows the screen's scale and the text size that the user
/// set in Windows. A host may give another scale or none, and the page would
/// then have more or less room than its size.
#[allow(
    unsafe_code,
    reason = "WebView2's interface has only unsafe calls, and wry never sets the scale"
)]
fn set_scale(webview: &WebView, scale: f64) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller3;
    use windows::core::Interface as _;
    use wry::WebViewExtWindows as _;

    // A runtime too old to have the interface keeps to the screen's scale.
    let Ok(controller) = webview.controller().cast::<ICoreWebView2Controller3>() else {
        return;
    };
    // SAFETY: the controller is alive, because this holds a reference to it,
    // and this is the thread that made it, as `WebView` can't leave it.
    unsafe {
        let _ = controller.SetShouldDetectMonitorScaleChanges(false);
        let _ = controller.SetRasterizationScale(scale);
    }
}

/// Gives WebView2 the page's size a second time, because on Arm64EC the
/// rectangle that wry passes to `SetBounds` can arrive wrong.
///
/// WebView2 is x86-64 code there, so a call to it goes through a thunk that
/// moves the arguments to where x86-64 code expects them. The compiler names a
/// thunk after the sizes of the arguments. It gives a call that takes a pointer
/// and a `RECT` the same thunk as a call that takes a pointer and a `u128`,
/// although the two calls pass their second argument in different registers.
/// The linker keeps one of the two, so a module that makes both calls can pass
/// the wrong rectangle. `SetBoundsAndZoomFactor` has a third argument, so its
/// thunk has a name of its own. LLVM fixed the names on its main branch in
/// November 2026, so this can go once Rust uses an LLVM with that fix.
#[cfg(target_arch = "arm64ec")]
#[allow(
    unsafe_code,
    reason = "WebView2's interface has only unsafe calls, and wry makes no other"
)]
fn set_bounds_again(webview: &WebView, size: Size, scale: f64) {
    use wry::WebViewExtWindows as _;

    let controller = webview.controller();
    let size = physical(size, scale);
    let mut bounds = Default::default();
    let mut zoom = 0.0;
    // SAFETY: the controller is alive, because this holds a reference to it,
    // and this is the thread that made it, as `WebView` can't leave it. The
    // first two calls write to live variables of the types that they name.
    unsafe {
        if controller.Bounds(&mut bounds).is_err() || controller.ZoomFactor(&mut zoom).is_err() {
            return;
        }
        bounds.left = 0;
        bounds.top = 0;
        bounds.right = size.width as i32;
        bounds.bottom = size.height as i32;
        let _ = controller.SetBoundsAndZoomFactor(bounds, zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webview2_s_folder_keeps_its_name() {
        // A new name would leave every user's WebView2 data behind.
        assert_eq!(WebView2::FOLDER, "WebView2");
    }
}
