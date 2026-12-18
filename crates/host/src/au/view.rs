//! The editor's view: the Cocoa view that a host requests from the
//! component.
//!
//! A host reads the `CocoaUI` property for a bundle and a class name, loads
//! the class from the bundle, and calls an instance of it to make a view of
//! the component. Both classes are made at run time: a view factory for each
//! plugin, and one view class. The factory's name holds a token of its plugin
//! and of the loaded binary, and the view class's name a token of the binary,
//! so two plugins, or two builds of one, never share a class. The runtime
//! puts a class made at run time in the main bundle, so the property names
//! that bundle, as JUCE's wrapper does.
//!
//! The factory reaches the instance through a private property, whose value
//! carries the plugin's token too, so a factory never reads another plugin's
//! instance. The view holds the editor's slot and the instance's engine. A
//! host puts the view in a window only after the factory returns it, and an
//! editor such as the page's WebView opens only in a view that is in a
//! window, so the editor opens when the view first moves into one. macOS's
//! hosting service, which runs a component out of process for a host such as
//! Logic Pro, does the same. A view that leaves its window keeps its editor
//! until it is freed, and a view that moves into a window again tells the
//! editor its size again. The view passes the editor the size that the host
//! gives it, and closes the editor when it is freed.
//!
//! The editor opens in a child view that fills the view, not in the view
//! itself, because the page's WebView keeps a strong reference to the view
//! that it opens in. A reference to the view itself would keep the view alive
//! after the host lets it go, so the view would never close its editor.
//!
//! AudioToolbox frees an instance at `Close` even while the host still holds
//! its view. The engine's release closes each editor and marks its slot as
//! released before the engine can be freed. A release that leaks the engine
//! marks no slot, but the engine stays allocated and records that it was
//! released. So a view checks its slot and then the engine before it opens
//! the editor. It holds no reference to the engine while the editor opens,
//! because a host may close the instance from inside the open.

use std::any::TypeId;
use std::ffi::{CStr, c_void};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, NSObject, ProtocolBuilder, Sel};
use objc2::{ClassType, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
use objc2_audio_toolbox::{AudioComponentInstance, AudioUnitCocoaViewInfo, kAudioUnitScope_Global};
use objc2_core_foundation::{CFBundle, CFRetained, CFString};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::data::{AnyBitPattern, unit_property};
use super::host::Host;
use super::instance::Instance;
use crate::boundary::{ParentWindow, class, guard, module_token};
use crate::engine::{EditorSlot, Engine, Opened};
use crate::{Plugin, Size};

/// The private property whose value names the instance, for the view
/// factory. Apple leaves the ids from 64000 on to a component's own
/// properties.
pub(super) const OWNER: u32 = 64_000;

/// The name of the view's instance variable, which holds one reference to
/// the editor's slot, or null.
const SLOT: &CStr = c"slot";

/// The name of the view's instance variable that holds the engine of the
/// instance that made the view.
const ENGINE: &CStr = c"engine";

/// The name of the view's instance variable that holds the [`Opener`] of the
/// view's plugin.
const OPENER: &CStr = c"opener";

/// Opens the editor in a view of the view class with the engine that the view
/// holds. One view class serves every plugin in the binary, so each view
/// holds the function for its own plugin's engine.
type Opener = unsafe fn(*const c_void, *mut AnyObject);

/// The name of the protocol that a view factory conforms to.
const PROTOCOL: &CStr = c"AUCocoaUIBase";

/// The reason given for a view that the host put in a window while the editor
/// was still in a call.
const BUSY: &str = "the host put the view in a window while the editor was still in a call, \
                    so it stays closed until the view moves into a window again";

/// The prototype of `NSView`'s `dealloc`, which the view overrides.
type DeallocImp = unsafe extern "C-unwind" fn(*mut AnyObject, Sel);

/// The private property's value: the instance, and the token of the plugin
/// it belongs to.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct Owner {
    instance: *const c_void,
    token: u64,
}

// SAFETY: a raw pointer and a number, which have no invalid bit pattern.
unsafe impl AnyBitPattern for Owner {}

/// Returns `P`'s token: its type and the loaded binary's token, which
/// distinguish one plugin from another and one loaded binary from another.
fn token<P: Plugin>() -> u64 {
    let mut hasher = DefaultHasher::new();
    TypeId::of::<P>().hash(&mut hasher);
    module_token().hash(&mut hasher);
    hasher.finish()
}

impl<P: Plugin> Instance<P> {
    /// Returns the value of the private property that names this instance.
    pub(super) fn owner(&self) -> Owner {
        Owner {
            instance: std::ptr::from_ref(self).cast(),
            token: token::<P>(),
        }
    }

    /// Makes a view of the plugin's editor, which opens when the host puts
    /// the view in a window. Returns `None` off the main thread, or if the
    /// plugin makes no editor.
    fn make_view(&self) -> Option<Retained<NSView>> {
        MainThreadMarker::new()?;
        let _entered = self.enter();
        let engine = self.engine()?;
        engine.guard(None, || {
            let main = engine.main()?;
            let slot = engine.editor(&main)?;
            new_view(slot, std::ptr::from_ref(engine).cast(), open_in::<P>)
        })
    }
}

/// Opens the editor in `view`, which the host has put in a window, or tells
/// an open editor its size again, unless the engine has released the view's
/// slot or itself. An editor that fails to open counts as a fault, and the
/// view stays empty.
///
/// # Safety
///
/// `view` is a live view of the view class, which the caller keeps alive
/// through the call on the main thread, and `engine` is the engine of the
/// instance of `P` that made it.
unsafe fn open_in<P: Plugin>(engine: *const c_void, view: *mut AnyObject) {
    // SAFETY: the caller's.
    let view = unsafe { &*view };
    let Some(slot) = slot_of(view) else {
        return;
    };
    let engine = engine.cast::<Engine<P, Host>>();
    // SAFETY: a slot that isn't released means that the engine is still
    // allocated, because a release that frees the engine marks the slot
    // first. The borrow ends before the editor opens.
    if slot.is_released() || unsafe { &*engine }.is_released() {
        return;
    }
    let Some(parent) = page_parent(view) else {
        return;
    };
    let opened = guard(Opened::Panicked, || slot.open(&parent));
    if matches!(opened, Opened::Already) {
        slot.place_again();
        return;
    }
    // A host that closed the instance from inside the open released the slot,
    // and may have freed the engine.
    if slot.is_released() {
        return;
    }
    // SAFETY: as above, the slot still isn't released.
    let engine = unsafe { &*engine };
    engine.guard((), || engine.opened_editor(&opened, BUSY));
}

/// Returns the parent that the editor opens in: the child view that fills
/// `view`, which [`new_view`] made.
fn page_parent(view: &AnyObject) -> Option<ParentWindow> {
    // SAFETY: `subviews` on a view, on the main thread, which returns its
    // subviews as an array that the caller holds.
    let subviews: Retained<AnyObject> = unsafe { msg_send![view, subviews] };
    // SAFETY: `firstObject` on that array, which returns its first view or
    // nil. The view holds its subviews, so the page lives through the open,
    // and `ParentWindow` retains it besides.
    let page: *mut AnyObject = unsafe { msg_send![&*subviews, firstObject] };
    ParentWindow::app_kit(page.cast())
}

/// Returns the `CocoaUI` property's value: the main bundle's location and the
/// name of `P`'s view factory, which the host releases.
pub(super) fn cocoa_view_info<P: Plugin>() -> Option<AudioUnitCocoaViewInfo> {
    let class = factory_class::<P>()?;
    let name = CFString::from_str(class.name().to_str().ok()?);
    let bundle = CFBundle::main_bundle()?.bundle_url()?;
    Some(AudioUnitCocoaViewInfo {
        mCocoaAUViewBundleLocation: CFRetained::into_raw(bundle),
        mCocoaAUViewClass: [CFRetained::into_raw(name)],
    })
}

/// Returns the protocol that a view factory conforms to. A host that checks
/// it has registered it already. If no loaded image has, it is registered
/// here, so a host that loads later finds the class conforming.
fn protocol() -> Option<&'static AnyProtocol> {
    AnyProtocol::get(PROTOCOL).or_else(|| {
        let mut builder = ProtocolBuilder::new(PROTOCOL)?;
        builder.add_method_description::<(), u32>(sel!(interfaceVersion), true);
        builder.add_method_description::<(AudioComponentInstance, NSSize), *mut AnyObject>(
            sel!(uiViewForAudioUnit:withSize:),
            true,
        );
        Some(builder.register())
    })
}

/// Returns `P`'s view factory class.
fn factory_class<P: Plugin>() -> Option<&'static AnyClass> {
    class(
        "ViewFactory",
        token::<P>(),
        NSObject::class(),
        |mut builder| {
            if let Some(protocol) = protocol() {
                builder.add_protocol(protocol);
            }
            // SAFETY: each function has the prototype that the protocol
            // declares for its selector.
            unsafe {
                builder.add_method(
                    sel!(interfaceVersion),
                    interface_version as extern "C-unwind" fn(*mut AnyObject, Sel) -> u32,
                );
                builder.add_method(
                    sel!(description),
                    description::<P> as extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut NSString,
                );
                builder.add_method(
                    sel!(uiViewForAudioUnit:withSize:),
                    ui_view::<P>
                        as unsafe extern "C-unwind" fn(
                            *mut AnyObject,
                            Sel,
                            AudioComponentInstance,
                            NSSize,
                        ) -> *mut AnyObject,
                );
            }
            builder.register()
        },
    )
}

/// Returns the view class.
fn view_class() -> Option<&'static AnyClass> {
    class("View", module_token(), NSView::class(), |mut builder| {
        builder.add_ivar::<*const c_void>(SLOT);
        builder.add_ivar::<*const c_void>(ENGINE);
        builder.add_ivar::<*const c_void>(OPENER);
        // SAFETY: each function has the prototype of the `NSView` method that
        // it overrides.
        unsafe {
            builder.add_method(
                sel!(setFrameSize:),
                set_frame_size as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, NSSize),
            );
            builder.add_method(
                sel!(viewDidMoveToWindow),
                did_move_to_window as unsafe extern "C-unwind" fn(*mut AnyObject, Sel),
            );
            builder.add_method(sel!(dealloc), dealloc as DeallocImp);
        }
        builder.register()
    })
}

/// Returns the version of the factory's protocol: 0, the only one.
extern "C-unwind" fn interface_version(_this: *mut AnyObject, _cmd: Sel) -> u32 {
    0
}

/// Returns the plugin's name, autoreleased, which a host shows for the view.
extern "C-unwind" fn description<P: Plugin>(_this: *mut AnyObject, _cmd: Sel) -> *mut NSString {
    guard(std::ptr::null_mut(), || {
        Retained::autorelease_return(NSString::from_str(P::INFO.name))
    })
}

/// Returns a view for `unit`'s editor, autoreleased, or nil if the plugin
/// makes none. The editor opens once the host puts the view in a window.
///
/// # Safety
///
/// The protocol's contract: `unit` is a component instance that the host
/// holds open through the call.
unsafe extern "C-unwind" fn ui_view<P: Plugin>(
    _this: *mut AnyObject,
    _cmd: Sel,
    unit: AudioComponentInstance,
    _size: NSSize,
) -> *mut AnyObject {
    guard(std::ptr::null_mut(), || {
        // SAFETY: the caller's.
        let Some(instance) = (unsafe { instance_of::<P>(unit) }) else {
            return std::ptr::null_mut();
        };
        instance.make_view().map_or(std::ptr::null_mut(), |view| {
            Retained::autorelease_return(view).cast()
        })
    })
}

/// Returns the instance of `P` behind `unit`, or `None` if it isn't one.
///
/// # Safety
///
/// `unit` is a component instance that stays open while the borrow lasts.
pub(super) unsafe fn instance_of<'a, P: Plugin>(
    unit: AudioComponentInstance,
) -> Option<&'a Instance<P>> {
    // SAFETY: the caller's.
    let owner: Owner = unsafe { unit_property(unit, OWNER, kAudioUnitScope_Global, 0) }.ok()?;
    let ours = owner.token == token::<P>() && !owner.instance.is_null();
    // SAFETY: `P`'s own component named the instance, which stays open while
    // `unit` does.
    ours.then(|| unsafe { &*owner.instance.cast::<Instance<P>>() })
}

/// Makes a view of the editor's size that holds `slot`, and `engine` and
/// `opener` to open the editor with once the view is in a window. Its one
/// child view, which fills it, is where the editor opens.
fn new_view(
    slot: Rc<EditorSlot>,
    engine: *const c_void,
    opener: Opener,
) -> Option<Retained<NSView>> {
    let main = MainThreadMarker::new()?;
    let class = view_class()?;
    let ivar = class.instance_variable(SLOT)?;
    let engine_ivar = class.instance_variable(ENGINE)?;
    let opener_ivar = class.instance_variable(OPENER)?;
    let size = slot.size();
    let frame = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(f64::from(size.width), f64::from(size.height)),
    );
    // SAFETY: the class is a subclass of `NSView`.
    let allocated: Allocated<NSView> = unsafe { msg_send![class, alloc] };
    let view = NSView::initWithFrame(allocated, frame);
    let page = NSView::initWithFrame(main.alloc(), frame);
    page.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    view.addSubview(&page);
    // SAFETY: the class's own variable, of the type it was added with, which
    // nothing holds yet.
    unsafe { *ivar.load_ptr::<*const c_void>(&view) = Rc::into_raw(slot).cast() };
    // SAFETY: the class's own variables, of the type they were added with.
    // A function pointer fits in a data pointer on every Apple platform.
    unsafe {
        *engine_ivar.load_ptr::<*const c_void>(&view) = engine;
        *opener_ivar.load_ptr::<*const c_void>(&view) = opener as *const c_void;
    }
    Some(view)
}

/// Opens the editor when the host puts the view in a window, and tells an
/// open editor its size again, because the editor may have skipped a size
/// that came while the view was in no window. A view that leaves its window
/// keeps its editor until the view is freed.
///
/// # Safety
///
/// AppKit's contract: `this` is a live view of this class.
unsafe extern "C-unwind" fn did_move_to_window(this: *mut AnyObject, _cmd: Sel) {
    // SAFETY: the caller's.
    let view = unsafe { &*this };
    // SAFETY: `NSView`'s own method, on a view.
    let () = unsafe { msg_send![super(view, NSView::class()), viewDidMoveToWindow] };
    guard((), || {
        if MainThreadMarker::new().is_none() {
            return;
        }
        // SAFETY: `window` on a view.
        let window: *mut AnyObject = unsafe { msg_send![view, window] };
        if window.is_null() {
            return;
        }
        // The slot that the view holds must outlive the open, even when the
        // host lets the view go from inside it.
        // SAFETY: a live view, which this holds until the call returns.
        let _alive = unsafe { Retained::retain(this) };
        let class = view.class();
        let (Some(engine_ivar), Some(opener_ivar)) = (
            class.instance_variable(ENGINE),
            class.instance_variable(OPENER),
        ) else {
            return;
        };
        // SAFETY: the class's own variables, which `new_view` set.
        let (engine, opener) = unsafe {
            (
                *engine_ivar.load::<*const c_void>(view),
                *opener_ivar.load::<*const c_void>(view),
            )
        };
        if engine.is_null() || opener.is_null() {
            return;
        }
        // SAFETY: `new_view` stored an `Opener` in the variable.
        let opener = unsafe { std::mem::transmute::<*const c_void, Opener>(opener) };
        // SAFETY: the view that AppKit calls on the main thread, and the
        // engine that `new_view` stored beside its plugin's opener.
        unsafe { opener(engine, this) };
    });
}

/// Returns the slot that `view` holds, if it holds one.
fn slot_of(view: &AnyObject) -> Option<&EditorSlot> {
    let ivar = view.class().instance_variable(SLOT)?;
    // SAFETY: the view class's own variable, which holds null or one
    // reference to a slot, alive while the view holds it.
    unsafe {
        ivar.load::<*const c_void>(view)
            .cast::<EditorSlot>()
            .as_ref()
    }
}

/// Passes the editor the size that the host gives the view, in points, which
/// AppKit scales itself.
///
/// # Safety
///
/// AppKit's contract: `this` is a live view of this class.
unsafe extern "C-unwind" fn set_frame_size(this: *mut AnyObject, _cmd: Sel, size: NSSize) {
    // SAFETY: the caller's.
    let view = unsafe { &*this };
    // SAFETY: `NSView`'s own method, on a view.
    let () = unsafe { msg_send![super(view, NSView::class()), setFrameSize: size] };
    guard((), || {
        if let Some(slot) = slot_of(view) {
            slot.set_size(Size {
                width: points(size.width),
                height: points(size.height),
            });
        }
    });
}

/// Returns a length in whole points.
fn points(length: f64) -> u32 {
    length.round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// Closes the editor and lets its slot go, then frees the view.
///
/// The slot belongs to the main thread, which ticks its editor. A view freed
/// on another thread leaves the slot alone, and it leaks.
///
/// # Safety
///
/// AppKit's contract: `this` is the view being freed, which lives until
/// `NSView`'s own `dealloc` runs.
unsafe extern "C-unwind" fn dealloc(this: *mut AnyObject, _cmd: Sel) {
    // SAFETY: the caller's.
    let view = unsafe { &*this };
    if let Some(ivar) = view.class().instance_variable(SLOT) {
        // SAFETY: as in `slot_of`. The reference is taken out once.
        let slot = unsafe {
            ivar.load_ptr::<*const c_void>(view)
                .replace(std::ptr::null())
        };
        if !slot.is_null() && MainThreadMarker::new().is_some() {
            // SAFETY: the reference that `new_view` put in the variable.
            let slot = unsafe { Rc::from_raw(slot.cast::<EditorSlot>()) };
            // The editor may drop with the slot, so both are guarded.
            guard((), move || {
                slot.close();
                drop(slot);
            });
        }
    }
    // SAFETY: `NSView`'s own `dealloc`, once, last.
    let () = unsafe { msg_send![super(this, NSView::class()), dealloc] };
}
