//! The editor's slot keeps what each exporter gives it, refuses a scale that
//! no editor could be told and be done with, records that its engine
//! released it, and tells an open editor its size again on request.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;

use raw_window_handle::{RawWindowHandle, WebWindowHandle};

use super::{EditorSlot, Opened};
use crate::{Editor, ParentWindow, Size};

/// An editor that does nothing, at 100 by 100.
struct Still;

impl Editor for Still {
    fn size(&self) -> Size {
        Size {
            width: 100,
            height: 100,
        }
    }

    fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn close(&mut self) {}

    fn set_size(&mut self, _size: Size) {}

    fn set_scale(&mut self, _scale: f64) {}

    fn tick(&mut self) {}
}

#[test]
fn a_scale_that_is_no_positive_number_is_refused_by_the_slot_itself() {
    let slot = EditorSlot::new(Box::new(Still));
    // A NaN never equals the scale told last, so a slot that took one would
    // tell the editor again and again.
    for scale in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
        assert!(!slot.set_scale(scale), "{scale}");
        assert_eq!(slot.scale(), 1.0, "{scale} is not kept");
    }
    assert!(slot.set_scale(2.0));
    assert_eq!(slot.scale(), 2.0);
}

#[test]
fn release_marks_the_slot_as_released() {
    let slot = EditorSlot::new(Box::new(Still));
    assert!(!slot.is_released());
    slot.release();
    assert!(slot.is_released());
}

/// An editor at 100 by 100 that records each size that it is told.
struct Told(Rc<RefCell<Vec<(u32, u32)>>>);

impl Editor for Told {
    fn size(&self) -> Size {
        Still.size()
    }

    fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn close(&mut self) {}

    fn set_size(&mut self, size: Size) {
        self.0.borrow_mut().push((size.width, size.height));
    }

    fn set_scale(&mut self, _scale: f64) {}

    fn tick(&mut self) {}
}

#[test]
fn placing_again_tells_an_open_editor_the_size_that_it_was_told_already() {
    let told = Rc::default();
    let slot = EditorSlot::new(Box::new(Told(Rc::clone(&told))));
    let parent = ParentWindow::new(RawWindowHandle::Web(WebWindowHandle::new(1)));
    assert!(matches!(slot.open(&parent), Opened::Yes));
    assert_eq!(told.take(), [(100, 100)], "at the open");
    slot.set_size(Still.size());
    assert_eq!(told.take(), [], "the same size, not told twice");
    slot.place_again();
    assert_eq!(told.take(), [(100, 100)], "told again");
}
