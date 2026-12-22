//! Enrollment by kind, and the tick that records what enrolled values did.

use std::any::Any;
use std::fmt;
use std::rc::{Rc, Weak};

use hapto_params::{
    Commit, Origin, ParamId, ParamRef, RestoreStamp, Stamped, Tracker, UiParams, Value,
    WeakParamRef,
};

use crate::history::{Step, booked};
use crate::{History, HistoryError, UndoEq, UndoSize};

/// A parameter's enrolment. Its steps hold it weakly and replay only while
/// it lives, so forgetting the parameter, which drops it, makes them inert.
pub(crate) type Enrolment = Rc<()>;

/// A step that a tick takes: its place in the clock's sequence, its name and
/// the step.
pub(crate) type Taken = (u64, Rc<str>, Box<dyn Step>);

/// An enrolled plain value or list, as the tick polls it.
pub(crate) trait Polled: fmt::Debug {
    /// Pushes each step that the changes numbered before `cut` make, oldest
    /// first. A change stamped other than `seen` happened before a restore the
    /// history has since seen: it records nothing.
    fn poll(self: Rc<Self>, seen: RestoreStamp, cut: u64, steps: &mut Vec<Taken>);
    /// Whether what it tracks still has a handle somewhere.
    fn alive(&self) -> bool;
    /// Whether `handle` is a handle to what it tracks: a `Value` or a `List`
    /// of the type it was enrolled with.
    fn tracks(&self, handle: &dyn Any) -> bool;
}

/// A plain value's enrolment. As with a parameter's, its steps hold it weakly
/// and replay only while it lives.
struct Enrolled<T> {
    tracker: Tracker<T>,
    name: Rc<str>,
}

impl<T> fmt::Debug for Enrolled<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Enrolled")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl<T: Clone + UndoEq + UndoSize + 'static> Polled for Enrolled<T> {
    fn poll(self: Rc<Self>, seen: RestoreStamp, cut: u64, steps: &mut Vec<Taken>) {
        while let Some(Stamped {
            stamp,
            sequence,
            commit: Commit { before, after },
        }) = self.tracker.take_before(cut)
        {
            if stamp == seen && !before.undo_eq(&after) {
                let step = ValueStep {
                    target: Rc::downgrade(&self),
                    before,
                    after,
                };
                steps.push((sequence, Rc::clone(&self.name), Box::new(step)));
            }
        }
    }

    fn alive(&self) -> bool {
        self.tracker.alive()
    }

    fn tracks(&self, handle: &dyn Any) -> bool {
        handle
            .downcast_ref::<Value<T>>()
            .is_some_and(|value| self.tracker.tracks(value))
    }
}

/// A parameter's step: a closed user gesture, replayed through the UI
/// handle as one complete host gesture.
struct ParamStep {
    ui: UiParams,
    target: Replayed,
    before: f32,
    after: f32,
}

/// What a parameter's step replays onto.
#[derive(Debug)]
enum Replayed {
    /// A listed parameter, while it stays enrolled.
    Listed { id: ParamId, enrolment: Weak<()> },
    /// A parameter made at run time, held weakly: a step never keeps one
    /// alive. While its owner can come back (a list's remove step owns it),
    /// so can the parameter. Once the plugin holds it no longer, the step
    /// replays as nothing, even while a learn table that has not been
    /// replaced yet keeps its store alive.
    RunTime(WeakParamRef),
}

impl ParamStep {
    fn replay(&self, value: f32) {
        match &self.target {
            Replayed::Listed { id, enrolment } => {
                if enrolment.strong_count() > 0 {
                    self.ui.replay(*id, value);
                }
            }
            Replayed::RunTime(param) => {
                if let Some(param) = param.upgrade().filter(ParamRef::held) {
                    self.ui.replay_run_time(&param, value);
                }
            }
        }
    }
}

impl fmt::Debug for ParamStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParamStep")
            .field("target", &self.target)
            .field("before", &self.before)
            .field("after", &self.after)
            .finish_non_exhaustive()
    }
}

impl Step for ParamStep {
    fn undo(&mut self) {
        self.replay(self.before);
    }

    fn redo(&mut self) {
        self.replay(self.after);
    }

    fn units(&self) -> usize {
        booked(2 * size_of::<f32>())
    }

    fn writes_parameters(&self) -> bool {
        true
    }
}

/// A plain value's step, which replays as nothing once the value is dropped
/// or forgotten.
struct ValueStep<T> {
    target: Weak<Enrolled<T>>,
    before: T,
    after: T,
}

impl<T: Clone> ValueStep<T> {
    fn replay(&self, value: &T) {
        // The write may run a `T`'s `Drop`, which may forget the value and
        // enroll it again. `enroll` refuses while the old enrolment lives, so
        // the step lets go of it first.
        let enrolled = self.target.upgrade();
        if let Some(target) = enrolled.and_then(|enrolled| enrolled.tracker.upgrade()) {
            target.set_from(value.clone(), Origin::Replay);
        }
    }
}

impl<T> fmt::Debug for ValueStep<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValueStep").finish_non_exhaustive()
    }
}

impl<T: Clone + UndoSize> Step for ValueStep<T> {
    fn undo(&mut self) {
        self.replay(&self.before);
    }

    fn redo(&mut self) {
        self.replay(&self.after);
    }

    fn units(&self) -> usize {
        booked(self.before.undo_size() + self.after.undo_size())
    }
}

impl History {
    /// Enrolls a parameter: each user gesture on it that closes with its value
    /// changed is then one step, from its value before the user's first write
    /// to the user's last. No other write to it records.
    ///
    /// Enrolling ticks first, once the parameter is known not to be enrolled:
    /// the UI handle queues every parameter's closed gestures, so that tick
    /// drops this one's earlier gestures, and records what the enrolled items
    /// did, as any tick does. A gesture still open records at its close.
    ///
    /// # Errors
    ///
    /// Returns [`HistoryError::AlreadyEnrolled`] when the parameter is enrolled
    /// already.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_undo::{Bound, History, HistoryError};
    #[doc = include_str!("../doc/setup.rs")]
    /// # let history = History::new(&ui, Bound::default())?;
    /// history.enroll_param(gain)?;
    /// let again = history.enroll_param(gain);
    /// assert_eq!(again, Err(HistoryError::AlreadyEnrolled));
    ///
    /// // The plugin's own edit is not the user's, so it records nothing.
    /// let mut edit = ui.edit();
    /// edit.write(gain, 9.0);
    /// drop(edit);
    /// history.tick();
    /// assert!(history.is_empty());
    ///
    /// ui.write(gain, 2.0);
    /// history.tick();
    /// assert_eq!(history.len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn enroll_param(&self, id: ParamId) -> Result<(), HistoryError> {
        if self.shared.params.borrow()[id.index()].is_some() {
            return Err(HistoryError::AlreadyEnrolled);
        }
        self.tick();
        self.shared.params.borrow_mut()[id.index()] = Some(Rc::new(()));
        Ok(())
    }

    /// Enrolls every parameter not enrolled yet, as
    /// [`enroll_param`](Self::enroll_param) does.
    pub fn enroll_params(&self) {
        for id in self.shared.ui.set().ids() {
            let _ = self.enroll_param(id);
        }
    }

    /// Stops recording a parameter. Its steps stay listed and replay as
    /// nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_undo::{Bound, History};
    #[doc = include_str!("../doc/setup.rs")]
    /// # let history = History::new(&ui, Bound::default())?;
    /// history.enroll_param(gain)?;
    /// ui.write(gain, 8.0);
    /// history.tick();
    ///
    /// history.forget_param(gain);
    /// ui.write(gain, 2.0);
    /// history.tick();
    ///
    /// // The first step is still listed, but undoing it writes nothing.
    /// assert_eq!(history.len(), 1);
    /// assert_eq!(history.undo(), Ok(true));
    /// assert_eq!(set.value(gain), 2.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn forget_param(&self, id: ParamId) {
        self.shared.params.borrow_mut()[id.index()] = None;
    }

    /// Enrolls a plain value under `name`: each change through
    /// [`Value::set`] outside a gesture is then one step, the writes between
    /// two ticks coalescing into the latest, and each gesture that closes
    /// changed is one step from its value at the open.
    ///
    /// Unlike [`enroll_param`](Self::enroll_param), enrolling does not tick: a
    /// value queues changes only once enrolled, so there is nothing earlier
    /// to drop, and pending writes stay pending, so a value written on either
    /// side of this call still makes one step.
    ///
    /// The history holds the value weakly: it never keeps it alive, and
    /// forgets it at the first tick after its last handle drops. Its steps
    /// stay listed and replay as nothing.
    ///
    /// # Errors
    ///
    /// Returns [`HistoryError::AlreadyEnrolled`] when the value is enrolled
    /// already, in any history, and [`HistoryError::OtherClock`] when it was
    /// made on another parameter set than this history's.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::Value;
    /// use hapto_undo::{Bound, History};
    #[doc = include_str!("../doc/setup.rs")]
    /// # let history = History::new(&ui, Bound::default())?;
    /// // A value the plugin owns besides its parameters, such as the tab.
    /// let tab = Value::new(0_u8, &set);
    /// history.enroll(&tab, "Select tab")?;
    ///
    /// tab.set(2);
    /// history.tick();
    /// history.undo()?;
    /// assert_eq!(tab.get(), 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn enroll<T>(&self, value: &Value<T>, name: &str) -> Result<(), HistoryError>
    where
        T: Clone + UndoEq + UndoSize + Send + 'static,
    {
        self.same_clock(value.clock())?;
        let tracker = value.take_tracker().ok_or(HistoryError::AlreadyEnrolled)?;
        self.shared.values.borrow_mut().push(Rc::new(Enrolled {
            tracker,
            name: name.into(),
        }));
        Ok(())
    }

    /// Stops recording a plain value and returns whether it was enrolled here.
    /// Its steps stay listed and replay as nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::Value;
    /// use hapto_undo::{Bound, History};
    #[doc = include_str!("../doc/setup.rs")]
    /// # let history = History::new(&ui, Bound::default())?;
    /// let tab = Value::new(0_u8, &set);
    /// history.enroll(&tab, "Select tab")?;
    /// tab.set(2);
    /// history.tick();
    ///
    /// assert!(history.forget(&tab));
    /// assert!(!history.forget(&tab)); // no longer enrolled
    ///
    /// // The step stays listed, but undoing it leaves the value alone.
    /// assert_eq!(history.len(), 1);
    /// history.undo()?;
    /// assert_eq!(tab.get(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn forget<T: Clone + 'static>(&self, value: &Value<T>) -> bool {
        self.forget_handle(value)
    }

    /// Stops recording what `handle`, a `Value` or a `List`, points to.
    /// Returns whether it was enrolled here.
    pub(crate) fn forget_handle(&self, handle: &dyn Any) -> bool {
        let removed = {
            let mut values = self.shared.values.borrow_mut();
            let found = values.iter().position(|enrolled| enrolled.tracks(handle));
            found.map(|index| values.remove(index))
        };
        // Dropped after the borrow ends, as the tick drops what it forgets.
        removed.is_some()
    }

    /// Records what the enrolled parameters, values and lists did since the
    /// last tick.
    ///
    /// Call it once per UI tick, editor open or not: changes queue until a
    /// tick takes them. Undo, redo, jump, clear and a transaction's outermost
    /// open and close tick first, so they act on current state.
    ///
    /// Steps record in the order their changes happened, so an undo between
    /// two dependent changes lands on a state that existed; a change another
    /// thread makes during the tick waits for the next one, still in order.
    /// Values and lists whose last handle dropped are forgotten here.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_undo::{Bound, History};
    #[doc = include_str!("../doc/setup.rs")]
    /// # let history = History::new(&ui, Bound::default())?;
    /// history.enroll_param(gain)?;
    /// ui.write(gain, 8.0);
    /// // Nothing is listed until the tick takes the write.
    /// assert!(history.is_empty());
    ///
    /// history.tick();
    /// assert_eq!(history.len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn tick(&self) {
        if self.replaying() {
            return;
        }
        self.observe_clock();
        let Some(cut) = self.cut() else {
            return;
        };
        let seen = self.seen();
        let mut steps = self.shared.steps.take();
        {
            let shared = &*self.shared;
            let params = shared.params.borrow();
            while let Some(record) = shared.records.next() {
                let Some(enrolment) = &params[record.id.index()] else {
                    continue;
                };
                if record.stamp != seen {
                    continue;
                }
                let step = ParamStep {
                    ui: shared.ui.clone(),
                    target: Replayed::Listed {
                        id: record.id,
                        enrolment: Rc::downgrade(enrolment),
                    },
                    before: record.before,
                    after: record.after,
                };
                let name = shared.ui.set().decl(record.id).name;
                steps.push((record.sequence, name.into(), Box::new(step)));
            }
            // A parameter made at run time records whenever undo is on:
            // there is nothing to enrol, and the cost is the gestures that
            // closed, never how many such parameters exist.
            while let Some(record) = shared.records.next_run_time() {
                if record.stamp != seen {
                    continue;
                }
                let name = record.param.decl().name.into();
                let step = ParamStep {
                    ui: shared.ui.clone(),
                    target: Replayed::RunTime(record.param.downgrade()),
                    before: record.before,
                    after: record.after,
                };
                steps.push((record.sequence, name, Box::new(step)));
            }
            // An enrolment holds no copy of its value, so forgetting one here
            // runs none of the plugin's code.
            shared.values.borrow_mut().retain(|enrolled| {
                Rc::clone(enrolled).poll(seen, cut, &mut steps);
                enrolled.alive()
            });
        }
        self.took(cut);
        steps.sort_by_key(|(sequence, ..)| *sequence);
        for (_, name, step) in steps.drain(..) {
            // Not replaying, so recording cannot be refused.
            let _ = self.record(name, vec![step]);
        }
        self.shared.steps.replace(steps);
    }
}

#[cfg(test)]
mod tests {
    use hapto_params::{Kind, ParamDecl, ParamSetBuilder};

    use super::*;

    #[test]
    fn a_parameter_step_holds_loads_off_and_a_value_step_does_not() {
        // The walk holds loads only for the steps that write parameters.
        let mut builder = ParamSetBuilder::new();
        builder
            .add(ParamDecl::new("p", "p", Kind::Bool, 0.0))
            .expect("valid");
        let set = builder.build();
        let ui = set.take_ui().expect("UI");
        let step = ParamStep {
            ui,
            target: Replayed::Listed {
                id: set.id("p").expect("declared"),
                enrolment: Weak::new(),
            },
            before: 0.0,
            after: 1.0,
        };
        assert!(step.writes_parameters());
        let step = ValueStep {
            target: Weak::new(),
            before: 1,
            after: 2,
        };
        assert!(!step.writes_parameters());
    }

    #[test]
    fn the_tick_forgets_a_value_whose_last_handle_dropped() {
        // Nothing else changes, so the drop alone has to make the tick look.
        let set = ParamSetBuilder::new().build();
        let ui = set.take_ui().expect("the first UI handle");
        let history = History::new(&ui, crate::Bound::default()).expect("the first history");
        let value = Value::new(0_u8, &set);
        history.enroll(&value, "value").expect("first");
        history.tick();
        assert_eq!(history.shared.values.borrow().len(), 1);
        drop(value);
        history.tick();
        assert!(history.shared.values.borrow().is_empty());
    }
}
