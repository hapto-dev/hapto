//! The encodings of Property Exchange's data (the common rules for Property
//! Exchange, sections 6.1.6 and 6.2).

use alloc::vec::Vec;
use core::fmt;

use miniz_oxide::inflate::TINFLStatus;

use super::mcoded7;

/// How property data is carried in a SysEx's 7-bit bytes (the common rules
/// for Property Exchange, Table 12).
///
/// # Examples
///
/// A device inflates zlib data that an initiator sent, up to 64 KiB:
///
/// ```
/// use hapto_ci::property::Encoding;
///
/// let json = br#"[{"title":"Channel 1","channel":1}]"#;
/// let sent = Encoding::ZlibMcoded7.encode(json);
/// assert!(sent.is_ascii());
/// assert_eq!(Encoding::ZlibMcoded7.decode(&sent, 64 * 1024)?, json);
/// # Ok::<(), hapto_ci::property::DataError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Encoding {
    /// As it is, which the data's bytes must already fit, as JSON's do.
    #[default]
    Ascii,
    /// 8-bit data in 7-bit bytes, as [`mcoded7`] writes it.
    Mcoded7,
    /// Compressed with zlib (RFC 1950), then in Mcoded7.
    ZlibMcoded7,
}

impl Encoding {
    /// Returns the encoding's name in a header and in a `ResourceList`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Encoding::Ascii => "ASCII",
            Encoding::Mcoded7 => "Mcoded7",
            Encoding::ZlibMcoded7 => "zlib+Mcoded7",
        }
    }

    /// Returns the encoding that `name` names, or `None` for one that the
    /// common rules don't define.
    ///
    /// Case doesn't matter, because the common rules spell Mcoded7 two ways.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Encoding> {
        [Encoding::Ascii, Encoding::Mcoded7, Encoding::ZlibMcoded7]
            .into_iter()
            .find(|encoding| encoding.as_str().eq_ignore_ascii_case(name))
    }

    /// Returns `data` encoded for the wire.
    ///
    /// [`Encoding::Ascii`] returns the bytes as they are, which must already
    /// be 7-bit.
    #[must_use]
    pub fn encode(self, data: &[u8]) -> Vec<u8> {
        match self {
            Encoding::Ascii => data.to_vec(),
            Encoding::Mcoded7 => {
                let mut out = Vec::with_capacity(mcoded7::encoded_len(data.len()));
                mcoded7::encode(data, &mut out);
                out
            }
            Encoding::ZlibMcoded7 => {
                let compressed = miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
                Encoding::Mcoded7.encode(&compressed)
            }
        }
    }

    /// Returns the data that `wire` carries, refusing to inflate more than
    /// `cap` bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::property::{DataError, Encoding};
    ///
    /// // A kilobyte of zeros compresses to a few bytes, which a cap of 100
    /// // bytes refuses to inflate.
    /// let sent = Encoding::ZlibMcoded7.encode(&[0; 1024]);
    /// assert!(sent.len() < 100);
    /// assert_eq!(Encoding::ZlibMcoded7.decode(&sent, 100), Err(DataError::TooLarge));
    /// ```
    ///
    /// # Errors
    ///
    /// [`DataError::NotSevenBit`] when a byte of the wire has its top bit
    /// set, [`DataError::Mcoded7`] when the wire isn't Mcoded7, and
    /// [`DataError::Zlib`] when what it carries isn't zlib. Data of more than
    /// `cap` bytes is [`DataError::TooLarge`], whatever its encoding.
    pub fn decode(self, wire: &[u8], cap: usize) -> Result<Vec<u8>, DataError> {
        if !wire.is_ascii() {
            return Err(DataError::NotSevenBit);
        }
        let data = match self {
            Encoding::Ascii => wire.to_vec(),
            Encoding::Mcoded7 => {
                let mut out = Vec::with_capacity(wire.len());
                mcoded7::decode(wire, &mut out).map_err(|_| DataError::Mcoded7)?;
                out
            }
            Encoding::ZlibMcoded7 => {
                let compressed = Encoding::Mcoded7.decode(wire, usize::MAX)?;
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, cap).map_err(
                    |error| match error.status {
                        TINFLStatus::HasMoreOutput => DataError::TooLarge,
                        _ => DataError::Zlib,
                    },
                )?
            }
        };
        if data.len() > cap {
            return Err(DataError::TooLarge);
        }
        Ok(data)
    }
}

/// Why property data can't be decoded.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::{DataError, Encoding};
///
/// // Mcoded7 of bytes that aren't zlib.
/// let sent = Encoding::Mcoded7.encode(b"not zlib");
/// assert_eq!(Encoding::ZlibMcoded7.decode(&sent, 1024), Err(DataError::Zlib));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DataError {
    /// A byte has its top bit set, which no SysEx data byte may.
    NotSevenBit,
    /// The bytes aren't Mcoded7.
    Mcoded7,
    /// The bytes aren't zlib.
    Zlib,
    /// The data is larger than the cap.
    TooLarge,
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DataError::NotSevenBit => "a byte has its top bit set",
            DataError::Mcoded7 => "the data isn't Mcoded7",
            DataError::Zlib => "the data isn't zlib",
            DataError::TooLarge => "the data is larger than the cap",
        })
    }
}

impl core::error::Error for DataError {}
