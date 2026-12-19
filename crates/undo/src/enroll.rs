//! Enrollment by kind, and the tick that records what enrolled values did.

use std::any::Any;
use std::fmt;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use hapto_params::{
    Commit, ParamId, ParamRef, RestoreStamp, Stamped, TrackedRef, Tracker, UiParams, Value,
    WeakParamRef,
};

use crate::history::{Step, booked};
use crate::{History, HistoryError, UndoEq, UndoSize};

/// A parameter's enrolment. Its steps hold it weakly and replay only while
/// it lives, so forgetting the parameter, which drops it, makes them inert.
pub(crate) type Enrolment = Rc<()>;

/// Where a poll hands each step it makes: its place in the clock's
/// sequence, the enrolled name, the step.
pub(crate) type Record<'a> = dyn FnMut(u64, &str, Box<dyn Step>) + 'a;

/// An enrolled plain value or list, as the tick polls it.
pub(crate) trait Polled: fmt::Debug {
    /// Hands each step the commits numbered before `cut` make to `record`,
    /// oldest first. A commit stamped other than `seen` happened before a
    /// restore the history has since seen: it records nothing.
    fn poll(&mut self, seen: RestoreStamp, cut: u64, record: &mut Record<'_>);
    fn gesture_open(&self) -> bool;
    /// Whether what it tracks still has a handle somewhere.
    fn alive(&self) -> bool;
    /// Whether `handle` is a handle to what it tracks: a `Value` or a `List`
    /// of the type it was enrolled with.
    fn tracks(&self, handle: &dyn Any) -> bool;
    /// Takes note that the history dropped every entry, so no step holds
    /// what the next step starts from.
    fn cleared(&mut self) {}
}

struct Enrolled<T: Clone> {
    tracker: Tracker<T>,
    /// The value the next step outside a gesture starts from, shared with the
    /// value.
    baseline: Arc<T>,
    /// Whether the newest step recorded from this value moved it to
    /// `baseline`, so that step books `baseline` already.
    booked: bool,
    name: String,
}

impl<T: Clone> fmt::Debug for Enrolled<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Enrolled")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl<T: Clone + UndoEq + UndoSize + 'static> Enrolled<T> {
    /// Records a step from `before` to `after` at `sequence`, unless the two
    /// are the same value for undo, and moves the baseline to `after`.
    fn step(&mut self, before: Arc<T>, after: Arc<T>, sequence: u64, record: &mut Record<'_>) {
        if T::undo_eq(&before, &after) {
            self.moved(after);
            return;
        }
        // The step before this one books `before` already when it moved the
        // value there, because the two share one `Arc`.
        let books_before = !(self.booked && Arc::ptr_eq(&before, &self.baseline));
        let step = ValueStep {
            target: self.tracker.downgrade(),
            before,
            after: Arc::clone(&after),
            books_before,
        };
        record(sequence, &self.name, Box::new(step));
        self.baseline = after;
        self.booked = true;
    }

    /// Moves the baseline to `value` with no step, so no step books it
    /// unless it is the baseline already.
    fn moved(&mut self, value: Arc<T>) {
        if !Arc::ptr_eq(&self.baseline, &value) {
            self.baseline = value;
            self.booked = false;
        }
    }

    /// Records the coalesced writes outside a gesture as one step from the
    /// baseline, if they changed it. The step takes the sequence of the
    /// newest write, when the value settled.
    fn flush(&mut self, pending: &mut Option<(Arc<T>, u64)>, record: &mut Record<'_>) {
        if let Some((value, sequence)) = pending.take() {
            let before = Arc::clone(&self.baseline);
            self.step(before, value, sequence, record);
        }
    }
}

impl<T: Clone + UndoEq + UndoSize + 'static> Polled for Enrolled<T> {
    fn poll(&mut self, seen: RestoreStamp, cut: u64, record: &mut Record<'_>) {
        let mut pending = None;
        for Stamped {
            stamp,
            sequence,
            commit,
        } in self.tracker.take_before(cut)
        {
            if stamp != seen {
                // From before a restore the history has since seen: the
                // baseline follows it and nothing records.
                self.flush(&mut pending, record);
                self.moved(match commit {
                    Commit::Set { value, .. } => value,
                    Commit::Gesture { after, .. } => after,
                });
                continue;
            }
            match commit {
                Commit::Set {
                    value,
                    recorded: true,
                } => pending = Some((value, sequence)),
                // A restore, a replay or a write derived from one: the
                // baseline follows it and nothing records.
                Commit::Set {
                    value,
                    recorded: false,
                } => {
                    self.flush(&mut pending, record);
                    self.moved(value);
                }
                Commit::Gesture { before, after } => {
                    self.flush(&mut pending, record);
                    self.step(before, after, sequence, record);
                }
            }
        }
        self.flush(&mut pending, record);
    }

    fn cleared(&mut self) {
        self.booked = false;
    }

    fn gesture_open(&self) -> bool {
        self.tracker.gesture_open()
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
/// or forgotten. Its two values are shared with the value and with the steps
/// beside it, so a replay moves a pointer.
struct ValueStep<T> {
    target: TrackedRef<T>,
    before: Arc<T>,
    after: Arc<T>,
    /// Whether it books `before`, which the step recorded just before it
    /// books already when that step moved the value there.
    books_before: bool,
}

impl<T> fmt::Debug for ValueStep<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValueStep").finish_non_exhaustive()
    }
}

impl<T: Clone + UndoSize> Step for ValueStep<T> {
    fn undo(&mut self) {
        self.target.replay(Arc::clone(&self.before));
    }

    fn redo(&mut self) {
        self.target.replay(Arc::clone(&self.after));
    }

    /// Books its value after, and its value before unless the step recorded
    /// just before it books that value already. So each value that the steps
    /// hold is booked once, when the step that first holds it is recorded,
    /// but for the exceptions that [`Bound`](crate::Bound) lists. An undo, a
    /// redo, or a host or learned write during a gesture moves the baseline
    /// with no step, so the next step books its value before again even when
    /// a step that the history keeps books it already.
    fn units(&self) -> usize {
        let before = if self.books_before {
            T::undo_size(&self.before)
        } else {
            0
        };
        booked(before + T::undo_size(&self.after))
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
    /// already, before the tick or by a destructor the tick ran.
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
        let mut params = self.shared.params.borrow_mut();
        let slot = &mut params[id.index()];
        // Again, since the tick drops values whose destructors may run any
        // code.
        if slot.is_some() {
            return Err(HistoryError::AlreadyEnrolled);
        }
        *slot = Some(Rc::new(()));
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
        let baseline = value.read_shared().value;
        self.shared.values.borrow_mut().push(Box::new(Enrolled {
            tracker,
            baseline,
            booked: false,
            name: name.to_owned(),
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
        let seen = self.seen();
        let cut = self.cut();
        let mut steps: Vec<(u64, String, Box<dyn Step>)> = Vec::new();
        let dead: Vec<Box<dyn Polled>> = {
            let shared = &*self.shared;
            let params = shared.params.borrow();
            for record in shared.records.take() {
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
                steps.push((record.sequence, name.to_owned(), Box::new(step)));
            }
            // A parameter made at run time records whenever undo is on:
            // there is nothing to enrol, and the cost is the gestures that
            // closed, never how many such parameters exist.
            for record in shared.records.take_run_time() {
                if record.stamp != seen {
                    continue;
                }
                let name = record.param.decl().name.to_owned();
                let step = ParamStep {
                    ui: shared.ui.clone(),
                    target: Replayed::RunTime(record.param.downgrade()),
                    before: record.before,
                    after: record.after,
                };
                steps.push((record.sequence, name, Box::new(step)));
            }
            let mut values = shared.values.borrow_mut();
            for enrolled in values.iter_mut() {
                enrolled.poll(seen, cut, &mut |sequence, name, step| {
                    steps.push((sequence, name.to_owned(), step));
                });
            }
            values
                .extract_if(.., |enrolled| !enrolled.alive())
                .collect()
        };
        // Dropped after the borrow ends, since a destructor may run any code.
        drop(dead);
        steps.sort_by_key(|(sequence, ..)| *sequence);
        for (_, name, step) in steps {
            // Not replaying, so recording cannot be refused.
            let _ = self.record(&name, vec![step]);
        }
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
        let value = Value::new(1_i32, &set);
        let tracker = value.take_tracker().expect("untracked");
        let step = ValueStep {
            target: tracker.downgrade(),
            before: Arc::new(1),
            after: Arc::new(2),
            books_before: true,
        };
        assert!(!step.writes_parameters());
    }
}
