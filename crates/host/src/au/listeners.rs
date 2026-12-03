//! The property listeners that the host adds, and the calls that notify
//! them that a property changed.
//!
//! A listener is called on the thread that made the change, and never while
//! the instance holds a lock, because a listener may read the property back.

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard, PoisonError};

use objc2_audio_toolbox::AudioComponentInstance;

use super::host::Unit;

/// A host's property listener, as `AUComponent.h` declares it, with a data
/// pointer that the host may pass as null.
pub(super) type ListenerProc =
    unsafe extern "C-unwind" fn(*mut c_void, AudioComponentInstance, u32, u32, u32);

/// One listener, as the host added it.
#[derive(Clone, Copy)]
struct Listener {
    property: u32,
    proc_: ListenerProc,
    user_data: *mut c_void,
}

// SAFETY: the host's procedure and its data are the host's to call from any
// thread, as AudioToolbox lets a change come on any thread.
unsafe impl Send for Listener {}

impl Listener {
    /// Whether this listens to `property` with this procedure, and, when
    /// `user_data` is given, with that data too.
    fn matches(&self, property: u32, proc_: ListenerProc, user_data: Option<*mut c_void>) -> bool {
        self.property == property
            && std::ptr::fn_addr_eq(self.proc_, proc_)
            && user_data.is_none_or(|data| self.user_data == data)
    }
}

/// The listeners of one instance.
#[derive(Default)]
pub(crate) struct Listeners(Mutex<Vec<Listener>>);

impl Listeners {
    /// Adds a listener of `property`. The same one may be added twice, and
    /// is then called twice, as Apple's base classes do.
    pub(super) fn add(&self, property: u32, proc_: ListenerProc, user_data: *mut c_void) {
        self.list().push(Listener {
            property,
            proc_,
            user_data,
        });
    }

    /// Removes the listeners of `property` with this procedure, and, when
    /// `user_data` is given, with that data too.
    pub(super) fn remove(
        &self,
        property: u32,
        proc_: ListenerProc,
        user_data: Option<*mut c_void>,
    ) {
        self.list()
            .retain(|listener| !listener.matches(property, proc_, user_data));
    }

    /// Notifies each listener of `property` that it changed in `scope` and
    /// `element`. Not on the render thread, and not while holding a lock that
    /// a listener's read of the property would take.
    pub(super) fn notify(&self, unit: Unit, property: u32, scope: u32, element: u32) {
        // Copied out first, so a listener may add or remove listeners. Each
        // is called only while it is still listed, so the host may free the
        // data of one that an earlier listener removed.
        let listeners: Vec<Listener> = self
            .list()
            .iter()
            .filter(|listener| listener.property == property)
            .copied()
            .collect();
        for listener in listeners {
            let listed = self
                .list()
                .iter()
                .any(|listed| listed.matches(property, listener.proc_, Some(listener.user_data)));
            if listed {
                // SAFETY: the host's own procedure and data, still listed, for
                // the open instance, as AudioToolbox calls a listener.
                unsafe {
                    (listener.proc_)(listener.user_data, unit.get(), property, scope, element);
                };
            }
        }
    }

    fn list(&self) -> MutexGuard<'_, Vec<Listener>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
