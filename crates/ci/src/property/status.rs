//! The status codes of a Property Exchange reply's header (the common rules
//! for Property Exchange, Table 15), which MIDI-CI forbids any other code
//! than.
//!
//! The hundreds group them, as HTTP's do. `200` to `299` are successes, `300`
//! to `399` failures that sending the request again may fix, `400` to `499`
//! failures that it won't fix, and `500` a failure of the device.
//!
//! # Examples
//!
//! ```
//! use hapto_ci::property::status;
//!
//! assert!(status::is_defined(status::NOT_FOUND));
//! assert!(!status::is_defined(418));
//! ```

/// The request succeeded.
pub const OK: u16 = 200;
/// A Set was accepted, but the device can't promise its result.
pub const ACCEPTED: u16 = 201;
/// The resource is unavailable now, or an error occurred.
pub const UNAVAILABLE: u16 = 341;
/// The data was bad or ended early, such as when a chunk was lost.
pub const BAD_DATA: u16 = 342;
/// The device can't take another request now.
pub const TOO_MANY_REQUESTS: u16 = 343;
/// The request isn't correct.
pub const BAD_REQUEST: u16 = 400;
/// The reply isn't available to this initiator, such as for copyrighted
/// data.
pub const FORBIDDEN: u16 = 403;
/// The device has no such resource.
pub const NOT_FOUND: u16 = 404;
/// The resource doesn't allow the request, such as a Set of one that can
/// only be read.
pub const NOT_ALLOWED: u16 = 405;
/// The resource doesn't support flow control.
pub const FLOW_CONTROL_NOT_SUPPORTED: u16 = 406;
/// The resource needs flow control.
pub const FLOW_CONTROL_REQUIRED: u16 = 407;
/// The data is larger than the device takes.
pub const PAYLOAD_TOO_LARGE: u16 = 413;
/// The device doesn't support the media type or the encoding.
pub const UNSUPPORTED_ENCODING: u16 = 415;
/// The data is of a version that the device can't read.
pub const INVALID_VERSION: u16 = 445;
/// A significant failure occurred on the device.
pub const INTERNAL_ERROR: u16 = 500;

/// The codes that a reply may carry, in order.
const DEFINED: [u16; 15] = [
    OK,
    ACCEPTED,
    UNAVAILABLE,
    BAD_DATA,
    TOO_MANY_REQUESTS,
    BAD_REQUEST,
    FORBIDDEN,
    NOT_FOUND,
    NOT_ALLOWED,
    FLOW_CONTROL_NOT_SUPPORTED,
    FLOW_CONTROL_REQUIRED,
    PAYLOAD_TOO_LARGE,
    UNSUPPORTED_ENCODING,
    INVALID_VERSION,
    INTERNAL_ERROR,
];

/// Returns whether a reply may carry `status`.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::{Header, status};
///
/// let reply = Header::read(br#"{"status":299}"#)?;
/// assert!(!reply.status.is_some_and(status::is_defined));
/// # Ok::<(), hapto_ci::property::HeaderError>(())
/// ```
#[must_use]
pub fn is_defined(status: u16) -> bool {
    DEFINED.contains(&status)
}

/// Returns whether `status` is a success, `200` to `299`.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::status;
///
/// assert!(status::is_success(status::ACCEPTED));
/// assert!(!status::is_success(status::NOT_ALLOWED));
/// ```
#[must_use]
pub fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
}
