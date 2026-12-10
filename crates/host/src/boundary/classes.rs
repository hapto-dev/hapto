//! The Objective-C classes that Hapto makes at run time, for the Audio Units
//! view and for the system's menu. Each class's name holds a token, so two
//! plugins, or two builds of one, loaded in one process never share a class.

use std::ffi::CString;
use std::sync::{Mutex, PoisonError};

use objc2::runtime::{AnyClass, ClassBuilder};

/// A byte whose address differs in each loaded copy of the plugin's binary.
static MODULE: u8 = 0;

/// Returns a token of the loaded binary: the address of [`MODULE`].
pub(crate) fn module_token() -> u64 {
    std::ptr::from_ref(&MODULE).addr() as u64
}

/// Returns the class of `kind` named for `token`, made with `make` the first
/// time it is asked for.
pub(crate) fn class(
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
