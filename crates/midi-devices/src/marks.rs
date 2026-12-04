//! The lists that a backend marks for the next tick when the system tells it
//! that the devices may have changed. A backend that hears of changes once
//! for the whole process marks every list of its own from there.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The flags of the lists that one backend marks.
#[derive(Debug)]
pub(crate) struct Marks(Mutex<Vec<Arc<AtomicBool>>>);

impl Marks {
    pub(crate) const fn new() -> Marks {
        Marks(Mutex::new(Vec::new()))
    }

    /// Sets `marked` at each [`mark_all`](Self::mark_all) until the
    /// returned mark drops.
    pub(crate) fn add(&'static self, marked: Arc<AtomicBool>) -> Mark {
        self.flags().push(Arc::clone(&marked));
        Mark {
            marks: self,
            flag: marked,
        }
    }

    /// Marks every list.
    pub(crate) fn mark_all(&self) {
        for flag in self.flags().iter() {
            flag.store(true, Ordering::Release);
        }
    }

    fn flags(&self) -> MutexGuard<'_, Vec<Arc<AtomicBool>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A list's flag in a backend's [`Marks`]. Dropping it removes the flag.
#[derive(Debug)]
pub(crate) struct Mark {
    marks: &'static Marks,
    flag: Arc<AtomicBool>,
}

impl Drop for Mark {
    fn drop(&mut self) {
        self.marks
            .flags()
            .retain(|flag| !Arc::ptr_eq(flag, &self.flag));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_marked_until_its_mark_drops() {
        static MARKS: Marks = Marks::new();
        let marked = Arc::new(AtomicBool::new(false));
        let mark = MARKS.add(Arc::clone(&marked));
        MARKS.mark_all();
        assert!(marked.swap(false, Ordering::Acquire));
        drop(mark);
        MARKS.mark_all();
        assert!(!marked.load(Ordering::Acquire));
    }
}
