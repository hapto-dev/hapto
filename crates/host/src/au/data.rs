//! A property's value in the host's buffers: the data that a host passes to
//! `SetProperty`, the buffer that `GetProperty` fills, and the
//! CoreFoundation objects that cross between them.
//!
//! Values are copied in and out unaligned, because the headers promise no
//! alignment for a host's buffer.

use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

use objc2_audio_toolbox::{AudioUnit, AudioUnitGetProperty, kAudioUnitErr_InvalidPropertyValue};
use objc2_core_foundation::{CFRetained, CFString, CFType, Type};

use super::instance::check;

/// A type for which every bit pattern is a valid value, so a host's bytes can
/// be read as one.
///
/// # Safety
///
/// Every bit pattern of the type's fields is a valid value: numbers, raw
/// pointers, nullable function pointers, and C structs of them.
pub(super) unsafe trait AnyBitPattern: Copy {}

// SAFETY: a number has no invalid bit pattern.
unsafe impl AnyBitPattern for u32 {}
// SAFETY: a number has no invalid bit pattern.
unsafe impl AnyBitPattern for i32 {}
// SAFETY: a number has no invalid bit pattern.
unsafe impl AnyBitPattern for f64 {}
// SAFETY: a raw pointer has no invalid bit pattern.
unsafe impl<T> AnyBitPattern for *const T {}
// SAFETY: a byte has no invalid bit pattern.
unsafe impl<const N: usize> AnyBitPattern for [u8; N] {}

/// The data that a host passes to `SetProperty`.
#[derive(Debug, Clone, Copy)]
pub(super) struct InData {
    data: *const c_void,
    size: usize,
}

impl InData {
    /// The `size` bytes at `data`, or none if `data` is null.
    ///
    /// # Safety
    ///
    /// `data` is null or valid for reading `size` bytes while the value is
    /// used.
    pub(super) unsafe fn new(data: *const c_void, size: u32) -> InData {
        let size = if data.is_null() { 0 } else { size as usize };
        InData { data, size }
    }

    /// Reads the data as a `T`, or returns `InvalidPropertyValue` if it is
    /// shorter than one.
    pub(super) fn read<T: AnyBitPattern>(self) -> Result<T, i32> {
        self.read_least(size_of::<T>())
    }

    /// Reads a `T` from the data's first bytes, at least `least` of them,
    /// with zeros past the data's end, or returns `InvalidPropertyValue` if
    /// the data is shorter than `least`.
    pub(super) fn read_least<T: AnyBitPattern>(self, least: usize) -> Result<T, i32> {
        if self.size < least {
            return Err(kAudioUnitErr_InvalidPropertyValue);
        }
        let mut value = MaybeUninit::<T>::zeroed();
        let length = self.size.min(size_of::<T>());
        if length > 0 {
            // SAFETY: the data holds `length` bytes, and a `T` has room for
            // them.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    self.data.cast::<u8>(),
                    value.as_mut_ptr().cast::<u8>(),
                    length,
                );
            }
        }
        // SAFETY: every byte is zero or the host's, and any bytes make a
        // valid `T`.
        Ok(unsafe { value.assume_init() })
    }
}

/// The host's buffer that `GetProperty` fills, which may be shorter than the
/// value.
#[derive(Debug)]
pub(super) struct OutData {
    data: NonNull<u8>,
    capacity: u32,
    /// The size of the value written, which may pass the capacity.
    size: usize,
}

impl OutData {
    /// The buffer of `capacity` bytes at `data`.
    ///
    /// # Safety
    ///
    /// `data` is valid for reading and writing `capacity` bytes while the
    /// buffer is used.
    pub(super) unsafe fn new(data: NonNull<c_void>, capacity: u32) -> OutData {
        OutData {
            data: data.cast(),
            capacity,
            size: 0,
        }
    }

    /// Reads the request that the host puts in the buffer, for a property
    /// that takes one, or returns `InvalidPropertyValue` if the buffer is
    /// shorter than one.
    pub(super) fn request<T: AnyBitPattern>(&self) -> Result<T, i32> {
        // SAFETY: the buffer is valid for reading its capacity.
        unsafe { InData::new(self.data.as_ptr().cast(), self.capacity) }.read()
    }

    /// Writes `value`, or as many of its first bytes as the buffer holds.
    pub(super) fn write<T: Copy>(&mut self, value: T) {
        self.write_all(std::slice::from_ref(&value));
    }

    /// Writes `values` one after another, or as many of their first bytes as
    /// the buffer holds.
    pub(super) fn write_all<T: Copy>(&mut self, values: &[T]) {
        self.size = size_of_val(values);
        let length = self.size.min(self.capacity as usize);
        // SAFETY: the buffer holds `length` bytes. The copy is untyped, so it
        // may carry the values' padding.
        unsafe {
            std::ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), self.data.as_ptr(), length);
        }
    }

    /// The size that `GetProperty` reports: the value's, or the buffer's if
    /// the value didn't fit.
    pub(super) fn size(&self) -> u32 {
        u32::try_from(self.size)
            .unwrap_or(u32::MAX)
            .min(self.capacity)
    }
}

/// Reads property `property` of another unit as a `T`, which it must fill.
///
/// # Safety
///
/// `unit` is a component instance that is open.
pub(super) unsafe fn unit_property<T: AnyBitPattern>(
    unit: AudioUnit,
    property: u32,
    scope: u32,
    element: u32,
) -> Result<T, i32> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut size = u32::try_from(size_of::<T>()).unwrap_or(u32::MAX);
    // SAFETY: the caller's open unit, and a place of `size` bytes.
    check(unsafe {
        AudioUnitGetProperty(
            unit,
            property,
            scope,
            element,
            NonNull::from(&mut value).cast(),
            NonNull::from(&mut size),
        )
    })?;
    if size as usize != size_of::<T>() {
        return Err(kAudioUnitErr_InvalidPropertyValue);
    }
    // SAFETY: zeroed, then written by the unit, and any bytes make a valid
    // `T`.
    Ok(unsafe { value.assume_init() })
}

/// Returns the CoreFoundation object that a host passes at `object`, or
/// `None` for null.
///
/// # Safety
///
/// `object` is null or a live CoreFoundation object, which the host keeps
/// alive while the borrow lasts.
pub(super) unsafe fn host_object<'a, T>(object: *const T) -> Option<&'a CFType> {
    // SAFETY: the caller's.
    unsafe { object.cast::<CFType>().as_ref() }
}

/// Returns the text of the string that a host passes, if it is a string.
///
/// # Safety
///
/// `string` is null or a live CoreFoundation object.
pub(super) unsafe fn text_of(string: *const CFString) -> Option<String> {
    // SAFETY: the caller's.
    let object = unsafe { host_object(string) }?;
    object.downcast_ref::<CFString>().map(ToString::to_string)
}

/// Hands `object` to the host, which releases it, as a property's copy rule
/// requires.
pub(super) fn handed<T: Type>(object: CFRetained<T>) -> *const T {
    CFRetained::into_raw(object).as_ptr().cast_const()
}
