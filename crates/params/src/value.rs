//! Plain values: plugin state that is not a parameter, with gestures and
//! origins like a parameter's but no host.

mod refusals;

use std::collections::VecDeque;
use std::marker::PhantomData;
use std::mem;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::origin::Author;
use crate::{Origin, ParamSet, Reading, RestoreReader, RestoreStamp, Stamped, audio_thread};

/// The size in bytes of the largest plain value. In a build without
/// optimisation, a write or a step of undo takes up to about 40 times the
/// value's size of the thread's stack. That is 80 KiB at this limit, and would
/// be about 610 KiB at 16 KiB, where the main thread of a Windows program
/// usually has 1 MiB.
const SIZE_LIMIT: usize = 2 << 10;

/// A change that undo records, as a [`Tracker`] hands it on: the recorded
/// writes outside a gesture that no other write came between, or a gesture
/// with a write of its own.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub struct Commit<T> {
    /// The value that its first write replaced.
    pub before: T,
    /// The value that its last write left.
    pub after: T,
}

#[derive(Debug)]
struct State<T> {
    value: T,
    origin: Origin,
    /// Open gesture tokens.
    gestures: u32,
    /// Whether a tracker takes the changes.
    tracked: bool,
    /// The changes that no tracker has taken, oldest first. An open gesture's
    /// is the last. It is the only one that an untracked value keeps, so that
    /// a gesture open when a tracker starts records from its open.
    commits: VecDeque<Pending<T>>,
}

/// A change that no tracker has taken. It keeps the value that its first write
/// replaced, so no write clones one for undo.
#[derive(Debug)]
struct Pending<T> {
    before: T,
    after: After<T>,
    by: By,
}

/// What makes a change, and the change's place among the others.
#[derive(Debug, Clone, Copy)]
enum By {
    /// The gesture that is open. Its change gets a place at the close.
    OpenGesture,
    /// A gesture that closed there.
    Gesture(Place),
    /// Recorded writes in a row outside a gesture, the newest there.
    Writes(Place),
}

/// The clock's counts at one moment, and the number that it gave.
#[derive(Debug, Clone, Copy)]
struct Place {
    stamp: RestoreStamp,
    sequence: u64,
}

impl Place {
    fn now(clock: &RestoreReader) -> Self {
        Place {
            stamp: clock.stamp(),
            sequence: clock.sequence(),
        }
    }
}

impl By {
    fn place(self) -> Option<Place> {
        match self {
            By::OpenGesture => None,
            By::Gesture(place) | By::Writes(place) => Some(place),
        }
    }
}

/// Where the value is that a change's last write left.
#[derive(Debug)]
enum After<T> {
    /// Nowhere, and the change makes no step: its gesture has no write of its
    /// own yet, or none since a restore.
    Unwritten,
    /// The next change's first write replaced it, so it is that one's
    /// `before`. The last change's is the value held.
    Next,
    /// A write that is no part of a change replaced it.
    Replaced(T),
}

/// What a write lets go of: the value that it replaced, unless a change keeps
/// it, and the one that the open gesture's change kept. The caller drops them
/// after the unlock, since a `T`'s `Drop` may call the value.
type Released<T> = (Option<T>, After<T>);

impl<T> State<T> {
    /// Records that a write outside a gesture replaced `old`.
    fn replaced(&mut self, old: T, recorded: bool, clock: &RestoreReader) -> Released<T> {
        if !recorded {
            return (self.settle(old), After::Unwritten);
        }
        let now = Place::now(clock);
        if let Some(Pending {
            after: After::Next,
            by: By::Writes(newest),
            ..
        }) = self.commits.back_mut()
            && newest.stamp == now.stamp
        {
            *newest = now;
            return (Some(old), After::Unwritten);
        }
        self.commits.push_back(Pending {
            before: old,
            after: After::Next,
            by: By::Writes(now),
        });
        (None, After::Unwritten)
    }

    /// Records that a write while a gesture is open replaced `old`. The
    /// gesture's change starts at the first write, whoever makes it, so it
    /// keeps the value from the gesture's open.
    fn replaced_in_gesture(
        &mut self,
        old: T,
        origin: Origin,
        clock: &RestoreReader,
    ) -> Released<T> {
        // One derived from the user's or the plugin's own change is the
        // gesture's own too, so a linked value echoing the drag back keeps the
        // drag.
        let own = matches!(origin, Origin::User | Origin::Program);
        let restores = matches!(origin, Origin::Restore | Origin::Replay);
        // Only its own write gives the gesture's change a value to end on.
        let after = if own { After::Next } else { After::Unwritten };
        let last = self.commits.back_mut();
        let started = matches!(last.as_ref().map(|last| last.by), Some(By::OpenGesture));
        match last {
            Some(change) if started && (own || restores) => {
                if restores {
                    // The gesture goes on from the restored value, which its
                    // next write replaces.
                    change.by = By::Gesture(Place::now(clock));
                }
                (Some(old), mem::replace(&mut change.after, after))
            }
            // A host's or learned write is no part of a change that has
            // started, and a restore starts none.
            _ if started || restores => (self.settle(old), After::Unwritten),
            // Nothing takes an untracked value's changes, so this one takes
            // the place of the one that a restore ended.
            Some(ended) if !self.tracked => {
                ended.by = By::OpenGesture;
                let before = mem::replace(&mut ended.before, old);
                (Some(before), mem::replace(&mut ended.after, after))
            }
            _ => {
                self.commits.push_back(Pending {
                    before: old,
                    after,
                    by: By::OpenGesture,
                });
                (None, After::Unwritten)
            }
        }
    }

    /// Gives `old`, which a write that is no part of a change replaced, to the
    /// last change if that left it, and returns it otherwise.
    fn settle(&mut self, old: T) -> Option<T> {
        match self.commits.back_mut() {
            Some(last) if matches!(last.after, After::Next) => {
                last.after = After::Replaced(old);
                None
            }
            _ => Some(old),
        }
    }
}

#[derive(Debug)]
struct Shared<T> {
    state: Mutex<State<T>>,
    changes: AtomicU64,
    clock: RestoreReader,
}

impl<T> Drop for Shared<T> {
    /// Takes a number, so that undo's next tick looks and forgets the value.
    fn drop(&mut self) {
        self.clock.sequence();
    }
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        audio_thread::assert_not_here("a Value call");
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A plain value: the plugin's own state that is not a parameter, a sample
/// path or a view setting, readable and writable from any thread but the
/// audio thread. Clones share it.
///
/// A number the DSP reads is a parameter, a [`Float`](crate::Float) say,
/// not a value: the audio thread reads a parameter with no lock.
///
/// Every write moves a change counter and names its [`Origin`], so a
/// surface polls it as it polls a parameter. Undo records a write through
/// [`set`](Self::set) and never one through [`set_from`](Self::set_from).
/// A plain value has its own gestures, from [`begin`](Self::begin), with no
/// host to tell.
///
/// The value is kept inline, and a build without optimisation copies it
/// through the stack at each write and each step of undo. So
/// [`new`](Self::new) doesn't compile for a `T` of more than 2 KiB. Data of a
/// fixed size up to about 4 KiB goes in a `Box`, as a `Value<Box<T>>`, whose
/// JSON is the `T`'s own. More than that, or data whose length changes, goes in
/// a `Vec`, which may be a field of `T`. serde builds a boxed `T` on the stack,
/// with more copies for each level of struct, before it moves it into the box.
/// It fills a `Vec` one element at a time.
///
/// Data that is read often and seldom edited goes in an `Arc`, which
/// [`get`](Self::get) shares in place of copying the data. A change through a
/// lock inside the value, as in a `Value<Arc<Mutex<T>>>`, is no write, so the
/// page doesn't show it, undo doesn't record it and the project doesn't save
/// it.
///
/// `T`'s `Clone`, and its `PartialEq` in
/// [`set_if_changed`](Self::set_if_changed), run under the value's lock, which
/// is not reentrant, so one that calls the same value deadlocks. Its `Drop`
/// runs after the unlock and may call it.
///
/// # Examples
///
/// ```
/// use hapto_params::{ParamSet, Value};
///
/// // A value belongs to a parameter set, so restores and undo see it.
/// let set = ParamSet::from_decls([])?;
/// let sample_path = Value::new(String::from("kick.wav"), &set);
///
/// sample_path.set(String::from("snare.wav"));
/// assert_eq!(sample_path.get(), "snare.wav");
/// assert_eq!(sample_path.changes(), 1);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// An edit of larger data, kept in a `Box` and in an `Arc`:
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
///
/// let steps = Value::new(Box::new([[0.0_f32; 32]; 32]), &set);
/// let mut edited = steps.get(); // copies the grid
/// edited[3][5] = 1.0;
/// steps.set(edited); // moves the pointer
///
/// let curve = Value::new(Arc::<[f32]>::from(vec![0.0; 10_000]), &set);
/// let mut edited = curve.get(); // shares the curve
/// Arc::make_mut(&mut edited)[5] = 1.0; // copies it, then edits the copy
/// curve.set(edited);
///
/// assert_eq!((steps.get()[3][5], curve.get()[5]), (1.0, 1.0));
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// # Panics
///
/// In a build with `debug_assertions`, each call that takes the value's lock
/// panics while the thread holds an [`audio_thread`] mark. Making and cloning
/// a value, [`changes`](Self::changes) and [`ptr_eq`](Self::ptr_eq) take
/// none.
#[derive(Debug)]
pub struct Value<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Clone for Value<T> {
    fn clone(&self) -> Self {
        Value {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T: Clone> Value<T> {
    /// Fails the build of [`new`](Self::new), and of a struct that derives
    /// `hapto_host::ValueFields`, for a `T` of more than 2 KiB.
    #[doc(hidden)]
    pub const FITS: () = assert!(
        size_of::<T>() <= SIZE_LIMIT,
        "a plain value of more than 2 KiB can't be made, because a build without optimisation \
         copies it through the stack at each write and each step of undo, so keep its data in a \
         `Box`, as a `Value<Box<T>>`, or in a `Vec` if it is more than about 4 KiB or its \
         length changes"
    );

    /// Creates a value holding `initial`, tied to `set` so restores and undo
    /// see it. [`Value`] shows one made and written.
    ///
    /// It doesn't compile for a `T` of more than 2 KiB, as [`Value`] says.
    pub fn new(initial: T, set: &ParamSet) -> Self {
        let () = Self::FITS;
        let clock = set.clock().reader();
        Value {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    value: initial,
                    origin: Origin::Restore,
                    gestures: 0,
                    tracked: false,
                    commits: VecDeque::new(),
                }),
                changes: AtomicU64::new(0),
                clock,
            }),
        }
    }

    /// Returns the value now.
    pub fn get(&self) -> T {
        self.shared.lock().value.clone()
    }

    /// Returns the change count, the value, and the origin of the write that
    /// stored it, from one lock, as a [`Reading`].
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Origin, ParamSet, Value};
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let name = Value::new(String::from("Init"), &set);
    ///
    /// // Before any write: the initial value, which counts as a restore's.
    /// let first = name.read();
    /// assert_eq!((first.changes, first.value.as_str(), first.origin), (0, "Init", Origin::Restore));
    ///
    /// name.set(String::from("Lead"));
    /// let second = name.read();
    /// assert_eq!((second.changes, second.value.as_str(), second.origin), (1, "Lead", Origin::User));
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn read(&self) -> Reading<T> {
        let state = self.shared.lock();
        // Every write moves the count under the lock, so the two agree here.
        Reading {
            changes: self.shared.changes.load(Ordering::Relaxed),
            value: state.value.clone(),
            origin: state.origin,
        }
    }

    /// Returns how many writes it has taken.
    pub fn changes(&self) -> u64 {
        self.shared.changes.load(Ordering::Acquire)
    }

    /// Writes `value` as the user or the plugin's own code: undo records it,
    /// unless a restore is applying, so a session participant's apply needs no
    /// other setter. [`Value`] shows it.
    pub fn set(&self, value: T) {
        self.store(value, Author::Own, self.shared.lock());
    }

    /// Writes `value` as [`set`](Self::set) does if it differs from the value
    /// held, and returns whether it did. A plugin that refreshes a value at
    /// each tick calls it, so that a page is sent only what changed.
    ///
    /// An equal value is no write. The change count and the
    /// [`Origin`] stay those of the write that stored the value, and undo
    /// records nothing. An open gesture doesn't take it, so a gesture whose
    /// writes are all equal records no step.
    ///
    /// The comparison and the write happen under one lock, so a write from
    /// another thread never lands between them. A value that isn't equal to
    /// itself, such as a NaN, is written at every call.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{ParamSet, Value};
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let status = Value::new(String::from("Idle"), &set);
    ///
    /// assert!(status.set_if_changed(String::from("Loading")));
    /// assert!(!status.set_if_changed(String::from("Loading")));
    /// assert_eq!(status.changes(), 1);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn set_if_changed(&self, value: T) -> bool
    where
        T: PartialEq,
    {
        let state = self.shared.lock();
        let differs = state.value != value;
        if differs {
            self.store(value, Author::Own, state);
        }
        differs
    }

    /// Writes `value` derived from a change with `origin`, which it passes on
    /// for the next derivation.
    ///
    /// Undo never records it: the source's own step covers it, and undoing the
    /// source derives it again, so one user action stays one step however many
    /// values follow it. A change that must undo with its source as one step, a
    /// selection clamped after a remove say, is a [`set`](Self::set) inside the
    /// source's transaction instead.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_params::{Origin, ParamSet, Value};
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let name = Value::new(String::from("Init"), &set);
    ///
    /// name.set(String::from("Lead"));
    /// assert_eq!(name.read().origin, Origin::User);
    /// name.set_from(String::from("Pad"), Origin::Host);
    /// assert_eq!(name.read().origin, Origin::Host);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    pub fn set_from(&self, value: T, origin: Origin) {
        self.store(value, Author::Derived(origin), self.shared.lock());
    }

    /// Opens a gesture, or joins the one open. Writes until the last token
    /// closes are one undo step at most. The token stays on the thread that
    /// made it. [`ValueGesture`] shows one.
    ///
    /// Undo and redo are refused while any plain value of the plugin has a
    /// token, even one that undo doesn't record. So a token that never drops
    /// refuses them for good.
    pub fn begin(&self) -> ValueGesture<T> {
        let mut state = self.shared.lock();
        state.gestures += 1;
        self.shared.clock.gesture_opened();
        ValueGesture {
            value: self.clone(),
            local: PhantomData,
        }
    }

    /// Returns whether a gesture is open.
    pub fn gesture_open(&self) -> bool {
        self.shared.lock().gestures > 0
    }

    /// Starts handing changes to a tracker: undo's enrollment. `None` when
    /// one already takes them, so a value is never recorded twice.
    #[doc(hidden)]
    pub fn take_tracker(&self) -> Option<Tracker<T>> {
        let mut state = self.shared.lock();
        if state.tracked {
            return None;
        }
        state.tracked = true;
        Some(Tracker {
            shared: Arc::downgrade(&self.shared),
        })
    }

    /// Returns whether `self` and `other` share one value, as [`Arc::ptr_eq`]
    /// does.
    pub fn ptr_eq(&self, other: &Value<T>) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }

    /// Returns the `RestoreClock` it was made with.
    #[doc(hidden)]
    pub fn clock(&self) -> &RestoreReader {
        &self.shared.clock
    }

    /// Stores `value`, and unlocks `state` before it drops what that replaces,
    /// since a `T`'s `Drop` may call this value.
    fn store(&self, value: T, author: Author, mut state: MutexGuard<'_, State<T>>) {
        let clock = &self.shared.clock;
        let (origin, recorded) = author.resolve(clock.applying());
        let old = mem::replace(&mut state.value, value);
        state.origin = origin;
        // A replay writes over whatever another thread wrote since the tick
        // began. Those changes would record on top of it and drop the redo, so
        // they go. An empty queue stays, with its room for the next write.
        let stale = (origin == Origin::Replay && !state.commits.is_empty())
            .then(|| mem::take(&mut state.commits));
        let released = if state.gestures > 0 {
            state.replaced_in_gesture(old, origin, clock)
        } else if state.tracked {
            state.replaced(old, recorded, clock)
        } else {
            (Some(old), After::Unwritten)
        };
        // The lock orders the writers, so the count needs no atomic add.
        let changes = self.shared.changes.load(Ordering::Relaxed) + 1;
        self.shared.changes.store(changes, Ordering::Release);
        drop(state);
        drop((stale, released));
    }

    fn close(&self) {
        let mut state = self.shared.lock();
        state.gestures -= 1;
        self.shared.clock.gesture_closed();
        if state.gestures > 0 {
            return;
        }
        // The close writes nothing. Whatever the value holds stands, a
        // restore or any other write that landed during the gesture
        // included. Enrolling the value in undo therefore never changes how it
        // behaves.
        if state.tracked {
            if let Some(last) = state.commits.back_mut()
                && let By::OpenGesture = last.by
            {
                last.by = By::Gesture(Place::now(&self.shared.clock));
            }
            return;
        }
        // The queue keeps its room, so the next gesture allocates nothing.
        let unrecorded = state.commits.pop_back();
        debug_assert!(
            state.commits.is_empty(),
            "an untracked value keeps one change"
        );
        drop(state);
        // After the unlock, since a `T`'s `Drop` may call this value.
        drop(unrecorded);
    }
}

/// An open gesture on a plain value. Dropping it closes it. It stays on the
/// thread that made it.
///
/// # Examples
///
/// ```
/// use hapto_params::Value;
/// # let set = hapto_params::ParamSet::from_decls([])?;
/// let name = Value::new(String::from("Init"), &set);
///
/// let drag = name.begin();
/// drag.set(String::from("Lead"));
/// assert!(name.gesture_open());
/// drop(drag); // closing writes nothing
/// assert_eq!(name.get(), "Lead");
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug)]
#[must_use = "a gesture closes as soon as it drops, so its writes would land outside it"]
pub struct ValueGesture<T: Clone> {
    value: Value<T>,
    local: PhantomData<*const ()>,
}

impl<T: Clone> ValueGesture<T> {
    /// Writes `value` inside the gesture, as [`Value::set`] does, so the
    /// writes until the gesture closes are one undo step at most.
    pub fn set(&self, value: T) {
        self.value.set(value);
    }
}

impl<T: Clone> Drop for ValueGesture<T> {
    fn drop(&mut self) {
        self.value.close();
    }
}

/// What undo enrolls: the changes of one [`Value`], in order.
///
/// It holds the value weakly, so it never keeps a value alive: once the
/// value's last handle drops, its pending changes drop with it and the tracker
/// takes nothing more. Dropping the tracker stops the changes.
#[doc(hidden)]
#[derive(Debug)]
pub struct Tracker<T> {
    shared: Weak<Shared<T>>,
}

impl<T: Clone> Tracker<T> {
    /// Returns whether it tracks `value`.
    pub fn tracks(&self, value: &Value<T>) -> bool {
        std::ptr::eq(self.shared.as_ptr(), Arc::as_ptr(&value.shared))
    }

    /// Returns whether the value still has a handle somewhere.
    pub fn alive(&self) -> bool {
        self.shared.strong_count() > 0
    }

    /// Takes every change since the last take, oldest first. Nothing once the
    /// value is gone.
    pub fn take(&self) -> Vec<Stamped<Commit<T>>> {
        std::iter::from_fn(|| self.take_before(u64::MAX)).collect()
    }

    /// Takes the oldest change if it is numbered before `cut`. A later one
    /// waits for a later tick, and so does an open gesture's. The queue is in
    /// number order, coalescing included.
    pub fn take_before(&self, cut: u64) -> Option<Stamped<Commit<T>>> {
        let shared = self.shared.upgrade()?;
        loop {
            let mut state = shared.lock();
            let oldest = state.commits.front()?;
            let Place { stamp, sequence } =
                oldest.by.place().filter(|place| place.sequence < cut)?;
            // A step owns both its values, so one that the next change or the
            // value still holds is cloned. That comes before the change is
            // taken, so a `Clone` that panics takes none.
            let held = match oldest.after {
                After::Next => {
                    let next = state.commits.get(1);
                    Some(next.map_or(&state.value, |next| &next.before).clone())
                }
                _ => None,
            };
            let Pending { before, after, .. } = state.commits.pop_front()?;
            // Before any drop, since a `T`'s `Drop` may call the value.
            drop(state);
            let after = match after {
                After::Replaced(after) => Some(after),
                _ => held,
            };
            // A gesture with no write of its own makes no step.
            if let Some(after) = after {
                return Some(Stamped {
                    stamp,
                    sequence,
                    commit: Commit { before, after },
                });
            }
        }
    }

    /// Returns the value, while it has a handle.
    pub fn upgrade(&self) -> Option<Value<T>> {
        self.shared.upgrade().map(|shared| Value { shared })
    }
}

impl<T> Drop for Tracker<T> {
    fn drop(&mut self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut state = shared.lock();
        state.tracked = false;
        // An open gesture's stays, for a tracker that starts before it closes.
        let closed = state
            .commits
            .partition_point(|change| change.by.place().is_some());
        let stale: Vec<_> = state.commits.drain(..closed).collect();
        drop(state);
        // After the unlock, since a `T`'s `Drop` may call this value.
        drop(stale);
    }
}
