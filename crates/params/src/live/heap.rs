//! One `Copy` value in a heap allocation of its own, which is made and
//! overwritten from a reference with one `memcpy`. So none of the value goes
//! on the stack, in a build without optimisation too.

use std::ops::{Deref, DerefMut};
use std::{ptr, slice};

/// A `T` on the heap, which a live value copies from one allocation to
/// another and never moves by value.
#[derive(Debug)]
pub(super) struct Heap<T>(Box<T>);

impl<T: Copy> Heap<T> {
    /// Returns a copy of `value` in a new allocation.
    ///
    /// `Box::new(*value)` would build the copy on the stack first, and a
    /// build without optimisation keeps that copy and adds more as it passes
    /// it on. The standard library's calls that clone from a reference into a
    /// new box copy the bytes directly only for a type whose `Clone` is
    /// derived.
    #[allow(
        unsafe_code,
        reason = "the standard library has no safe call that copies a `Copy` value into a new \
                  box without a copy on the stack"
    )]
    pub(super) fn from_ref(value: &T) -> Self {
        let mut heap = Box::<T>::new_uninit();
        // SAFETY: `value` is a reference, so it is valid for a read of one
        // `T`. The box is a new allocation with the size and alignment of one
        // `T`, so it is valid for the write and can't overlap `value`. `T` is
        // `Copy`, so it owns nothing and may be duplicated byte for byte, and
        // the box holds a valid `T` once the bytes are written.
        let heap = unsafe {
            ptr::copy_nonoverlapping(ptr::from_ref(value), heap.as_mut_ptr(), 1);
            heap.assume_init()
        };
        Heap(heap)
    }

    /// Copies `value` over the one held.
    pub(super) fn copy_from(&mut self, value: &T) {
        // A slice copy is one `memcpy` in every build. An assignment would go
        // through a temporary on the stack in a build without optimisation.
        slice::from_mut(&mut *self.0).copy_from_slice(slice::from_ref(value));
    }
}

impl<T: Copy> Clone for Heap<T> {
    fn clone(&self) -> Self {
        Self::from_ref(&self.0)
    }
}

impl<T> Deref for Heap<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Heap<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;

    /// A value with padding between its fields and an alignment above the
    /// allocator's default.
    #[derive(Debug, Clone, Copy, PartialEq)]
    #[repr(align(64))]
    struct Padded {
        flag: bool,
        level: f64,
        keys: [u16; 5],
    }

    const PADDED: Padded = Padded {
        flag: true,
        level: 0.25,
        keys: [1, 2, 3, 4, 5],
    };

    /// A `Copy` type whose hand-written `Clone` panics, so a copy that calls
    /// it fails the test.
    #[derive(Debug, Copy, PartialEq)]
    struct NeverCloned(u32);

    #[expect(
        clippy::non_canonical_clone_impl,
        reason = "a `Clone` that differs from the copy, to show that it isn't called"
    )]
    impl Clone for NeverCloned {
        fn clone(&self) -> Self {
            panic!("a heap copy called `Clone`")
        }
    }

    #[test]
    fn a_copy_from_a_reference_holds_the_same_value_at_its_own_address() {
        let source = PADDED;
        let heap = Heap::from_ref(&source);
        assert_eq!(*heap, PADDED);
        assert!(!ptr::eq(&raw const *heap, &raw const source));
        assert!((&raw const *heap).is_aligned());
    }

    #[test]
    fn a_clone_is_a_second_allocation_that_changes_alone() {
        let first = Heap::from_ref(&PADDED);
        let mut second = first.clone();
        second.keys[0] = 9;
        second.flag = false;
        assert_eq!(*first, PADDED);
        assert_eq!((second.keys[0], second.flag), (9, false));
    }

    #[test]
    fn a_copy_over_the_value_held_replaces_all_of_it() {
        let mut heap = Heap::from_ref(&PADDED);
        let other = Padded {
            flag: false,
            level: -1.0,
            keys: [0; 5],
        };
        heap.copy_from(&other);
        assert_eq!(*heap, other);
    }

    #[test]
    fn no_copy_calls_the_type_s_clone() {
        let mut heap = Heap::from_ref(&NeverCloned(7));
        let clone = heap.clone();
        heap.copy_from(&NeverCloned(8));
        assert_eq!((*heap, *clone), (NeverCloned(8), NeverCloned(7)));
    }

    #[test]
    fn a_value_of_no_size_is_copied_too() {
        let mut heap = Heap::from_ref(&());
        heap.copy_from(&());
        let [] = *Heap::from_ref(&[0_u64; 0]);
        assert_eq!(*heap.clone(), ());
    }
}
