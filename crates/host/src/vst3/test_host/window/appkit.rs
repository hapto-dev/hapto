//! The test host's windows on macOS, which are AppKit views. A hidden
//! window's view is the content view of an `NSWindow` that is never put on
//! the screen. AppKit makes and changes views only on the main thread, so the
//! windows are made only there.
//!
//! AppKit places a view from the bottom left of its parent unless the parent
//! is flipped, so a child's place, which the caller gives from the top left,
//! is converted with the parent's height.
//!
//! The dev host and the page's tests use a child window on macOS. This
//! crate's own tests don't, because libtest runs them off the main thread.

use std::ptr::NonNull;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSBackingStoreType, NSView, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{AppKitWindowHandle, RawWindowHandle, WindowHandle};

/// A view that this type made. Dropping it closes the hidden window whose
/// content it is, or removes it from the view that it was put in.
#[derive(Debug)]
pub(super) enum Window {
    /// A window that is never shown, and its content view.
    Hidden {
        window: Retained<NSWindow>,
        view: Retained<NSView>,
    },
    /// A view inside a caller's view.
    Child(Retained<NSView>),
}

/// An AppKit view's frame is in points, which AppKit draws at the display's
/// own scale.
pub(super) const IN_PIXELS: bool = false;

impl Window {
    /// Makes a window of `width` by `height` points that is never shown, and
    /// keeps its content view. `None` off the main thread.
    pub(super) fn hidden(width: i32, height: i32) -> Option<Window> {
        let main = MainThreadMarker::new()?;
        // SAFETY: by default a window releases itself when it closes, so the
        // `Retained` that owns it would release it a second time.
        // `setReleasedWhenClosed(false)` turns that off before anything can
        // close the window.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                main.alloc(),
                frame(0.0, 0.0, f64::from(width), f64::from(height)),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        let view = window.contentView()?;
        Some(Window::Hidden { window, view })
    }

    /// Makes a shown view inside `parent`, at `x`, `y`, `width` by `height`
    /// points from its top left. `None` for a parent that isn't an AppKit
    /// view, and off the main thread.
    pub(super) fn child(
        parent: RawWindowHandle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Option<Window> {
        let RawWindowHandle::AppKit(parent) = parent else {
            return None;
        };
        let main = MainThreadMarker::new()?;
        // SAFETY: an AppKit handle's pointer is an `NSView`, and the caller
        // borrows `parent` for the whole call, so the view lives through it.
        let parent = unsafe { parent.ns_view.cast::<NSView>().as_ref() };
        let view = NSView::initWithFrame(main.alloc(), NSRect::ZERO);
        parent.addSubview(&view);
        let window = Window::Child(view);
        window.place(x, y, width, height);
        Some(window)
    }

    pub(super) fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        // SAFETY: on the main thread, where the view was made, `superview`
        // returns the view that holds this one, retained, or `None` once it
        // was removed.
        let parent = unsafe { self.view().superview() };
        // A view that its parent no longer holds isn't placed. The other
        // systems also skip a window that its host destroyed.
        let Some(parent) = parent else {
            return;
        };
        let (x, y, width, height) = (
            f64::from(x),
            f64::from(y),
            f64::from(width),
            f64::from(height),
        );
        let y = if parent.isFlipped() {
            y
        } else {
            parent.bounds().size.height - y - height
        };
        self.view().setFrame(frame(x, y, width, height));
    }

    pub(super) fn shown_children(&self) -> usize {
        self.view()
            .subviews()
            .iter()
            .filter(|child| !child.isHidden())
            .count()
    }

    pub(super) fn window_handle(&self) -> WindowHandle<'_> {
        let view = NonNull::from(self.view()).cast();
        let raw = RawWindowHandle::AppKit(AppKitWindowHandle::new(view));
        // SAFETY: `self` holds the view, so it lives while the handle borrows
        // `self`.
        unsafe { WindowHandle::borrow_raw(raw) }
    }

    /// The view that an editor attaches to.
    fn view(&self) -> &NSView {
        match self {
            Window::Hidden { view, .. } | Window::Child(view) => view,
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        match self {
            Window::Hidden { window, .. } => window.close(),
            Window::Child(view) => view.removeFromSuperview(),
        }
    }
}

/// Returns a frame at `x`, `y`, `width` by `height` points.
fn frame(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}
