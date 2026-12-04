//! The host's property listeners and render notifications: when each is
//! called, and how each is added and removed.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_audio_toolbox::{
    AudioComponentInstance, AudioUnitAddPropertyListener, AudioUnitAddRenderNotify,
    AudioUnitPropertyListenerProc, AudioUnitRemovePropertyListenerWithUserData,
    AudioUnitRemoveRenderNotify, AudioUnitRenderActionFlags,
    kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitProperty_OfflineRender,
    kAudioUnitProperty_StreamFormat, kAudioUnitRemovePropertyListenerSelect,
};
use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};

use super::{Effect, Format, GLOBAL, OK, OUTPUT, TestHost, heard_change, listen};
use crate::au::instance::Instance;
use crate::au::selectors::lookup;

/// The flag of a notification before the render.
pub(super) const PRE_RENDER: u32 = AudioUnitRenderActionFlags::UnitRenderAction_PreRender.0;
/// The flag of a notification after the render.
pub(super) const POST_RENDER: u32 = AudioUnitRenderActionFlags::UnitRenderAction_PostRender.0;

/// Removes every listener of property `id` with the procedure `proc_`,
/// whatever its data, through the component's own selector. Apple
/// deprecated the call, and AudioToolbox no longer exports it, but the
/// component offers the selector, as Apple's base classes do.
fn remove_listener(unit: &TestHost<Effect>, id: u32, proc_: AudioUnitPropertyListenerProc) -> i32 {
    type Remove =
        unsafe extern "C-unwind" fn(&Instance<Effect>, u32, AudioUnitPropertyListenerProc) -> i32;
    let selector = i16::try_from(kAudioUnitRemovePropertyListenerSelect).expect("a selector");
    // SAFETY: the component's lookup, as AudioToolbox calls it.
    let method = unsafe { lookup::<Effect>(selector) }.expect("offered");
    // SAFETY: the selector's function has this prototype, and the lookup
    // hands it over as the variadic type, as AudioToolbox expects.
    let remove = unsafe {
        std::mem::transmute::<unsafe extern "C-unwind" fn(NonNull<c_void>, ...) -> i32, Remove>(
            method,
        )
    };
    // SAFETY: the open instance, and a procedure that may be listed.
    unsafe { remove(unit.instance(), id, proc_) }
}

/// Records each render notification's flags in the list that its data
/// names.
pub(super) unsafe extern "C-unwind" fn heard_render(
    data: NonNull<c_void>,
    flags: NonNull<AudioUnitRenderActionFlags>,
    _time: NonNull<AudioTimeStamp>,
    _bus: u32,
    _frames: u32,
    _list: *mut AudioBufferList,
) -> i32 {
    // SAFETY: the test's own list, and the component's flags.
    unsafe {
        data.cast::<RefCell<Vec<u32>>>()
            .as_ref()
            .borrow_mut()
            .push(flags.as_ref().0);
    }
    OK
}

/// Adds [`heard_render`] as a render notification, with `renders` as its
/// list.
pub(super) fn notify_renders(unit: &TestHost<impl crate::Plugin>, renders: &RefCell<Vec<u32>>) {
    let data = NonNull::from(renders).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and a list that outlives it.
    let status = unsafe { AudioUnitAddRenderNotify(unit.unit(), Some(heard_render), data) };
    assert_eq!(status, OK);
}

#[test]
fn listeners_hear_a_set_property_and_notifications_surround_a_render() {
    let changes = RefCell::new(Vec::new());
    let renders = RefCell::new(Vec::new());
    let unit = TestHost::<Effect>::new();
    let frames = kAudioUnitProperty_MaximumFramesPerSlice;
    listen(&unit, frames, &changes);
    notify_renders(&unit, &renders);
    assert_eq!(unit.set_max_frames(512), Ok(()));
    assert_eq!(*changes.borrow(), [(frames, GLOBAL, 0)]);
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert!(unit.render(32, 2).is_ok());
    assert_eq!(
        *renders.borrow(),
        [PRE_RENDER, POST_RENDER],
        "before and after"
    );
    drop(unit);
}

#[test]
fn a_property_listener_hears_a_set_only_when_the_value_changed() {
    let changes = RefCell::new(Vec::new());
    let unit = TestHost::<Effect>::new();
    let format = kAudioUnitProperty_StreamFormat;
    listen(&unit, format, &changes);
    let mono = Format {
        channels: 1,
        rate: 48_000.0,
    }
    .description();
    assert_eq!(unit.set(format, OUTPUT, 0, &mono), Ok(()));
    assert_eq!(unit.set(format, OUTPUT, 0, &mono), Ok(()), "the same again");
    assert_eq!(*changes.borrow(), [(format, OUTPUT, 0)], "once");
    drop(unit);
}

/// A listener that records its call as `first` and then removes
/// [`second`] with the same data.
unsafe extern "C-unwind" fn first(
    data: NonNull<c_void>,
    unit: AudioComponentInstance,
    id: u32,
    _scope: u32,
    _element: u32,
) {
    // SAFETY: the test's own list, which outlives the instance.
    let calls = unsafe { data.cast::<RefCell<Vec<&str>>>().as_ref() };
    calls.borrow_mut().push("first");
    // SAFETY: the open instance whose notification this is.
    let status = unsafe {
        AudioUnitRemovePropertyListenerWithUserData(unit, id, Some(second), data.as_ptr())
    };
    if status == OK {
        calls.borrow_mut().push("removed second");
    }
}

/// A listener that records its call as `second`.
unsafe extern "C-unwind" fn second(
    data: NonNull<c_void>,
    _unit: AudioComponentInstance,
    _id: u32,
    _scope: u32,
    _element: u32,
) {
    // SAFETY: the test's own list, which outlives the instance.
    unsafe { data.cast::<RefCell<Vec<&str>>>().as_ref() }
        .borrow_mut()
        .push("second");
}

#[test]
fn a_listener_that_an_earlier_listener_removed_during_the_notification_is_not_called() {
    let calls = RefCell::new(Vec::<&str>::new());
    let unit = TestHost::<Effect>::new();
    let offline = kAudioUnitProperty_OfflineRender;
    let data = NonNull::from(&calls).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and a list that outlives it.
    unsafe {
        assert_eq!(
            AudioUnitAddPropertyListener(unit.unit(), offline, Some(first), data),
            OK
        );
        assert_eq!(
            AudioUnitAddPropertyListener(unit.unit(), offline, Some(second), data),
            OK
        );
    }
    assert_eq!(unit.set(offline, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!(
        calls.take(),
        ["first", "removed second"],
        "a host may free the data of a listener that it removed"
    );
    assert_eq!(unit.set(offline, GLOBAL, 0, &0_u32), Ok(()));
    assert_eq!(
        calls.take(),
        ["first", "removed second"],
        "it stays removed"
    );
    drop(unit);
}

#[test]
fn a_listener_is_removed_with_its_data_or_with_any_data_it_was_added_with() {
    let (a, b) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
    let unit = TestHost::<Effect>::new();
    let offline = kAudioUnitProperty_OfflineRender;
    listen(&unit, offline, &a);
    listen(&unit, offline, &b);
    let heard = [(offline, GLOBAL, 0)];
    assert_eq!(unit.set(offline, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!((a.take(), b.take()), (heard.to_vec(), heard.to_vec()));

    let data = NonNull::from(&a).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and a listener that it has.
    let status = unsafe {
        AudioUnitRemovePropertyListenerWithUserData(unit.unit(), offline, Some(heard_change), data)
    };
    assert_eq!(status, OK);
    assert_eq!(unit.set(offline, GLOBAL, 0, &0_u32), Ok(()));
    assert_eq!((a.take(), b.take()), (vec![], heard.to_vec()), "a's alone");

    assert_eq!(remove_listener(&unit, offline, Some(heard_change)), OK);
    assert_eq!(unit.set(offline, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!((a.take(), b.take()), (vec![], vec![]), "every one");
    drop(unit);
}

#[test]
fn a_render_notification_is_added_once_for_its_data_and_removed_with_it() {
    let (a, b) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    notify_renders(&unit, &a);
    notify_renders(&unit, &a);
    notify_renders(&unit, &b);
    assert!(unit.render(32, 2).is_ok());
    let both = vec![PRE_RENDER, POST_RENDER];
    assert_eq!(
        (a.take(), b.take()),
        (both.clone(), both.clone()),
        "once for each pair"
    );

    let data = NonNull::from(&a).cast::<c_void>().as_ptr();
    // SAFETY: an open instance, and a notification that it has.
    let status = unsafe { AudioUnitRemoveRenderNotify(unit.unit(), Some(heard_render), data) };
    assert_eq!(status, OK);
    assert!(unit.render(32, 2).is_ok());
    assert_eq!((a.take(), b.take()), (vec![], both), "a's alone is gone");
    drop(unit);
}
