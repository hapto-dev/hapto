//! WebView2, the web engine on Windows, in the plugin's own process.

use std::num::NonZeroIsize;
use std::path::PathBuf;

use hapto_host::Size;
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetWindowRect, PostQuitMessage, WINDOW_EX_STYLE, WS_POPUP,
};
use windows::core::w;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{Rect, WebContext, WebView, WebViewExtWindows as _};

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
        let host = win32_window(parent)?;
        let start = StartWindow::for_host(host)?;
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
        .build_as_child(&start)
        .map_err(|error| {
            post_quit_again(&error);
            format!("the WebView did not start: {error}")
        })?;
        set_scale(&webview, scale);
        #[cfg(target_arch = "arm64ec")]
        set_bounds_again(&webview, size, scale);
        // This fails when the host closed its window during the start, and
        // dropping `webview` then destroys the page's.
        webview
            .reparent(host.0 as isize)
            .map_err(|error| format!("the WebView did not move into the host's window: {error}"))?;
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

/// Returns `parent`'s window.
///
/// # Errors
///
/// Returns why `parent` isn't a Win32 window.
fn win32_window(parent: &impl HasWindowHandle) -> Result<HWND, String> {
    let handle = parent.window_handle().map_err(|error| error.to_string())?;
    match handle.as_raw() {
        RawWindowHandle::Win32(host) => Ok(HWND(host.hwnd.get() as _)),
        _ => Err("the host's window isn't a Win32 window".to_owned()),
    }
}

/// A window of Hapto's own, never shown, that a WebView starts in.
///
/// wry runs the host's message loop until the WebView has started, so the host
/// may close its own window meanwhile. Once the browser has made the page's
/// window in that one, the start would then never end, and the host would wait
/// for good.
struct StartWindow(HWND);

#[allow(unsafe_code, reason = "Win32 has only unsafe calls")]
impl StartWindow {
    /// Makes a window for a WebView that will move into `host`. It lies where
    /// `host` does, so on the same screen, and has its DPI awareness, because
    /// Windows refuses a move between windows whose awareness differs.
    fn for_host(host: HWND) -> Result<StartWindow, String> {
        let mut place = RECT::default();
        // SAFETY: the system checks `host`, both awareness contexts come from
        // the system, `place` is a live rectangle, and the window is of the
        // system's own class, with no parent, menu or creation data.
        let window = unsafe {
            let before = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(host));
            let window = GetWindowRect(host, &mut place).and_then(|()| {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    place.left,
                    place.top,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
            });
            SetThreadDpiAwarenessContext(before);
            window
        };
        window
            .map(StartWindow)
            .map_err(|error| format!("the window that the WebView starts in did not open: {error}"))
    }
}

#[allow(
    unsafe_code,
    reason = "raw-window-handle can't check that the window lives"
)]
impl HasWindowHandle for StartWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let window = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(window));
        // SAFETY: the window that this made, which it destroys only as it
        // drops, so not while the handle borrows it.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

#[allow(unsafe_code, reason = "Win32 has only unsafe calls")]
impl Drop for StartWindow {
    fn drop(&mut self) {
        // SAFETY: the window that this made, on the thread that made it.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Posts `WM_QUIT` again if `error` says that wry's wait for the WebView took
/// one, because the host's own loop ends at it. wry doesn't pass on its exit
/// code, so that becomes 0.
#[allow(unsafe_code, reason = "Win32 has only unsafe calls")]
fn post_quit_again(error: &wry::Error) {
    if let wry::Error::WebView2Error(webview2_com::Error::TaskCanceled) = error {
        // SAFETY: the call takes a number, and reaches this thread's queue.
        unsafe { PostQuitMessage(0) };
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
