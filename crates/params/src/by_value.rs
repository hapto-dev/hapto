//! The limit on the size of a page value that a call takes or returns by
//! value, which live values and plain values share.

use std::marker::PhantomData;

/// The size in bytes of the largest value that a call takes or returns by
/// value.
pub(crate) const BY_VALUE_LIMIT: usize = 16 << 10;

/// A compile-time check of `T`'s size, which each call that takes or returns
/// a `T` by value names.
pub(crate) struct ByValue<T>(PhantomData<T>);

impl<T> ByValue<T> {
    /// Fails the build of a live value's call that names it for a `T` of more
    /// than [`BY_VALUE_LIMIT`]. In a build without optimisation, the caller
    /// of such a call holds a copy of the value on the stack, and `merge`'s
    /// frame holds four more before its closure runs.
    pub(crate) const LIVE: () = assert!(
        size_of::<T>() <= BY_VALUE_LIMIT,
        "a live value of more than 16 KiB can't be taken or returned by value, because that \
         copies it through the stack, so make it with `LiveValue::from_ref`, read it with \
         `LiveValue::with` and write it with `LiveWriter::write_with`"
    );

    /// Fails the build as [`LIVE`](Self::LIVE) does, for the calls that
    /// combine a value with the last one written. They have no form by
    /// reference yet, so the message names none.
    pub(crate) const LIVE_MERGE: () = assert!(
        size_of::<T>() <= BY_VALUE_LIMIT,
        "a live value of more than 16 KiB can't be merged, because `LiveWriter::merge` and \
         `LiveWriter::write_max` take it by value, which copies it through the stack, and no \
         call merges such a value in place yet"
    );

    /// Fails the build of a plain value's call that names it for a `T` of
    /// more than [`BY_VALUE_LIMIT`]. In a build without optimisation, the
    /// caller of such a call holds a copy of the value on the stack, and the
    /// call's own frames hold up to two more.
    pub(crate) const PLAIN: () = assert!(
        size_of::<T>() <= BY_VALUE_LIMIT,
        "a plain value of more than 16 KiB can't be taken or returned by value, because that \
         copies it through the stack, so keep its data in a `Box` or a `Vec` inside the value, \
         which every call takes, or make it with `Value::from_arc`, read it with `Value::with` \
         and write it with `Value::set_arc`"
    );

    /// Fails the build as [`PLAIN`](Self::PLAIN) does, for the calls that
    /// compare a value or write it as derived. They have no form that takes
    /// an `Arc`, and `Value::set_arc` writes as the user and never compares,
    /// so the message names none.
    pub(crate) const PLAIN_WITHOUT_ARC: () = assert!(
        size_of::<T>() <= BY_VALUE_LIMIT,
        "a plain value of more than 16 KiB can't be passed to `Value::set_if_changed` or \
         `Value::set_from`, because they take it by value, which copies it through the stack, \
         and no call does either by reference yet, so keep its data in a `Box` or a `Vec` \
         inside the value"
    );
}
