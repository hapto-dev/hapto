//! The view on Linux, where it attaches to an X11 window. A host that also
//! offers a Wayland surface first asks whether the view supports
//! `WaylandSurfaceID`. The view declines, so the host gives it an X11 window.

use std::ffi::{CStr, c_ulong, c_void};

use raw_window_handle::{RawWindowHandle, XlibWindowHandle};

use crate::ParentWindow;

/// The platform type that the view attaches to, as the SDK names it.
pub(super) const PLATFORM_TYPE: Option<&CStr> = Some(c"X11EmbedWindowID");

/// Whether the view takes the host's content scale. An X11 window's size is
/// in pixels, so the view needs the scale to find the editor's logical
/// size.
pub(super) const TAKES_SCALE: bool = true;

/// Returns the host's window as an editor takes it, or `None` for 0. The
/// host passes the window's X11 id as the pointer's value.
pub(super) fn parent_window(parent: *mut c_void) -> Option<ParentWindow> {
    let window = c_ulong::try_from(parent.addr())
        .ok()
        .filter(|&id| id != 0)?;
    Some(ParentWindow::new(RawWindowHandle::Xlib(
        XlibWindowHandle::new(window),
    )))
}
