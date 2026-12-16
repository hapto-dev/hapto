//! Mcoded7, which carries 8-bit data in the 7-bit bytes of a SysEx (the
//! common rules for Property Exchange, section 6.1.7).
//!
//! Each group of up to seven bytes goes out as one byte of their top bits,
//! the first byte's in bit 6, and then their low seven bits each. Neither
//! direction allocates.
//!
//! # Examples
//!
//! ```
//! use hapto_ci::property::mcoded7;
//!
//! let mut sent = Vec::new();
//! mcoded7::encode(&[0x80, 0x01, 0xFF], &mut sent);
//! assert_eq!(sent, [0b0101_0000, 0x00, 0x01, 0x7F]);
//! let mut back = Vec::new();
//! mcoded7::decode(&sent, &mut back)?;
//! assert_eq!(back, [0x80, 0x01, 0xFF]);
//! # Ok::<(), mcoded7::DecodeError>(())
//! ```

use core::fmt;

/// Why bytes aren't Mcoded7.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::mcoded7::{self, DecodeError};
///
/// // A whole group of eight bytes, then a byte of top bits with no data.
/// assert_eq!(mcoded7::decode(&[0; 9], &mut Vec::new()), Err(DecodeError::Truncated));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeError {
    /// A byte has its top bit set, which no SysEx data byte may.
    NotSevenBit,
    /// The last group has its byte of top bits and no data.
    Truncated,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DecodeError::NotSevenBit => "a byte has its top bit set",
            DecodeError::Truncated => "the last group has no data",
        })
    }
}

impl core::error::Error for DecodeError {}

/// Returns how many bytes [`encode`] writes for `len` bytes.
///
/// # Examples
///
/// ```
/// assert_eq!(hapto_ci::property::mcoded7::encoded_len(15), 18);
/// ```
#[must_use]
pub const fn encoded_len(len: usize) -> usize {
    len.saturating_add(len.div_ceil(7))
}

/// Writes `data` as Mcoded7 into `out`.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::mcoded7;
///
/// let mut sent = Vec::new();
/// mcoded7::encode(&[0xF0; 8], &mut sent);
/// assert_eq!(sent.len(), mcoded7::encoded_len(8));
/// assert!(sent.is_ascii());
/// ```
pub fn encode(data: &[u8], out: &mut impl Extend<u8>) {
    for group in data.chunks(7) {
        let tops = group
            .iter()
            .zip((0..7).rev())
            .fold(0_u8, |tops, (&byte, bit)| tops | (byte >> 7) << bit);
        out.extend(core::iter::once(tops));
        out.extend(group.iter().map(|&byte| byte & 0x7F));
    }
}

/// Writes the bytes that the Mcoded7 `encoded` carries into `out`.
///
/// A top bit for a byte that a short last group doesn't carry is ignored.
///
/// # Examples
///
/// A device reads 8-bit data that came as Mcoded7 into a buffer of its own:
///
/// ```
/// use hapto_ci::property::mcoded7;
///
/// let wire = [0b0110_0000, 0x7F, 0x00, 0x05];
/// let mut data = Vec::with_capacity(3);
/// mcoded7::decode(&wire, &mut data)?;
/// assert_eq!(data, [0xFF, 0x80, 0x05]);
/// # Ok::<(), mcoded7::DecodeError>(())
/// ```
///
/// # Errors
///
/// [`DecodeError::NotSevenBit`] when a byte has its top bit set, and
/// [`DecodeError::Truncated`] when the last group has no data. `out` may
/// hold the groups before the error.
pub fn decode(encoded: &[u8], out: &mut impl Extend<u8>) -> Result<(), DecodeError> {
    if !encoded.is_ascii() {
        return Err(DecodeError::NotSevenBit);
    }
    for group in encoded.chunks(8) {
        let Some((&tops, bytes)) = group.split_first().filter(|(_, bytes)| !bytes.is_empty())
        else {
            return Err(DecodeError::Truncated);
        };
        out.extend(
            bytes
                .iter()
                .zip((0..7).rev())
                .map(|(&byte, bit)| byte | (tops >> bit & 1) << 7),
        );
    }
    Ok(())
}
