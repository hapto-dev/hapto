//! The view on macOS, where it attaches to an AppKit view. The host passes
//! its view as the pointer.

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use raw_window_handle::{AppKitWindowHandle, RawWindowHandle};

use crate::ParentWindow;

/// The platform type that the view attaches to, as the SDK names it.
pub(super) const PLATFORM_TYPE: Option<&CStr> = Some(c"NSView");

/// Whether the view takes the host's content scale. AppKit draws a view's
/// points at the display's own scale, so the view refuses a scale, as
/// JUCE's does.
pub(super) const TAKES_SCALE: bool = false;

/// Returns the host's view as an editor takes it, or `None` for null.
pub(super) fn parent_window(parent: *mut c_void) -> Option<ParentWindow> {
    let view = NonNull::new(parent)?;
    Some(ParentWindow::new(RawWindowHandle::AppKit(
        AppKitWindowHandle::new(view),
    )))
}
