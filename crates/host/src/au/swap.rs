//! A value that a non-real-time call replaces and the render thread reads
//! without waiting.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// A value published to the render thread.
///
/// Each replacement is a new allocation, made where allocating is allowed,
/// and the old one is kept until the instance closes, because a render may
/// still be reading it. A host replaces these values a few times in an
/// instance's life, so what is kept stays small.
pub(super) struct Swap<T> {
    current: AtomicPtr<T>,
    /// Every value published, the current one included, which the swap
    /// frees when it drops. Its lock also orders the writers.
    kept: Mutex<Vec<NonNull<T>>>,
}

impl<T> Swap<T> {
    pub(super) fn new(value: T) -> Swap<T> {
        let pointer = allocate(value);
        Swap {
            current: AtomicPtr::new(pointer.as_ptr()),
            kept: Mutex::new(vec![pointer]),
        }
    }

    /// Publishes `value`. Not on the render thread, because it allocates.
    pub(super) fn set(&self, value: T) {
        let mut kept = self.writer();
        self.publish(&mut kept, value);
    }

    /// Publishes what `change` makes of the current value, if it makes
    /// anything. A writer that comes meanwhile waits, so no change is lost.
    /// Not on the render thread.
    pub(super) fn update(&self, change: impl FnOnce(&T) -> Option<T>) {
        let mut kept = self.writer();
        if let Some(value) = change(self.get()) {
            self.publish(&mut kept, value);
        }
    }

    /// Returns the value last published. Any thread, without waiting.
    pub(super) fn get(&self) -> &T {
        let pointer = self.current.load(Ordering::Acquire);
        // SAFETY: every pointer published came from `allocate`, and `kept`
        // owns it until the swap drops, which a borrow of `self` rules out.
        // Nothing writes through it once it is published.
        unsafe { &*pointer }
    }

    fn writer(&self) -> MutexGuard<'_, Vec<NonNull<T>>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, kept: &mut Vec<NonNull<T>>, value: T) {
        let pointer = allocate(value);
        kept.push(pointer);
        self.current.store(pointer.as_ptr(), Ordering::Release);
    }
}

/// Moves `value` into an allocation that the swap owns from now on.
fn allocate<T>(value: T) -> NonNull<T> {
    NonNull::from(Box::leak(Box::new(value)))
}

impl<T> Drop for Swap<T> {
    fn drop(&mut self) {
        let kept = self.kept.get_mut().unwrap_or_else(PoisonError::into_inner);
        for pointer in kept.drain(..) {
            // SAFETY: each pointer came from `allocate` and is freed once,
            // here.
            drop(unsafe { Box::from_raw(pointer.as_ptr()) });
        }
    }
}

// SAFETY: the swap owns its values, as a `Box` owns one, so it may move to
// another thread, and drop there, when they may.
unsafe impl<T: Send> Send for Swap<T> {}
// SAFETY: a published value is only read, from any thread, so `T: Sync`
// makes it safe to share, and `T: Send` to free on whichever thread drops
// the swap.
unsafe impl<T: Send + Sync> Sync for Swap<T> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_sees_the_value_last_published() {
        let swap = Swap::new(1);
        assert_eq!(*swap.get(), 1);
        swap.set(2);
        assert_eq!(*swap.get(), 2);
        swap.update(|value| Some(value + 1));
        assert_eq!(*swap.get(), 3);
        swap.update(|_| None);
        assert_eq!(
            *swap.get(),
            3,
            "an update that makes nothing publishes nothing"
        );
    }
}
