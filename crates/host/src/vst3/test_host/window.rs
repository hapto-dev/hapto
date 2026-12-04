//! Windows that a test makes for an editor's view. `HiddenWindow` is never
//! shown, and `ChildWindow` sits inside another window, as a host's does when
//! the view doesn't fill it. Each system's code is in a file of its own:
//! `window/win32.rs`, `window/x11.rs` and, where a window is an AppKit view,
//! `window/appkit.rs`. A system that the test host makes no windows on uses
//! `window/none.rs`.

use std::marker::PhantomData;

use raw_window_handle::{HandleError, HasWindowHandle, WindowHandle};

#[cfg(target_os = "macos")]
mod appkit;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod none;
#[cfg(windows)]
mod win32;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "macos")]
use appkit as system;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use none as system;
#[cfg(windows)]
use win32 as system;
#[cfg(target_os = "linux")]
use x11 as system;

/// A window of the test's own that is never shown: a real editor opens in
/// it with no window on the screen, no focus taken and no input sent.
///
/// It isn't `Send`, so it is destroyed on the thread that made it, when it
/// drops.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../../doc/editor.rs")]
/// # #[cfg(windows)]
/// # {
/// use hapto_host::vst3::{HiddenWindow, TestHost};
///
/// let host = TestHost::<Panel>::new();
/// let view = host.view().expect("the plugin has an editor");
/// let window = HiddenWindow::new().expect("a window");
/// view.attach(&window)?;
/// view.remove()?;
/// # }
/// # Ok::<(), hapto_host::vst3::Refused>(())
/// ```
#[derive(Debug)]
pub struct HiddenWindow {
    window: system::Window,
    thread: PhantomData<*const ()>,
}

impl HiddenWindow {
    /// Makes the window: a top-level one that is never shown, 800 by 600
    /// pixels, or points on macOS. `None` when the system refuses one, on Linux
    /// when there is no X server, on macOS off the main thread, and on a system
    /// that the test host makes no windows on.
    pub fn new() -> Option<Self> {
        let window = system::Window::hidden(800, 600)?;
        Some(HiddenWindow {
            window,
            thread: PhantomData,
        })
    }

    /// Returns how many of the windows directly inside it would show, were
    /// it shown: what an editor left in it that a user would see.
    pub fn shown_children(&self) -> usize {
        self.window.shown_children()
    }
}

impl HasWindowHandle for HiddenWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(self.window.window_handle())
    }
}

/// A window inside one of the caller's, for an editor's view to attach to
/// where a host wants it: below the host's own controls, say, since an
/// editor opens at the top left of the window it is given. Its place and size
/// are in the screen's pixels on Windows and Linux and in points on macOS,
/// from the top left of the parent's client area, and
/// [`units_per_logical_pixel`](Self::units_per_logical_pixel) converts to
/// them.
///
/// It isn't `Send`, so it is destroyed on the thread that made it, when it
/// drops, and with its parent before that. On macOS it outlives its parent,
/// out of any window.
///
/// # Examples
///
/// ```
/// # #[cfg(windows)]
/// # {
/// use hapto_host::vst3::{ChildWindow, HiddenWindow};
///
/// let parent = HiddenWindow::new().expect("a window");
/// // The strip of 40 pixels above it is the host's own.
/// let child = ChildWindow::new(&parent, 0, 40, 400, 300).expect("a child");
/// child.place(0, 40, 500, 360);
/// assert_eq!(parent.shown_children(), 1);
/// # }
/// ```
#[derive(Debug)]
pub struct ChildWindow {
    window: system::Window,
    thread: PhantomData<*const ()>,
}

impl ChildWindow {
    /// Makes the window inside `parent`, shown, at `x`, `y`, `width` by
    /// `height`. `None` when `parent` gives no handle for this system's window
    /// type, when the system refuses a window, on macOS off the main thread,
    /// and on a system that the test host makes no windows on.
    pub fn new(
        parent: &impl HasWindowHandle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Option<ChildWindow> {
        let parent = parent.window_handle().ok()?.as_raw();
        let window = system::Window::child(parent, x, y, width, height)?;
        Some(ChildWindow {
            window,
            thread: PhantomData,
        })
    }

    /// Moves it to `x`, `y` and sizes it `width` by `height`, as its host's
    /// window resizes.
    pub fn place(&self, x: i32, y: i32, width: i32, height: i32) {
        self.window.place(x, y, width, height);
    }

    /// Returns the number of units that [`new`](Self::new) and
    /// [`place`](Self::place) take for one logical pixel in a window at
    /// `scale`. That is `scale` on Windows and Linux, whose windows are in the
    /// screen's pixels, and 1 on macOS, whose views are in points. A VST3
    /// view gives its size in the same units.
    #[must_use]
    pub fn units_per_logical_pixel(scale: f64) -> f64 {
        if system::IN_PIXELS { scale } else { 1.0 }
    }
}

impl HasWindowHandle for ChildWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Ok(self.window.window_handle())
    }
}
