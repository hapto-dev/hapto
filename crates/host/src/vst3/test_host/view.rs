//! The host's side of an editor's view: asking for one, attaching it to a
//! window, sizing and scaling it, and a frame that records what the plugin
//! asks of it.

use std::cell::RefCell;
use std::ffi::{CStr, c_void};

use ::vst3::Steinberg::Linux::{
    FileDescriptor, IEventHandler, IRunLoop, IRunLoopTrait, ITimerHandler, TimerInterval,
};
use ::vst3::Steinberg::Vst::IEditControllerTrait;
use ::vst3::Steinberg::{
    FIDString, IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewContentScaleSupport,
    IPlugViewContentScaleSupportTrait, IPlugViewTrait, ViewRect, kInvalidArgument,
    kPlatformTypeHWND, kPlatformTypeNSView, kPlatformTypeX11EmbedWindowID, kResultOk, kResultTrue,
    tresult,
};
use ::vst3::{Class, ComPtr, ComRef, ComWrapper};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{Refused, RunLoopIn, TestHost, TestRunLoop};
use crate::Plugin;

impl<P: Plugin> TestHost<P> {
    /// Asks the plugin for its editor's view, as a host does when the user
    /// opens the editor, and gives it a frame: `None` for a plugin with no
    /// editor, and on a system where the exporter offers no view.
    ///
    /// The view keeps the instance alive, so it may outlive this host.
    pub fn view(&self) -> Option<TestView> {
        let in_frame = (self.run_loop_in == RunLoopIn::Frames).then(|| self.run_loop.clone());
        self.view_with(in_frame)
    }

    /// Asks for a view as [`view`](Self::view) does, with a frame that offers
    /// `run_loop`, for the exporter's own tests.
    #[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
    pub(crate) fn view_with_run_loop(
        &self,
        run_loop: &ComWrapper<TestRunLoop>,
    ) -> Option<TestView> {
        self.view_with(Some(run_loop.clone()))
    }

    /// Asks for a view, and gives it a frame that offers `run_loop`, if any.
    fn view_with(&self, run_loop: Option<ComWrapper<TestRunLoop>>) -> Option<TestView> {
        // SAFETY: the component is alive while this host holds its
        // interfaces; the name is a terminated string valid for the call,
        // and the view comes with the one reference the result holds.
        let view = unsafe { ComPtr::from_raw(self.controller.createView(c"editor".as_ptr())) }?;
        let frame = ComWrapper::new(Frame::default());
        let view = TestView {
            scale: view.cast::<IPlugViewContentScaleSupport>(),
            view,
            frame,
        };
        (view.set_frame(run_loop) == kResultOk).then_some(view)
    }
}

/// An editor's view, as a host holds one: made by [`TestHost::view`], with a
/// frame that records the sizes the plugin asks for and, as a host does,
/// passes each back to the view's `onSize`.
///
/// A view's sizes are in a [`ChildWindow`](super::ChildWindow)'s units. On
/// Windows and Linux those are the screen's pixels, an editor's logical size
/// times the scale the host gave, and on macOS, where a view refuses a scale,
/// they are points.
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
/// assert_eq!(view.size(), Some((320, 200)));
///
/// // A screen at 150 %: the view asks the host for its size there.
/// view.set_scale(1.5)?;
/// let window = HiddenWindow::new().expect("a window");
/// view.attach(&window)?;
/// view.set_scale(2.0)?;
/// assert_eq!(view.resizes(), [(640, 400)]);
/// assert_eq!(view.size(), Some((640, 400)));
/// view.remove()?;
/// # }
/// # Ok::<(), hapto_host::vst3::Refused>(())
/// ```
pub struct TestView {
    view: ComPtr<IPlugView>,
    scale: Option<ComPtr<IPlugViewContentScaleSupport>>,
    frame: ComWrapper<Frame>,
}

impl TestView {
    /// Returns whether the view attaches to the platform's window type
    /// `platform`, such as `c"HWND"`.
    pub fn supports(&self, platform: &CStr) -> bool {
        // SAFETY: the view is alive while this holds it; the name is a
        // terminated string valid for the call.
        unsafe { self.view.isPlatformTypeSupported(platform.as_ptr()) == kResultTrue }
    }

    /// Attaches the view to `window`, as a host attaches it to the window that
    /// it made for the editor: the editor opens in it. The caller keeps the
    /// window until it [removes](Self::remove) the view.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer: the editor did not open; `kInvalidArgument`
    /// for a window that gives no handle, or one of a kind that VST3 names no
    /// platform type for.
    pub fn attach(&self, window: &impl HasWindowHandle) -> Result<(), Refused> {
        let handle = window.window_handle().map(|handle| handle.as_raw());
        match handle.ok().and_then(platform_type) {
            Some((platform, parent)) => self.attached(platform, parent),
            None => Err(Refused(kInvalidArgument)),
        }
    }

    /// Attaches the view to [`stub_window`]`(window)`, for stub editors that
    /// never touch their window.
    ///
    /// # Errors
    ///
    /// As [`attach`](Self::attach).
    #[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
    pub(crate) fn attach_raw(&self, window: isize) -> Result<(), Refused> {
        self.attached(PLATFORM, stub_window(window).addr().cast_signed())
    }

    /// Calls the view's `attached` with `platform` and `window`.
    fn attached(&self, platform: FIDString, window: isize) -> Result<(), Refused> {
        // SAFETY: the view is alive while this holds it, and `platform` is one
        // of the SDK's static strings. `window` is a window that the caller
        // keeps until it removes the view, or a number that only a stub editor
        // gets, and a stub never uses it.
        Refused::check(unsafe { self.view.attached(window as *mut c_void, platform) })
    }

    /// Removes the view from its window, as a host does before closing it.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer.
    pub fn remove(&self) -> Result<(), Refused> {
        // SAFETY: the view is alive while this holds it.
        Refused::check(unsafe { self.view.removed() })
    }

    /// Returns the view's width and height as `getSize` answers them.
    pub fn size(&self) -> Option<(i32, i32)> {
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: the view is alive while this holds it; `rect` is valid
        // for writing during the call.
        let answer = unsafe { self.view.getSize(&mut rect) };
        (answer == kResultOk).then(|| (rect.right - rect.left, rect.bottom - rect.top))
    }

    /// Resizes the view as a host does when the user drags its window's
    /// edge: `checkSizeConstraint`, then `onSize`.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer of the first call that refused.
    pub fn resize(&self, width: i32, height: i32) -> Result<(), Refused> {
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // SAFETY: the view is alive while this holds it; `rect` is valid
        // for the calls.
        unsafe {
            if self.view.checkSizeConstraint(&mut rect) != kResultTrue {
                return Err(Refused(kInvalidArgument));
            }
            Refused::check(self.view.onSize(&mut rect))
        }
    }

    /// Returns whether the view says its window may be resized.
    pub fn can_resize(&self) -> bool {
        // SAFETY: the view is alive while this holds it.
        unsafe { self.view.canResize() == kResultTrue }
    }

    /// Gives the view the screen's scale, as a host does when the window
    /// opens or moves to another screen.
    ///
    /// # Errors
    ///
    /// The [`Refused`] answer, or `kInvalidArgument` for a view with no
    /// content scale support.
    pub fn set_scale(&self, scale: f32) -> Result<(), Refused> {
        let Some(support) = &self.scale else {
            return Err(Refused(kInvalidArgument));
        };
        // SAFETY: the view is alive while this holds it.
        Refused::check(unsafe { support.setContentScaleFactor(scale) })
    }

    /// Returns the sizes the view asked its frame for since the last call,
    /// each its width and height.
    pub fn resizes(&self) -> Vec<(i32, i32)> {
        std::mem::take(&mut *self.frame.resizes.borrow_mut())
    }

    /// The view's interface, for the exporter's own tests.
    #[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
    pub(crate) fn interface(&self) -> &ComPtr<IPlugView> {
        &self.view
    }

    /// Gives the view a new frame, which offers `run_loop`, as a host may set
    /// a view's frame again, for the exporter's own tests.
    #[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
    pub(crate) fn set_frame_again(&self, run_loop: &ComWrapper<TestRunLoop>) -> tresult {
        self.set_frame(Some(run_loop.clone()))
    }

    /// Calls the view's `setFrame` with a frame around this one's record that
    /// offers `run_loop`, if any, and returns the answer.
    fn set_frame(&self, run_loop: Option<ComWrapper<TestRunLoop>>) -> tresult {
        let given = match run_loop {
            Some(run_loop) => ComWrapper::new(RunLoopFrame {
                frame: self.frame.clone(),
                run_loop,
            })
            .to_com_ptr::<IPlugFrame>(),
            None => self.frame.to_com_ptr::<IPlugFrame>(),
        };
        let Some(given) = given else {
            return kInvalidArgument;
        };
        // SAFETY: the view is alive while this holds it; `given` is a live
        // frame, and the view keeps its own reference to it.
        unsafe { self.view.setFrame(given.as_ptr()) }
    }
}

/// The platform type of this system's windows, as a host names it.
#[cfg(all(test, windows))]
const PLATFORM: FIDString = kPlatformTypeHWND;
/// The platform type of this system's windows, as a host names it.
#[cfg(all(test, target_os = "linux"))]
const PLATFORM: FIDString = kPlatformTypeX11EmbedWindowID;
/// The platform type of this system's windows, as a host names it.
#[cfg(all(test, target_os = "macos"))]
const PLATFORM: FIDString = kPlatformTypeNSView;

/// Returns a window for a stub editor that never touches it, for the
/// exporter's own tests: the number `id` on Windows and Linux, and null for 0.
/// On macOS the view retains the host's view, so there an Objective-C object
/// of this thread's own stands in for any `id` but 0.
#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) fn stub_window(id: isize) -> *mut c_void {
    #[cfg(target_os = "macos")]
    if id != 0 {
        use objc2::rc::Retained;
        use objc2::runtime::NSObject;

        thread_local! {
            static STAND_IN: Retained<NSObject> = NSObject::new();
        }
        return STAND_IN.with(|object| Retained::as_ptr(object).cast_mut().cast());
    }
    std::ptr::without_provenance_mut(id.cast_unsigned())
}

/// Returns the platform type that VST3 names for `handle`'s kind of window,
/// with the window as a view's `attached` takes it, or `None` for a kind that
/// VST3 names no type for.
fn platform_type(handle: RawWindowHandle) -> Option<(FIDString, isize)> {
    match handle {
        RawWindowHandle::Win32(handle) => Some((kPlatformTypeHWND, handle.hwnd.get())),
        RawWindowHandle::Xlib(handle) => Some((
            kPlatformTypeX11EmbedWindowID,
            isize::try_from(handle.window).ok()?,
        )),
        RawWindowHandle::AppKit(handle) => Some((
            kPlatformTypeNSView,
            handle.ns_view.as_ptr().addr().cast_signed(),
        )),
        _ => None,
    }
}

impl std::fmt::Debug for TestView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestView").finish_non_exhaustive()
    }
}

/// The host's frame around a view: it records each size the view asks for,
/// then gives it to the view's `onSize`, as a host resizes the window.
#[derive(Default)]
struct Frame {
    resizes: RefCell<Vec<(i32, i32)>>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

/// A frame that also passes the host's run loop, as a Linux host's frame
/// may.
struct RunLoopFrame {
    frame: ComWrapper<Frame>,
    run_loop: ComWrapper<TestRunLoop>,
}

impl Class for RunLoopFrame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl IPlugFrameTrait for RunLoopFrame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: the plugin's contract. The call passes the arguments on
        // unchanged, and `Frame` has the same contract.
        unsafe { self.frame.resizeView(view, size) }
    }
}

// SAFETY, for each call: the plugin's contract. Each call passes the
// arguments on unchanged, and `TestRunLoop` has the same contract.
impl IRunLoopTrait for RunLoopFrame {
    unsafe fn registerEventHandler(
        &self,
        handler: *mut IEventHandler,
        fd: FileDescriptor,
    ) -> tresult {
        // SAFETY: as above.
        unsafe { self.run_loop.registerEventHandler(handler, fd) }
    }

    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        // SAFETY: as above.
        unsafe { self.run_loop.unregisterEventHandler(handler) }
    }

    unsafe fn registerTimer(
        &self,
        handler: *mut ITimerHandler,
        milliseconds: TimerInterval,
    ) -> tresult {
        // SAFETY: as above.
        unsafe { self.run_loop.registerTimer(handler, milliseconds) }
    }

    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        // SAFETY: as above.
        unsafe { self.run_loop.unregisterTimer(handler) }
    }
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: the plugin's contract: `size` is valid for the call.
        let Some(rect) = (unsafe { size.as_mut() }) else {
            return kInvalidArgument;
        };
        self.resizes
            .borrow_mut()
            .push((rect.right - rect.left, rect.bottom - rect.top));
        // SAFETY: the plugin's contract: `view` is the view asking, alive
        // for the call.
        match unsafe { ComRef::from_raw(view) } {
            // SAFETY: as above; `rect` is valid for the call.
            Some(view) => unsafe { view.onSize(rect) },
            None => kInvalidArgument,
        }
    }
}
