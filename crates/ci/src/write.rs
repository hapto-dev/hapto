//! Writing a message's bytes.
//!
//! [`Message::write`] emits a message twice through a [`Sink`]. The first
//! pass goes into a [`Check`], which counts the bytes and keeps the first
//! field that can't be written. The second goes into the caller's buffer only
//! if there is none, so a message that can't be written leaves the buffer as
//! it was.

use crate::read::{MIDI_CI, UNIVERSAL};
use crate::{
    Acknowledgement, Body, Discovery, Message, ProfileId, ProfileIds, PropertyCapabilities,
    PropertyChunk, ReportKinds, WriteError,
};

/// Where a message's bytes go.
pub(crate) trait Sink {
    /// Takes the next byte.
    fn put(&mut self, byte: u8);

    /// Notes that the message can't be written.
    fn fail(&mut self, error: WriteError);
}

/// Counts a message's bytes and keeps the first reason it can't be written.
pub(crate) struct Check {
    len: usize,
    error: Option<WriteError>,
}

impl Check {
    /// Returns a check of no bytes yet.
    pub(crate) const fn new() -> Check {
        Check {
            len: 0,
            error: None,
        }
    }

    /// Returns how many bytes it counted, or the first reason that they can't
    /// be written.
    pub(crate) fn finish(self) -> Result<usize, WriteError> {
        match self.error {
            Some(error) => Err(error),
            None => Ok(self.len),
        }
    }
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

/// A collection that takes a message that [`Check`] passed.
pub(crate) struct Out<'o, E>(pub(crate) &'o mut E);

impl<E: Extend<u8>> Sink for Out<'_, E> {
    fn put(&mut self, byte: u8) {
        self.0.extend(core::iter::once(byte));
    }

    fn fail(&mut self, _: WriteError) {}
}

/// A slice with room for a message that [`Check`] passed.
pub(crate) struct Slice<'o> {
    out: core::slice::IterMut<'o, u8>,
}

impl<'o> Slice<'o> {
    /// Returns a sink that fills `out` from its start.
    pub(crate) fn new(out: &'o mut [u8]) -> Slice<'o> {
        Slice {
            out: out.iter_mut(),
        }
    }
}

impl Sink for Slice<'_> {
    fn put(&mut self, byte: u8) {
        if let Some(slot) = self.out.next() {
            *slot = byte;
        }
    }

    fn fail(&mut self, _: WriteError) {}
}

impl Message<'_> {
    /// Writes the message's bytes into `out`, without the SysEx's `F0` and
    /// `F7`.
    ///
    /// `out` is a `Vec<u8>` or any other collection that grows, and it gets
    /// nothing when the message can't be written. A collection of fixed size
    /// that can't grow may panic when it's full, so write into one of those
    /// with [`Message::write_to`].
    ///
    /// A message of version 2 or later that this writes reads back as itself,
    /// except [`Body::Unknown`], whose bytes read as whatever message they
    /// are. What MIDI-CI allows beyond what fits the wire is
    /// [`Message::check_rules`]'s to check.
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
    ///
    /// # Errors
    ///
    /// [`WriteError`] says which field can't be written.
    pub fn write(&self, out: &mut impl Extend<u8>) -> Result<(), WriteError> {
        self.wire_len()?;
        self.emit(&mut Out(out));
        Ok(())
    }

    /// Writes the message's bytes into the start of `out`, without the
    /// SysEx's `F0` and `F7`, and returns how many it wrote.
    ///
    /// It's [`Message::write`] for a buffer of fixed size, such as a device's
    /// own, and it writes nothing when the message doesn't fit.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Address, Body, Message, Muid, WriteError};
    ///
    /// let inquiry = Message::new(0, Address::FunctionBlock, Muid::from_random(1), Muid::from_random(2), Body::ProcessCapabilities);
    /// let mut buffer = [0; 64];
    /// let len = inquiry.write_to(&mut buffer)?;
    /// assert_eq!(Message::read(0, &buffer[..len])?, inquiry);
    /// assert_eq!(inquiry.write_to(&mut [0; 8]), Err(WriteError::NoRoom));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`WriteError::NoRoom`] when `out` is shorter than the message, and the
    /// other [`WriteError`]s as [`Message::write`] returns them.
    pub fn write_to(&self, out: &mut [u8]) -> Result<usize, WriteError> {
        let len = self.wire_len()?;
        let out = out.get_mut(..len).ok_or(WriteError::NoRoom)?;
        self.emit(&mut Slice::new(out));
        Ok(len)
    }

    /// Returns how many bytes [`Message::write`] writes, without the SysEx's
    /// `F0` and `F7`.
    ///
    /// MIDI-CI counts a message's size with its `F0` and `F7`, so a sender
    /// compares this length plus 2 with the receiver's largest SysEx.
    ///
    /// # Errors
    ///
    /// The [`WriteError`] that [`Message::write`] would return.
    pub fn wire_len(&self) -> Result<usize, WriteError> {
        let mut check = Check::new();
        self.emit(&mut check);
        check.finish()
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
        sink.put(self.version);
        bytes(sink, &self.source.to_bytes());
        bytes(sink, &self.destination.to_bytes());
        body(sink, &self.body, self.version >= 2);
    }
}

/// Emits a body, with version 2's fields when `v2` is set.
fn body(sink: &mut impl Sink, body: &Body<'_>, v2: bool) {
    match body {
        Body::Discovery(device) => discovery(sink, device, v2),
        Body::DiscoveryReply {
            device,
            function_block,
        } => {
            discovery(sink, device, v2);
            if v2 {
                match function_block {
                    Some(0x7F) => sink.fail(WriteError::FunctionBlock),
                    Some(block) => sink.put(*block),
                    None => sink.put(0x7F),
                }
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
        Body::Nak(acknowledgement) => {
            if v2 {
                ack(sink, acknowledgement);
            }
        }
        Body::ProfileInquiry | Body::ProcessCapabilities | Body::ReportEnd => {}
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
        Body::ProcessCapabilitiesReply { features } => sink.put(*features),
        Body::ReportInquiry { control, kinds } => {
            sink.put(*control);
            report_kinds(sink, kinds);
        }
        Body::ReportReply(kinds) => report_kinds(sink, kinds),
        Body::Unknown { data, .. } => bytes(sink, data),
    }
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
pub(crate) fn bytes(sink: &mut (impl Sink + ?Sized), bytes: &[u8]) {
    for &byte in bytes {
        sink.put(byte);
    }
}

/// Emits a 14-bit value, two bytes, lowest first.
pub(crate) fn bits14(sink: &mut (impl Sink + ?Sized), value: u16) {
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
