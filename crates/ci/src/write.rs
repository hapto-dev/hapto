//! Writing a message's bytes.
//!
//! A message is emitted twice through a [`Sink`]: first into a [`Check`],
//! which counts its bytes and finds the first field that can't be written,
//! then, if none, into the caller's buffer. So a message that can't be
//! written leaves nothing half written.

use crate::read::{MIDI_CI, RESERVED_VERSION_BITS, UNIVERSAL};
use crate::{
    Acknowledgement, Body, Discovery, Message, ProfileId, ProfileIds, PropertyCapabilities,
    PropertyChunk, ReportKinds, WriteError,
};

/// Where a message's bytes go.
trait Sink {
    /// Takes the next byte.
    fn put(&mut self, byte: u8);

    /// Notes that the message can't be written.
    fn fail(&mut self, error: WriteError);
}

/// Counts a message's bytes and keeps the first reason it can't be written.
struct Check {
    len: usize,
    error: Option<WriteError>,
}

impl Sink for Check {
    fn put(&mut self, byte: u8) {
        if byte > 0x7F {
            self.fail(WriteError::NotSevenBit);
        }
        self.len = self.len.saturating_add(1);
    }

    fn fail(&mut self, error: WriteError) {
        self.error.get_or_insert(error);
    }
}

/// The caller's buffer, which takes a message that [`Check`] passed.
struct Out<'o, E>(&'o mut E);

impl<E: Extend<u8>> Sink for Out<'_, E> {
    fn put(&mut self, byte: u8) {
        self.0.extend(core::iter::once(byte));
    }

    fn fail(&mut self, _: WriteError) {}
}

impl Message<'_> {
    /// Writes the message's bytes into `out`, without the SysEx's `F0` and
    /// `F7`.
    ///
    /// A field that MIDI-CI version 2 added is written only into a message of
    /// version 2 or later. `out` is a `Vec<u8>` or any other collection of
    /// bytes, and it gets nothing when the message can't be written.
    ///
    /// # Errors
    ///
    /// [`WriteError`] says which field can't be written: a byte with its top
    /// bit set, a value or a length wider than its field, a channel past 15,
    /// or a version that sets a reserved bit.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, Body, Message, Muid};
    ///
    /// let piano = Muid::new(0x0654321).ok_or("past 28 bits")?;
    /// let gone = Message::new(0, Address::FunctionBlock, piano, Muid::BROADCAST, Body::InvalidateMuid { target: piano });
    /// let mut bytes = Vec::new();
    /// gone.write(&mut bytes)?;
    /// assert_eq!(bytes.len(), gone.wire_len()?);
    /// assert_eq!(&bytes[13..], &piano.to_bytes());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn write(&self, out: &mut impl Extend<u8>) -> Result<(), WriteError> {
        self.wire_len()?;
        self.emit(&mut Out(out));
        Ok(())
    }

    /// Returns how many bytes [`Message::write`] writes, without the SysEx's
    /// `F0` and `F7`, which a sender compares with the receiver's largest
    /// SysEx.
    ///
    /// # Errors
    ///
    /// The [`WriteError`] that [`Message::write`] would return.
    pub fn wire_len(&self) -> Result<usize, WriteError> {
        let mut check = Check {
            len: 0,
            error: None,
        };
        self.emit(&mut check);
        match check.error {
            Some(error) => Err(error),
            None => Ok(check.len),
        }
    }

    /// Emits the message's bytes into `sink`.
    fn emit(&self, sink: &mut impl Sink) {
        sink.put(UNIVERSAL);
        match self.address.to_byte() {
            Some(byte) => sink.put(byte),
            None => sink.fail(WriteError::Address),
        }
        sink.put(MIDI_CI);
        sink.put(self.body.sub_id());
        if self.version & RESERVED_VERSION_BITS != 0 {
            sink.fail(WriteError::Version);
        }
        sink.put(self.version);
        bytes(sink, &self.source.to_bytes());
        bytes(sink, &self.destination.to_bytes());
        let v2 = self.version >= 2;
        match &self.body {
            Body::Discovery(device) => discovery(sink, device, v2),
            Body::DiscoveryReply {
                device,
                function_block,
            } => {
                discovery(sink, device, v2);
                if v2 {
                    sink.put(function_block.unwrap_or(0x7F));
                }
            }
            Body::EndpointInquiry { status } => sink.put(*status),
            Body::EndpointReply { status, data } => {
                sink.put(*status);
                slice14(sink, data);
            }
            Body::Ack(acknowledgement) => ack(sink, acknowledgement),
            Body::InvalidateMuid { target } => bytes(sink, &target.to_bytes()),
            // A version 1 NAK has no fields.
            Body::Nak(acknowledgement) if v2 => ack(sink, acknowledgement),
            Body::Nak(_) => {}
            Body::Unknown { data, .. } => bytes(sink, data),
            // Each part of MIDI-CI emits its own messages, and the three
            // cover every other variant.
            body => {
                if !profile_body(sink, body, v2) && !property_body(sink, body, v2) {
                    process_body(sink, body);
                }
            }
        }
    }
}

/// Emits the body of a Profile Configuration message, and returns `false`
/// for another message.
fn profile_body(sink: &mut impl Sink, body: &Body<'_>, v2: bool) -> bool {
    match body {
        Body::ProfileInquiry => {}
        Body::ProfileReply { enabled, disabled } => {
            profile_ids(sink, enabled);
            profile_ids(sink, disabled);
        }
        Body::SetProfileOn { profile, channels }
        | Body::ProfileEnabled { profile, channels }
        | Body::ProfileDisabled { profile, channels } => {
            profile_id(sink, profile);
            if v2 {
                bits14(sink, *channels);
            }
        }
        Body::SetProfileOff { profile } => {
            profile_id(sink, profile);
            // Version 2 added two reserved bytes.
            if v2 {
                bytes(sink, &[0, 0]);
            }
        }
        Body::ProfileAdded { profile } | Body::ProfileRemoved { profile } => {
            profile_id(sink, profile);
        }
        Body::DetailsInquiry { profile, target } => {
            profile_id(sink, profile);
            sink.put(*target);
        }
        Body::DetailsReply {
            profile,
            target,
            data,
        } => {
            profile_id(sink, profile);
            sink.put(*target);
            slice14(sink, data);
        }
        Body::ProfileData { profile, data } => {
            profile_id(sink, profile);
            len28(sink, data.len());
            bytes(sink, data);
        }
        _ => return false,
    }
    true
}

/// Emits the body of a Property Exchange message, as [`profile_body`] does.
fn property_body(sink: &mut impl Sink, body: &Body<'_>, v2: bool) -> bool {
    match body {
        Body::PropertyCapabilities(capabilities)
        | Body::PropertyCapabilitiesReply(capabilities) => {
            property_capabilities(sink, capabilities, v2);
        }
        Body::PropertyGet(chunk)
        | Body::PropertyGetReply(chunk)
        | Body::PropertySet(chunk)
        | Body::PropertySetReply(chunk)
        | Body::Subscription(chunk)
        | Body::SubscriptionReply(chunk)
        | Body::Notify(chunk) => property_chunk(sink, chunk),
        _ => return false,
    }
    true
}

/// Emits the body of a Process Inquiry message, as [`profile_body`] does.
fn process_body(sink: &mut impl Sink, body: &Body<'_>) -> bool {
    match body {
        Body::ProcessCapabilities | Body::ReportEnd => {}
        Body::ProcessCapabilitiesReply { features } => sink.put(*features),
        Body::ReportInquiry { control, kinds } => {
            sink.put(*control);
            report_kinds(sink, kinds);
        }
        Body::ReportReply(kinds) => report_kinds(sink, kinds),
        _ => return false,
    }
    true
}

/// Emits what Discovery and its reply announce.
fn discovery(sink: &mut impl Sink, device: &Discovery, v2: bool) {
    let identity = &device.identity;
    bytes(sink, &identity.manufacturer);
    bits14(sink, identity.family);
    bits14(sink, identity.model);
    bytes(sink, &identity.revision);
    sink.put(device.categories.bits());
    bits28(sink, device.max_sysex);
    if v2 {
        sink.put(device.output_path);
    }
}

/// Emits the fields of an ACK or a version 2 NAK.
fn ack(sink: &mut impl Sink, acknowledgement: &Acknowledgement<'_>) {
    sink.put(acknowledgement.original);
    sink.put(acknowledgement.status);
    sink.put(acknowledgement.status_data);
    bytes(sink, &acknowledgement.details);
    slice14(sink, acknowledgement.text);
}

/// Emits a profile ID.
fn profile_id(sink: &mut impl Sink, profile: &ProfileId) {
    bytes(sink, &profile.0);
}

/// Emits a count of profile IDs, then the IDs.
fn profile_ids(sink: &mut impl Sink, ids: &ProfileIds<'_>) {
    len14(sink, ids.len());
    for profile in ids.iter() {
        profile_id(sink, &profile);
    }
}

/// Emits Property Exchange's capabilities.
fn property_capabilities(sink: &mut impl Sink, capabilities: &PropertyCapabilities, v2: bool) {
    sink.put(capabilities.requests);
    if v2 {
        sink.put(capabilities.major);
        sink.put(capabilities.minor);
    }
}

/// Emits one chunk of a Property Exchange message.
fn property_chunk(sink: &mut impl Sink, chunk: &PropertyChunk<'_>) {
    sink.put(chunk.request);
    slice14(sink, chunk.header);
    bits14(sink, chunk.chunks);
    bits14(sink, chunk.chunk);
    slice14(sink, chunk.data);
}

/// Emits a report's three bitmaps and the reserved byte among them.
fn report_kinds(sink: &mut impl Sink, kinds: &ReportKinds) {
    sink.put(kinds.system);
    sink.put(0);
    sink.put(kinds.channel);
    sink.put(kinds.note);
}

/// Emits bytes as they are.
fn bytes(sink: &mut impl Sink, bytes: &[u8]) {
    for &byte in bytes {
        sink.put(byte);
    }
}

/// Emits a 14-bit value, two bytes, lowest first.
fn bits14(sink: &mut impl Sink, value: u16) {
    if value > 0x3FFF {
        sink.fail(WriteError::TooLong);
    }
    sink.put((value & 0x7F) as u8);
    sink.put((value >> 7 & 0x7F) as u8);
}

/// Emits a 28-bit value, four bytes, lowest first.
fn bits28(sink: &mut impl Sink, value: u32) {
    if value > 0x0FFF_FFFF {
        sink.fail(WriteError::TooLong);
    }
    for shift in [0, 7, 14, 21] {
        sink.put((value >> shift & 0x7F) as u8);
    }
}

/// Emits a length in 14 bits.
fn len14(sink: &mut impl Sink, len: usize) {
    bits14(sink, u16::try_from(len).unwrap_or(u16::MAX));
}

/// Emits a length in 28 bits.
fn len28(sink: &mut impl Sink, len: usize) {
    bits28(sink, u32::try_from(len).unwrap_or(u32::MAX));
}

/// Emits a 14-bit length, then the bytes.
fn slice14(sink: &mut impl Sink, data: &[u8]) {
    len14(sink, data.len());
    bytes(sink, data);
}
