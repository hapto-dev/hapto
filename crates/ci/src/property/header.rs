//! A Property Exchange message's header: a line of JSON in its first chunk
//! (the common rules for Property Exchange, sections 7 and 11.1).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use serde_json::{Map, Value};

use super::Encoding;

/// What a Subscription message does (the common rules for Property
/// Exchange, Table 39).
///
/// # Examples
///
/// ```
/// use hapto_ci::property::Command;
///
/// assert_eq!(Command::Notify.as_str(), "notify");
/// assert_eq!(Command::from_name("end"), Some(Command::End));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Command {
    /// The initiator starts a subscription to a resource.
    Start,
    /// The responder sends the part of the data that changed.
    Partial,
    /// The responder sends the whole data.
    Full,
    /// The responder asks the initiator to get the data again.
    Notify,
    /// Either side ends the subscription.
    End,
}

impl Command {
    /// Returns the command's name in a header.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Command::Start => "start",
            Command::Partial => "partial",
            Command::Full => "full",
            Command::Notify => "notify",
            Command::End => "end",
        }
    }

    /// Returns the command that a header names, or `None` for a name that
    /// the common rules don't define.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Command> {
        [
            Command::Start,
            Command::Partial,
            Command::Full,
            Command::Notify,
            Command::End,
        ]
        .into_iter()
        .find(|command| command.as_str() == name)
    }
}

/// Why a header can't be read.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::{Header, HeaderError};
///
/// assert_eq!(Header::read(br#"{"resource":7}"#), Err(HeaderError::Field("resource")));
/// assert_eq!(Header::read(br#"["DeviceInfo"]"#), Err(HeaderError::NotObject));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HeaderError {
    /// It isn't JSON.
    Json,
    /// It's JSON, but not an object.
    NotObject,
    /// The property with this key has a value of the wrong type or range.
    Field(&'static str),
    /// `mutualEncoding` names an encoding that the common rules don't
    /// define.
    Encoding,
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HeaderError::Json => f.write_str("the header isn't JSON"),
            HeaderError::NotObject => f.write_str("the header isn't a JSON object"),
            HeaderError::Field(key) => {
                write!(
                    f,
                    "the header's {key} has a value of the wrong type or range"
                )
            }
            HeaderError::Encoding => f.write_str("the header names an unknown encoding"),
        }
    }
}

impl core::error::Error for HeaderError {}

/// The header of a Property Exchange message, the line of JSON that its
/// first chunk carries.
///
/// A request names its resource first, a reply its status, and a
/// Subscription message its command, and [`Header::write`] writes them in
/// that order, on one line without whitespace. Each other property is
/// written only when it's set. [`Header::read`] ignores a property that it
/// doesn't know, such as a manufacturer's `x-` property.
///
/// # Examples
///
/// ```
/// use hapto_ci::property::{Encoding, Header, status};
///
/// let mut get = Header::request("ChannelList");
/// get.mutual_encoding = Some(Encoding::ZlibMcoded7);
/// let mut line = Vec::new();
/// get.write(&mut line);
/// assert_eq!(line, br#"{"resource":"ChannelList","mutualEncoding":"zlib+Mcoded7"}"#);
///
/// let reply = Header::read(br#"{"status":404,"message":"No such resource"}"#)?;
/// assert_eq!(reply.status, Some(status::NOT_FOUND));
/// # Ok::<(), hapto_ci::property::HeaderError>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Header {
    /// A Subscription message's command.
    pub command: Option<Command>,
    /// A reply's status, one of [`status`](super::status)'s codes.
    pub status: Option<u16>,
    /// The resource that a request names.
    pub resource: Option<String>,
    /// The entry of the resource that a request selects.
    pub res_id: Option<String>,
    /// The subscription that a Subscription message or its reply is about.
    pub subscribe_id: Option<String>,
    /// A reply's text for a person, which says why its status was given.
    pub message: Option<String>,
    /// The encoding of the property data, which a reply to a Get repeats
    /// from its request.
    pub mutual_encoding: Option<Encoding>,
    /// Whether a Set changes part of the resource, with its data's keys as
    /// JSON Pointers.
    pub set_partial: bool,
    /// The first entry of a list resource that a Get asks for, from 0.
    pub offset: Option<u32>,
    /// The most entries of a list resource that a Get asks for.
    pub limit: Option<u32>,
    /// How many entries a list resource has, in a reply to a Get that pages
    /// through it.
    pub total_count: Option<u32>,
    /// How many seconds the initiator may keep a reply.
    pub cache_time: Option<u32>,
    /// Whether the transaction uses flow control, an ACK after each chunk.
    pub flow_control: bool,
    /// The media type of property data that isn't JSON.
    pub media_type: Option<String>,
}

impl Header {
    /// Returns the header of a request for `resource`.
    #[must_use]
    pub fn request(resource: &str) -> Header {
        Header {
            resource: Some(resource.into()),
            ..Header::default()
        }
    }

    /// Returns the header of a reply with `status`.
    #[must_use]
    pub fn reply(status: u16) -> Header {
        Header {
            status: Some(status),
            ..Header::default()
        }
    }

    /// Returns the header of a Subscription message with `command`.
    #[must_use]
    pub fn subscription(command: Command) -> Header {
        Header {
            command: Some(command),
            ..Header::default()
        }
    }

    /// Reads a header from its JSON.
    ///
    /// The JSON may be any valid JSON object, so that a responder can reply
    /// to a header that breaks the common rules' stricter format, such as
    /// one with spaces between its properties.
    ///
    /// # Errors
    ///
    /// [`HeaderError::Json`] when `json` isn't JSON, and
    /// [`HeaderError::NotObject`] when it isn't an object.
    /// [`HeaderError::Field`] names the first known property whose value has
    /// the wrong type, such as a `status` that isn't an integer, and
    /// [`HeaderError::Encoding`] is an unknown `mutualEncoding`.
    pub fn read(json: &[u8]) -> Result<Header, HeaderError> {
        let value: Value = serde_json::from_slice(json).map_err(|_| HeaderError::Json)?;
        let Value::Object(fields) = value else {
            return Err(HeaderError::NotObject);
        };
        let command = match string(&fields, "command")? {
            Some(name) => Some(Command::from_name(&name).ok_or(HeaderError::Field("command"))?),
            None => None,
        };
        let mutual_encoding = match string(&fields, "mutualEncoding")? {
            Some(name) => Some(Encoding::from_name(&name).ok_or(HeaderError::Encoding)?),
            None => None,
        };
        let status = number(&fields, "status")?
            .map(|status| u16::try_from(status).map_err(|_| HeaderError::Field("status")))
            .transpose()?;
        Ok(Header {
            command,
            status,
            resource: string(&fields, "resource")?,
            res_id: string(&fields, "resId")?,
            subscribe_id: string(&fields, "subscribeId")?,
            message: string(&fields, "message")?,
            mutual_encoding,
            set_partial: flag(&fields, "setPartial")?,
            offset: number(&fields, "offset")?,
            limit: number(&fields, "limit")?,
            total_count: number(&fields, "totalCount")?,
            cache_time: number(&fields, "cacheTime")?,
            flow_control: flag(&fields, "flowControl")?,
            media_type: string(&fields, "mediaType")?,
        })
    }

    /// Writes the header as JSON on one line into `out`.
    ///
    /// The command, the status or the resource comes first, as the common
    /// rules ask of a Subscription message, a reply and a request. Each
    /// character that isn't 7-bit ASCII is written as a `\u` escape, as
    /// those rules ask, so the line fits a SysEx.
    pub fn write(&self, out: &mut Vec<u8>) {
        let mut line = Line { out, first: true };
        if let Some(command) = self.command {
            line.string("command", command.as_str());
        }
        if let Some(status) = self.status {
            line.number("status", u32::from(status));
        }
        line.maybe_string("resource", self.resource.as_deref());
        line.maybe_string("resId", self.res_id.as_deref());
        line.maybe_string("subscribeId", self.subscribe_id.as_deref());
        line.maybe_string("message", self.message.as_deref());
        line.maybe_string("mutualEncoding", self.mutual_encoding.map(Encoding::as_str));
        if self.set_partial {
            line.key("setPartial");
            line.out.extend_from_slice(b"true");
        }
        for (key, value) in [
            ("offset", self.offset),
            ("limit", self.limit),
            ("totalCount", self.total_count),
            ("cacheTime", self.cache_time),
        ] {
            if let Some(value) = value {
                line.number(key, value);
            }
        }
        if self.flow_control {
            line.key("flowControl");
            line.out.extend_from_slice(b"true");
        }
        line.maybe_string("mediaType", self.media_type.as_deref());
        if line.first {
            line.out.push(b'{');
        }
        line.out.push(b'}');
    }
}

/// A header's JSON as it's written.
struct Line<'o> {
    out: &'o mut Vec<u8>,
    /// Whether no property has been written yet.
    first: bool,
}

impl Line<'_> {
    /// Writes the separator before a property, and its key.
    fn key(&mut self, key: &str) {
        self.out.push(if self.first { b'{' } else { b',' });
        self.first = false;
        write_string(self.out, key);
        self.out.push(b':');
    }

    fn string(&mut self, key: &str, value: &str) {
        self.key(key);
        write_string(self.out, value);
    }

    fn maybe_string(&mut self, key: &str, value: Option<&str>) {
        if let Some(value) = value {
            self.string(key, value);
        }
    }

    fn number(&mut self, key: &str, value: u32) {
        self.key(key);
        write_json(self.out, &Value::from(value));
    }
}

/// Writes `text` as a JSON string of 7-bit ASCII, each other character as a
/// `\u` escape, two for a character past the Basic Multilingual Plane (the
/// common rules for Property Exchange, section 6.1.1).
pub(crate) fn write_string(out: &mut Vec<u8>, text: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out.push(b'"');
    for character in text.chars() {
        match character {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            ' '..='~' => out.extend(u8::try_from(character)),
            _ => {
                let mut units = [0; 2];
                for unit in character.encode_utf16(&mut units) {
                    out.extend_from_slice(b"\\u");
                    for shift in [12, 8, 4, 0] {
                        out.extend(HEX.get(usize::from(*unit >> shift & 0xF)));
                    }
                }
            }
        }
    }
    out.push(b'"');
}

/// Writes `value` as JSON of 7-bit ASCII on one line, each character of a
/// string that isn't printable ASCII as a `\u` escape.
pub(crate) fn write_json(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_json(out, item);
            }
            out.push(b']');
        }
        Value::Object(fields) => {
            out.push(b'{');
            for (index, (key, item)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_string(out, key);
                out.push(b':');
                write_json(out, item);
            }
            out.push(b'}');
        }
        // serde_json writes null, booleans and numbers in ASCII.
        other => {
            if let Ok(text) = serde_json::to_vec(other) {
                out.extend_from_slice(&text);
            }
        }
    }
}

/// Returns the string at `key`, or `None` when there is no such property.
fn string(fields: &Map<String, Value>, key: &'static str) -> Result<Option<String>, HeaderError> {
    match fields.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(HeaderError::Field(key)),
    }
}

/// Returns the integer at `key`, from 0 to `u32::MAX`, or `None` when there
/// is no such property.
fn number(fields: &Map<String, Value>, key: &'static str) -> Result<Option<u32>, HeaderError> {
    match fields.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .map(Some)
            .ok_or(HeaderError::Field(key)),
    }
}

/// Returns the boolean at `key`, or `false` when there is no such property.
fn flag(fields: &Map<String, Value>, key: &'static str) -> Result<bool, HeaderError> {
    match fields.get(key) {
        None => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(HeaderError::Field(key)),
    }
}
