//! Plain values: plugin state that is not a parameter, with gestures and
//! origins like a parameter's but no host.
//!
//! The value is kept in an `Arc`, and so is each value that a gesture or a
//! commit holds. A write's value goes into an `Arc` once, which the value, an
//! open gesture and the commit queue then share, so nothing here holds the
//! value inline in a struct that it moves.

mod refusals;

use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::by_value::ByValue;
use crate::origin::Author;
use crate::{Origin, ParamSet, Reading, RestoreReader, RestoreStamp, Stamped, audio_thread};

/// A change a [`Tracker`] hands on, in the order it happened.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq)]
pub enum Commit<T> {
    /// A write outside any gesture, or one inside a gesture that records
    /// nothing. Writes between two takes coalesce, the latest winning, when
    /// they agree on whether they record and carry the same stamp.
    Set {
        /// What it stored.
        value: T,
        /// Whether undo records it: true for a write through
        /// [`Value::set`]; false for a derived write, a replay, or any write
        /// made while a restore applies.
        recorded: bool,
    },
    /// A gesture that closed after a recorded write inside it.
    Gesture {
        /// The value when it opened, or the value a restore or a replay wrote
        /// during it.
        before: T,
        /// The last recorded write inside it, or derived from a user's or
        /// the plugin's own change during it.
        after: T,
    },
}

#[derive(Debug)]
struct State<T> {
    value: Arc<T>,
    origin: Origin,
    /// Open gesture tokens.
    gestures: u32,
    /// The open gesture's [`Commit::Gesture`] values so far.
    before: Option<Arc<T>>,
    after: Option<Arc<T>>,
    /// Whether a tracker takes commits; none queue otherwise.
    tracked: bool,
    commits: VecDeque<Stamped<Commit<Arc<T>>>>,
}

#[derive(Debug)]
struct Shared<T> {
    state: Mutex<State<T>>,
    changes: AtomicU64,
    /// Moves at every track and untrack, so a step from an old tracking
    /// replays as nothing.
    generation: AtomicU64,
    clock: RestoreReader,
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
/// Hapto keeps the value in an [`Arc`], which a write shares with an open
/// gesture and with undo. So once the value is in the `Arc`, nothing copies it
/// but [`get`](Self::get) and [`read`](Self::read), which return a copy, and
/// undoing a write moves a pointer. [`with`](Self::with) lends the value where
/// it is kept.
///
/// [`new`](Self::new), [`get`](Self::get), [`read`](Self::read),
/// [`set`](Self::set), [`set_if_changed`](Self::set_if_changed),
/// [`set_from`](Self::set_from) and [`ValueGesture::set`] take or return the
/// value itself. They don't compile for a value of more than 16 KiB, because a
/// build without optimisation copies it onto the stack, and a host may give
/// its threads little. To keep a larger value, keep its data in a `Box` or a
/// `Vec` inside the value, which every call takes. Or make it with
/// [`from_arc`](Self::from_arc), write it with [`set_arc`](Self::set_arc) and
/// read it with [`with`](Self::with), which saves the allocation of a `Box`
/// but has no form of `set_if_changed` or `set_from`.
///
/// serde builds a value on the stack as it decodes it, so a value that the
/// page writes or a project loads must fit there several times over. In a
/// debug build Hapto's decode holds three copies and a type's own
/// `Deserialize` adds its own, so a simple type takes about five, and a main
/// thread of 1 MiB overflows for a value of about 200 KB. An optimised build
/// holds up to about two copies, so plan for about 500 KB there, though the
/// optimiser often builds a simple type straight into the heap.
///
/// A `Value<T>` crosses threads only when `T` is `Send` and `Sync`, because
/// [`with`](Self::with) lends the value to several threads at once.
///
/// `T`'s `Clone` in [`get`](Self::get) and [`read`](Self::read), and its
/// `PartialEq` in [`set_if_changed`](Self::set_if_changed), run under the
/// value's lock, which is not reentrant, so one that calls the same value
/// deadlocks. Its `Drop` runs after the unlock and may call it.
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
    /// Creates a value holding `initial`, tied to `set` so restores and undo
    /// see it. [`Value`] shows one made and written.
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`Value`] says.
    /// [`from_arc`](Self::from_arc) makes one of any size.
    pub fn new(initial: T, set: &ParamSet) -> Self {
        let () = ByValue::<T>::PLAIN;
        Self::from_arc(Arc::new(initial), set)
    }

    /// Creates a value as [`new`](Self::new) does, but keeps the `Arc` that it
    /// is given, so the call puts none of the value on the stack, whatever its
    /// size.
    ///
    /// # Examples
    ///
    /// A table of 8,192 gains, 32 KiB, built on the heap, written as a new
    /// `Arc` and read where the value keeps it:
    ///
    /// ```
    /// use std::sync::Arc;
    ///
    /// use hapto_params::{ParamSet, Value};
    ///
    /// /// Returns 8,192 gains of `gain`, which are never on the stack.
    /// fn gains(gain: f32) -> Option<Arc<[f32; 8192]>> {
    ///     let gains: Arc<[f32]> = vec![gain; 8192].into();
    ///     gains.try_into().ok()
    /// }
    ///
    /// let set = ParamSet::from_decls([])?;
    /// let table = Value::from_arc(gains(1.0).ok_or("8,192 gains")?, &set);
    ///
    /// table.set_arc(gains(0.5).ok_or("8,192 gains")?);
    /// let total: f32 = table.with(|gains| gains.iter().sum());
    /// assert_eq!(total, 4096.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn from_arc(initial: Arc<T>, set: &ParamSet) -> Self {
        let clock = set.clock().reader();
        Value {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    value: initial,
                    origin: Origin::Restore,
                    gestures: 0,
                    before: None,
                    after: None,
                    tracked: false,
                    commits: VecDeque::new(),
                }),
                changes: AtomicU64::new(0),
                generation: AtomicU64::new(0),
                clock,
            }),
        }
    }

    /// Returns a copy of the value now.
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`Value`] says.
    /// [`with`](Self::with) reads one of any size.
    pub fn get(&self) -> T {
        let () = ByValue::<T>::PLAIN;
        T::clone(&self.shared.lock().value)
    }

    /// Calls `read` with the value now, where it is kept, and returns what
    /// `read` returns. [`from_arc`](Self::from_arc) shows one.
    ///
    /// The value's lock isn't held while `read` runs, so `read` may call any
    /// of this value's methods, a write included. A write while `read` runs
    /// stores a new value, and `read` goes on reading the one that it was
    /// lent. To pair the value with its change count, read
    /// [`changes`](Self::changes) first, so that the value is at least as new
    /// as the count.
    ///
    /// The value that `read` gets is the one that an open gesture and undo's
    /// steps share, so a type with interior mutability, such as one that
    /// holds a `Mutex` or an atomic, must not be changed through it. Such a
    /// change would reach undo's steps and move no change count. The `Arc`
    /// that `with` holds while `read` runs may become the value's last, so
    /// `T`'s `Drop` may run on this thread when `with` returns.
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        let value = Arc::clone(&self.shared.lock().value);
        read(&value)
    }

    /// Returns the change count, a copy of the value, and the origin of the
    /// write that stored it, from one lock, as a [`Reading`].
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`Value`] says.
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
        let () = ByValue::<T>::PLAIN;
        let state = self.shared.lock();
        // Every write moves the count after it unlocks, so under the lock the
        // value is at least as new as the count.
        Reading {
            changes: self.shared.changes.load(Ordering::Acquire),
            value: T::clone(&state.value),
            origin: state.origin,
        }
    }

    /// Returns what [`read`](Self::read) returns, with the value shared and
    /// not copied.
    #[doc(hidden)]
    pub fn read_shared(&self) -> Reading<Arc<T>> {
        let state = self.shared.lock();
        Reading {
            changes: self.shared.changes.load(Ordering::Acquire),
            value: Arc::clone(&state.value),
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
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`Value`] says.
    /// [`set_arc`](Self::set_arc) writes one of any size.
    pub fn set(&self, value: T) {
        let () = ByValue::<T>::PLAIN;
        self.write(Arc::new(value), Author::Own);
    }

    /// Writes the value that `value` holds, as [`set`](Self::set) does, and
    /// keeps that `Arc`, so the call puts none of the value on the stack,
    /// whatever its size. [`from_arc`](Self::from_arc) shows one.
    pub fn set_arc(&self, value: Arc<T>) {
        self.write(value, Author::Own);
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
    /// itself, such as a NaN, is written at every call. Only a value that
    /// differs is moved into a new `Arc`, so an equal value allocates nothing.
    ///
    /// It doesn't compile for a value of more than 16 KiB, which keeps its data
    /// in a `Box` or a `Vec` to use it, because no call compares a value by
    /// reference yet.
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
        let () = ByValue::<T>::PLAIN_WITHOUT_ARC;
        let (origin, recorded) = Author::Own.resolve(self.shared.clock.applying());
        let stamp = self.shared.clock.stamp();
        let state = self.shared.lock();
        let differs = *state.value != value;
        if !differs {
            return false;
        }
        self.store(state, Arc::new(value), origin, recorded, stamp);
        true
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
    /// It doesn't compile for a value of more than 16 KiB, which keeps its data
    /// in a `Box` or a `Vec` to use it, because no call writes a derived value
    /// by reference yet.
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
        let () = ByValue::<T>::PLAIN_WITHOUT_ARC;
        self.write(Arc::new(value), Author::Derived(origin));
    }

    /// Opens a gesture, or joins the one open. Writes until the last token
    /// closes are one undo step at most. The token stays on the thread that
    /// made it. [`ValueGesture`] shows one.
    pub fn begin(&self) -> ValueGesture<T> {
        let mut state = self.shared.lock();
        if state.gestures == 0 {
            // The last close took both, so these assignments drop nothing
            // under the lock.
            debug_assert!(state.before.is_none() && state.after.is_none());
            state.before = Some(Arc::clone(&state.value));
            state.after = None;
        }
        state.gestures = state.gestures.saturating_add(1);
        ValueGesture {
            value: self.clone(),
            local: PhantomData,
        }
    }

    /// Returns whether a gesture is open.
    pub fn gesture_open(&self) -> bool {
        self.shared.lock().gestures > 0
    }

    /// Starts handing commits to a tracker: undo's enrollment. `None` when
    /// one already takes them, so a value is never recorded twice.
    #[doc(hidden)]
    pub fn take_tracker(&self) -> Option<Tracker<T>> {
        let mut state = self.shared.lock();
        if state.tracked {
            return None;
        }
        state.tracked = true;
        state.commits.clear();
        let generation = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        Some(Tracker {
            shared: Arc::downgrade(&self.shared),
            generation,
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

    fn write(&self, value: Arc<T>, author: Author) {
        let (origin, recorded) = author.resolve(self.shared.clock.applying());
        let stamp = self.shared.clock.stamp();
        let state = self.shared.lock();
        self.store(state, value, origin, recorded, stamp);
    }

    /// Stores `value` under the lock that `state` holds, and unlocks.
    fn store(
        &self,
        mut state: MutexGuard<'_, State<T>>,
        value: Arc<T>,
        origin: Origin,
        recorded: bool,
        stamp: RestoreStamp,
    ) {
        // What the write replaces drops after the unlock, since a `T`'s
        // `Drop` may call this value.
        let mut gesture = (None, None);
        let mut coalesced = None;
        let old = std::mem::replace(&mut state.value, Arc::clone(&value));
        state.origin = origin;
        let stale = if origin == Origin::Replay {
            // A replay writes over whatever another thread wrote since the
            // tick began; those commits would record on top of it and drop
            // the redo, so they go.
            std::mem::take(&mut state.commits)
        } else {
            VecDeque::new()
        };
        if state.gestures > 0 && recorded {
            gesture.1 = state.after.replace(value);
        } else if state.gestures > 0 && matches!(origin, Origin::User | Origin::Program) {
            // Derived from the user's or the plugin's own change: part of the
            // gesture, its newest after-value, so a linked value echoing the
            // drag back keeps the drag.
            gesture.1 = state.after.replace(value);
        } else {
            if state.gestures > 0 && matches!(origin, Origin::Restore | Origin::Replay) {
                // A restore or a replay during a gesture: the gesture
                // records from the value it wrote, and the commit
                // below moves the baseline even if the gesture writes
                // nothing more. Host and learned writes leave the gesture's
                // before and after alone.
                gesture = (state.before.replace(Arc::clone(&value)), state.after.take());
            }
            if state.tracked {
                let sequence = self.shared.clock.sequence();
                match state.commits.back_mut() {
                    Some(Stamped {
                        stamp: then,
                        sequence: at,
                        commit:
                            Commit::Set {
                                value: last,
                                recorded: was,
                            },
                    }) if *was == recorded && *then == stamp => {
                        coalesced = Some(std::mem::replace(last, value));
                        *at = sequence;
                    }
                    _ => state.commits.push_back(Stamped {
                        stamp,
                        sequence,
                        commit: Commit::Set { value, recorded },
                    }),
                }
            }
        }
        drop(state);
        self.shared.changes.fetch_add(1, Ordering::Release);
        drop((old, stale, gesture, coalesced));
    }

    fn close(&self) {
        let mut state = self.shared.lock();
        if state.gestures == 0 {
            return;
        }
        state.gestures -= 1;
        if state.gestures > 0 {
            return;
        }
        // The close writes nothing. Whatever the value holds stands, a
        // restore or any other write that landed during the gesture
        // included. Enrolling the value in undo therefore never changes how it
        // behaves.
        let gesture = (state.before.take(), state.after.take());
        let unrecorded = match gesture {
            (Some(before), Some(after)) if state.tracked => {
                state.commits.push_back(Stamped {
                    stamp: self.shared.clock.stamp(),
                    sequence: self.shared.clock.sequence(),
                    commit: Commit::Gesture { before, after },
                });
                None
            }
            unrecorded => Some(unrecorded),
        };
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
    ///
    /// It doesn't compile for a value of more than 16 KiB, as [`Value`] says.
    /// [`Value::set_arc`] writes one of any size inside the gesture while it
    /// is open.
    pub fn set(&self, value: T) {
        let () = ByValue::<T>::PLAIN;
        self.value.write(Arc::new(value), Author::Own);
    }
}

impl<T: Clone> Drop for ValueGesture<T> {
    fn drop(&mut self) {
        self.value.close();
    }
}

/// What undo enrolls: the commits of one [`Value`], in order.
///
/// It holds the value weakly, so it never keeps a value alive: once the
/// value's last handle drops, its queued commits drop with it and the tracker
/// takes nothing more. Dropping the tracker stops the commits and makes every
/// [`TrackedRef`] from it replay as nothing.
#[doc(hidden)]
#[derive(Debug)]
pub struct Tracker<T> {
    shared: Weak<Shared<T>>,
    generation: u64,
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

    /// Returns whether a gesture is open on the value; false once it is gone.
    pub fn gesture_open(&self) -> bool {
        self.shared
            .upgrade()
            .is_some_and(|shared| shared.lock().gestures > 0)
    }

    /// Takes every commit since the last take, oldest first. Nothing once the
    /// value is gone. Each holds its value in an `Arc` that it shares with
    /// the value and the gesture that stored it, so taking it copies nothing.
    pub fn take(&self) -> Vec<Stamped<Commit<Arc<T>>>> {
        self.take_before(u64::MAX)
    }

    /// Takes the commits numbered before `cut`, oldest first; later ones wait
    /// for a later take. The queue is in number order, coalescing
    /// included, so this takes a prefix of it.
    pub fn take_before(&self, cut: u64) -> Vec<Stamped<Commit<Arc<T>>>> {
        let Some(shared) = self.shared.upgrade() else {
            return Vec::new();
        };
        let mut state = shared.lock();
        let end = state
            .commits
            .iter()
            .position(|commit| commit.sequence >= cut)
            .unwrap_or(state.commits.len());
        state.commits.drain(..end).collect()
    }

    /// Returns a handle a recorded step keeps: it replays while this tracker
    /// lives and the value does, and does nothing after.
    pub fn downgrade(&self) -> TrackedRef<T> {
        TrackedRef {
            shared: Weak::clone(&self.shared),
            generation: self.generation,
        }
    }
}

impl<T> Drop for Tracker<T> {
    fn drop(&mut self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut state = shared.lock();
        state.tracked = false;
        let stale = std::mem::take(&mut state.commits);
        drop(state);
        shared.generation.fetch_add(1, Ordering::AcqRel);
        // After the unlock, since a `T`'s `Drop` may call this value.
        drop(stale);
    }
}

/// A recorded step's handle to a tracked [`Value`].
#[doc(hidden)]
#[derive(Debug)]
pub struct TrackedRef<T> {
    shared: Weak<Shared<T>>,
    generation: u64,
}

impl<T: Clone> TrackedRef<T> {
    /// Writes the value in `value` as a replay: it moves the value and
    /// records nothing. Does nothing once the value is dropped or no longer
    /// tracked by the tracker this came from. Returns whether it wrote.
    pub fn replay(&self, value: Arc<T>) -> bool {
        let Some(shared) = self.shared.upgrade() else {
            return false;
        };
        if shared.generation.load(Ordering::Acquire) != self.generation {
            return false;
        }
        Value { shared }.write(value, Author::Derived(Origin::Replay));
        true
    }
}
