//! The editor's view as a host finds it: the `CocoaUI` property, and the
//! view factory that it names. The view itself needs the main thread, so its
//! tests are in `tests/au_view.rs`.

use std::ffi::CString;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel};
use objc2_audio_toolbox::{kAudioUnitErr_InvalidProperty, kAudioUnitProperty_CocoaUI};
use objc2_core_foundation::CFString;
use objc2_foundation::NSString;

use super::{Effect, GLOBAL, Refused, Synth, TestHost, seen};
use crate::au::view::instance_of;

/// Returns the class that the view factory's name names.
fn class_named(name: &CFString) -> &'static AnyClass {
    let name = CString::new(name.to_string()).expect("no NUL");
    AnyClass::get(&name).expect("registered")
}

#[test]
fn only_a_plugin_with_an_editor_offers_a_view() {
    let effect = TestHost::<Effect>::new();
    let synth = TestHost::<Synth>::new();
    assert_eq!(
        synth.info(kAudioUnitProperty_CocoaUI, GLOBAL, 0),
        Err(Refused(kAudioUnitErr_InvalidProperty))
    );
    let (_bundle, name) = effect.handle().cocoa_view().expect("a view");
    assert!(name.to_string().starts_with("HaptoViewFactory_"), "{name}");
    let class = class_named(&name);
    assert!(
        class
            .instance_method(sel!(uiViewForAudioUnit:withSize:))
            .is_some()
    );
    // SAFETY: the effect's unit is open.
    let other = unsafe { instance_of::<Synth>(effect.unit()) };
    assert!(other.is_none(), "another plugin's");
}

#[test]
fn the_view_factory_describes_itself_with_the_plugin_s_name() {
    let unit = TestHost::<Effect>::new();
    let (_bundle, name) = unit.handle().cocoa_view().expect("a view");
    let class = class_named(&name);
    autoreleasepool(|_| {
        // SAFETY: `new` on a subclass of `NSObject`.
        let factory: Retained<AnyObject> = unsafe { msg_send![class, new] };
        // SAFETY: the factory's own methods, which take no argument.
        let (description, version): (Retained<NSString>, u32) = unsafe {
            (
                msg_send![&*factory, description],
                msg_send![&*factory, interfaceVersion],
            )
        };
        assert_eq!(description.to_string(), "Effect");
        assert_eq!(version, 0, "the protocol's only version");
    });
}

#[test]
fn a_host_on_another_thread_finds_the_same_view_with_no_fault_and_no_new_editor() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(seen(|seen| seen.editors_made), 1, "made once, at Open");
    let cocoa = kAudioUnitProperty_CocoaUI;
    let handle = unit.handle();
    let read = move || {
        let info = handle.info(cocoa, GLOBAL, 0);
        let (bundle, name) = handle.cocoa_view().expect("a view");
        (info, format!("{bundle:?}"), name.to_string())
    };
    let elsewhere = std::thread::scope(|scope| scope.spawn(read).join()).expect("the other thread");
    assert_eq!(elsewhere, read(), "the same as on the opening thread");
    assert_eq!(elsewhere.0, Ok((16, false)));
    assert_eq!(unit.faults(), 0);
    assert_eq!(seen(|seen| seen.editors_made), 1, "no editor made since");
}
