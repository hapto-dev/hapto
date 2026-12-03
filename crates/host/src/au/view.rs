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
//! instance. The view holds the editor's slot. It passes the editor the size
//! that the host gives the view, and closes the editor when it is freed. An
//! instance that the host closes first closes its editors as it releases the
//! engine.

use std::any::TypeId;
use std::ffi::{CStr, CString, c_void};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{
    AnyClass, AnyObject, AnyProtocol, ClassBuilder, NSObject, ProtocolBuilder, Sel,
};
use objc2::{ClassType, MainThreadMarker, msg_send, sel};
use objc2_app_kit::NSView;
use objc2_audio_toolbox::{AudioComponentInstance, AudioUnitCocoaViewInfo, kAudioUnitScope_Global};
use objc2_core_foundation::{CFBundle, CFRetained, CFString};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::data::{AnyBitPattern, unit_property};
use super::instance::Instance;
use crate::boundary::{ParentWindow, guard};
use crate::engine::{EditorSlot, Opened};
use crate::{Plugin, Size};

/// The private property whose value names the instance, for the view
/// factory. Apple leaves the ids from 64000 on to a component's own
/// properties.
pub(super) const OWNER: u32 = 64_000;

/// The name of the view's instance variable, which holds one reference to
/// the editor's slot, or null.
const SLOT: &CStr = c"slot";

/// The name of the protocol that a view factory conforms to.
const PROTOCOL: &CStr = c"AUCocoaUIBase";

/// The reason given for a view that the host asked for while the editor was
/// still in a call.
const BUSY: &str = "the host asked for a view while the editor was still in a call, so it \
                    stays closed until the next view";

/// A byte whose address differs in each loaded copy of the plugin's binary.
static MODULE: u8 = 0;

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

/// Returns `P`'s token: its type and the address of [`MODULE`], which
/// distinguish one plugin from another and one loaded binary from another.
fn token<P: Plugin>() -> u64 {
    let mut hasher = DefaultHasher::new();
    TypeId::of::<P>().hash(&mut hasher);
    std::ptr::from_ref(&MODULE).addr().hash(&mut hasher);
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

    /// Makes a view and opens the plugin's editor in it. Returns `None` off
    /// the main thread, if the plugin makes no editor, or if the editor
    /// fails to open, which counts as a fault.
    fn make_view(&self) -> Option<Retained<NSView>> {
        MainThreadMarker::new()?;
        let _entered = self.enter();
        let engine = self.engine()?;
        engine.guard(None, || {
            let main = engine.main()?;
            let slot = engine.editor(&main)?;
            let view = new_view(Rc::clone(&slot))?;
            let pointer = std::ptr::from_ref::<NSView>(&view).cast_mut().cast();
            let parent = ParentWindow::app_kit(pointer)?;
            match engine.open_editor(&slot, &parent, BUSY) {
                Opened::Yes => Some(view),
                Opened::Already | Opened::Busy | Opened::Failed(_) | Opened::Panicked => None,
            }
        })
    }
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

/// Returns the class of `kind` named for `token`, made with `make` the first
/// time it is asked for.
fn class(
    kind: &str,
    token: u64,
    superclass: &AnyClass,
    make: impl FnOnce(ClassBuilder) -> &'static AnyClass,
) -> Option<&'static AnyClass> {
    static MAKING: Mutex<()> = Mutex::new(());
    let name = CString::new(format!("Hapto{kind}_{token:016x}")).ok()?;
    let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
    AnyClass::get(&name).or_else(|| ClassBuilder::new(&name, superclass).map(make))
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
    let token = std::ptr::from_ref(&MODULE).addr() as u64;
    class("View", token, NSView::class(), |mut builder| {
        builder.add_ivar::<*const c_void>(SLOT);
        // SAFETY: each function has the prototype of the `NSView` method that
        // it overrides.
        unsafe {
            builder.add_method(
                sel!(setFrameSize:),
                set_frame_size as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, NSSize),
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

/// Returns a view of `unit`'s editor, autoreleased, or nil if there is none.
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

/// Makes a view of the editor's size that holds `slot`.
fn new_view(slot: Rc<EditorSlot>) -> Option<Retained<NSView>> {
    let class = view_class()?;
    let ivar = class.instance_variable(SLOT)?;
    let size = slot.size();
    let frame = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(f64::from(size.width), f64::from(size.height)),
    );
    // SAFETY: the class is a subclass of `NSView`.
    let allocated: Allocated<NSView> = unsafe { msg_send![class, alloc] };
    let view = NSView::initWithFrame(allocated, frame);
    // SAFETY: the class's own variable, of the type it was added with, which
    // nothing holds yet.
    unsafe { *ivar.load_ptr::<*const c_void>(&view) = Rc::into_raw(slot).cast() };
    Some(view)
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
