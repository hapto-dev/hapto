//! A VST3 host's application object for tests, which a plugin asks for the
//! host's name.

use std::ffi::c_void;

use ::vst3::Steinberg::Vst::{IHostApplication, IHostApplicationTrait, String128};
use ::vst3::Steinberg::{FUnknown, TUID, kNotImplemented, kResultOk, tresult};
use ::vst3::{Class, ComPtr, ComWrapper};

use super::copy_utf16;

/// A host that gives `name` as its own.
pub(super) struct TestApplication {
    name: &'static str,
}

impl TestApplication {
    pub(super) fn named(name: &'static str) -> ComPtr<FUnknown> {
        ComWrapper::new(TestApplication { name })
            .to_com_ptr::<FUnknown>()
            .expect("a COM object")
    }
}

impl Class for TestApplication {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for TestApplication {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        // SAFETY: the plugin passes room for one `String128` until this call
        // returns.
        copy_utf16(self.name, unsafe { &mut *name });
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        _class_id: *mut TUID,
        _interface_id: *mut TUID,
        _object: *mut *mut c_void,
    ) -> tresult {
        kNotImplemented
    }
}
