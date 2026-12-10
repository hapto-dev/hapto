//! The window a host makes for a plugin's editor, as a safe value.

use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};

use crate::{HostMenus, SystemMenu};

/// The host's window an [`Editor`](crate::Editor) opens inside, as a
/// toolkit takes it: through [`HasWindowHandle`].
///
/// Only an exporter makes one, from the window a host hands it or an app
/// lends it, and lends it to [`Editor::open`](crate::Editor::open) for that
/// call alone. It cannot be cloned or kept, so a handle borrowed from it
/// names the window made for that open. A host may still remove the editor
/// while `open` runs, as a message loop run inside it delivers, and destroy
/// the window before `open` returns. A toolkit's calls on it then fail, but on
/// macOS the `ParentWindow` keeps the host's view alive until `open` returns.
/// Either way, [`close`](crate::Editor::close) follows `open`.
///
/// # Examples
///
/// ```
/// use raw_window_handle::{HasWindowHandle, RawWindowHandle};
/// use hapto_host::ParentWindow;
///
/// /// What an editor's `open` reads before it makes its window inside.
/// fn platform(parent: &ParentWindow) -> &'static str {
///     match parent.window_handle().map(|handle| handle.as_raw()) {
///         Ok(RawWindowHandle::Win32(_)) => "a Win32 window",
///         Ok(RawWindowHandle::AppKit(_)) => "an AppKit view",
///         Ok(_) => "another platform's window",
///         Err(_) => "no window",
///     }
/// }
/// ```
#[derive(Debug)]
pub struct ParentWindow {
    raw: RawWindowHandle,
    /// The host's menus for the plugin's parameters, where it offers them.
    menus: Option<HostMenus>,
}

impl ParentWindow {
    /// The window `raw` names, which the host keeps valid until it removes
    /// the editor; the exporter lends it to the editor's `open` alone.
    #[cfg_attr(
        not(any(
            all(
                any(windows, target_os = "linux", target_os = "macos"),
                feature = "vst3"
            ),
            feature = "standalone",
            hapto_au
        )),
        expect(
            dead_code,
            reason = "the VST3 exporter opens an editor on Windows, Linux and \
                      macOS alone, the Audio Units one on macOS, and the \
                      standalone one in the app's window"
        )
    )]
    pub(crate) fn new(raw: RawWindowHandle) -> Self {
        #[cfg(target_os = "macos")]
        if let RawWindowHandle::AppKit(view) = raw {
            // SAFETY: an exporter makes an AppKit handle only from the live
            // `NSView` that a host or an app hands it, so the view can be
            // retained here, and `drop` releases it.
            unsafe { objc_retain(view.ns_view.as_ptr()) };
        }
        ParentWindow { raw, menus: None }
    }
}

impl ParentWindow {
    /// Returns the host's menus for the plugin's parameters, which an editor
    /// keeps while it is open, or `None` where the host offers none. Only a
    /// VST3 host that offers `IComponentHandler3` does.
    pub fn host_menus(&self) -> Option<&HostMenus> {
        self.menus.as_ref()
    }

    /// Returns the system's context menu over the window, which an editor
    /// keeps while it is open, or `None` where the system has none to offer,
    /// as on Linux, where an editor's own toolkit draws its menus.
    pub fn system_menu(&self) -> Option<SystemMenu> {
        SystemMenu::over(self.raw)
    }

    /// The window, with the host's `menus`.
    #[cfg_attr(
        not(all(
            any(windows, target_os = "linux", target_os = "macos"),
            feature = "vst3"
        )),
        expect(dead_code, reason = "only VST3 hosts offer menus")
    )]
    pub(crate) fn with_host_menus(mut self, menus: HostMenus) -> Self {
        self.menus = Some(menus);
        self
    }
}

#[cfg(all(target_os = "macos", hapto_native_format))]
impl ParentWindow {
    /// The `NSView` at `view`, or `None` for null. An exporter makes it only
    /// from a live view that a host hands it or that the exporter made, as
    /// [`new`](Self::new) asks.
    pub(crate) fn app_kit(view: *mut std::ffi::c_void) -> Option<Self> {
        let view = std::ptr::NonNull::new(view)?;
        Some(ParentWindow::new(RawWindowHandle::AppKit(
            raw_window_handle::AppKitWindowHandle::new(view),
        )))
    }
}

#[cfg(target_os = "macos")]
impl Drop for ParentWindow {
    fn drop(&mut self) {
        if let RawWindowHandle::AppKit(view) = self.raw {
            // SAFETY: `new` retained the view, so this release balances it.
            unsafe { objc_release(view.ns_view.as_ptr()) };
        }
    }
}

// The Objective-C runtime's reference counting, which keeps a host's view
// alive while a `ParentWindow` names it.
#[cfg(target_os = "macos")]
#[link(name = "objc", kind = "dylib")]
unsafe extern "C" {
    fn objc_retain(object: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn objc_release(object: *mut std::ffi::c_void);
}

impl HasWindowHandle for ParentWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: an exporter makes a `ParentWindow` only for the editor's
        // `open` and lends it to that call alone; it is not `Clone`, and
        // nothing outside this crate can make one. The VST3 exporter makes it
        // from the non-null window a host handed it to attach an editor to,
        // which the host keeps until it removes the editor; a host may do so
        // from inside `open` and destroy the window, but a Win32 window handle
        // is checked by the system at each use, and an X11 window id by the X
        // server at each request, so a destroyed one makes a call fail and
        // touches no memory. An X11 id is a number, not a pointer, and Hapto
        // sends no request on it in the host's process. An AppKit view is a
        // pointer, which `new` retains until the `ParentWindow` drops, so it
        // outlives every handle borrowed from it, even when the host removes
        // the editor during `open`. The standalone exporter makes it from a
        // window the app lends `StandaloneEditor::open` by reference, a borrow
        // that lasts the whole call, so that window lives while `open` runs
        // whatever the platform's handle is, a pointer into this process
        // included. `borrow_raw` asks its users to be ready for a window
        // deleted or replaced. The exporters' own tests make one from a number
        // that names no window, or on macOS from an object of the test host's
        // own, for stub editors that never borrow it.
        Ok(unsafe { WindowHandle::borrow_raw(self.raw) })
    }
}
